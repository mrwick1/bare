//! Draw a CSS gradient (`docs/internal/design-css-gradients.md`). No bitmap. Each pixel takes the color at its center from the stops
//! (`Walk`), as a float, and the pattern of Skia (`DITHER`) before it is rounded. `Gradient::new` turns the computed value and the size of one tile into numbers. `Canvas::draw_gradient` draws them.

use crate::canvas::{Canvas, IRect, Shape, tint_one};
use bare_css::calc::Linear;
use bare_css::color::Color;
use crate::oklab::Space;
use bare_css::gradient::{Form, Gradient as Css, Mix, Stop};

/// One place of the ramp: `t`, the color there (r, g, b and alpha of 0 to 1, the colors times the alpha, or the numbers of `Paint::space`), and the same color as `0xAARRGGBB`.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pos: f32,
    pre: [f32; 4],
    packed: u32,
}

/// How `t` comes from the place (`u`, `v`) in a tile, in CSS pixels.
#[derive(Debug, Clone, Copy)]
enum Field {
    /// `u * a + v * b + c`.
    Line { a: f32, b: f32, c: f32 },
    /// The distance from (`cx`, `cy`) in parts of the radius `r` along x. Along y the radius is `squash` times that.
    Round { cx: f32, cy: f32, r: f32, squash: f32 },
    /// `Round` after any matrix: an oval that is turned.
    Oval { cx: f32, cy: f32, m: [f32; 4] },
    /// The turns clockwise around (`cx`, `cy`), from the angle of `sin` and `cos`.
    Turn { cx: f32, cy: f32, sin: f32, cos: f32 },
}

/// One gradient of a box.
#[derive(Debug, Clone, Copy)]
pub struct Paint {
    /// The size of one tile, where the first one starts (page pixels), and whether it repeats along x and y.
    pub tile: (u32, u32),
    pub origin: (i32, i32),
    pub repeat: (bool, bool),
    /// How much of the last column and of the last row the tile covers, of 255.
    pub ends: (u8, u8),
    /// The place of the round corners in `DisplayList::shapes`, or `u32::MAX`.
    pub shape: u32,
    /// Chrome draws it from the picture of one tile, also when one tile holds all.
    pub tiled: bool,
    /// For an SVG shape: its outline in `DisplayList::segs`.
    pub(crate) path: Option<(u32, u32, crate::svg::How)>,
    field: Field,
    /// The entries in `DisplayList::ramp`.
    ramp: (u32, u32),
    /// The first place and the length of one period, for a repeating gradient.
    period: Option<(f32, f32)>,
    /// The number of gaps when all are the same size, or 0.
    gaps: f32,
    opaque: bool,
    /// Where the colors mix, when each pixel goes from there to sRGB.
    space: Option<Space>,
}

impl Paint {
    /// Set the start and the last column and row, from `layer::last`.
    pub(crate) fn end(&mut self, (x, y): (Option<(i32, u8)>, Option<(i32, u8)>)) {
        if let Some(x) = x {
            (self.origin.0, self.ends.0) = x;
        }
        if let Some(y) = y {
            (self.origin.1, self.ends.1) = y;
        }
    }

    /// The gradient moved by `by` pixels, with room for the edges. A tile that does not fill `r` stays where it is.
    #[cold]
    pub(crate) fn slid(&self, r: IRect, by: (f32, f32)) -> Paint {
        let (x, y) = (r.x0 - self.origin.0, r.y0 - self.origin.1);
        if x < 0 || y < 0 || x + r.x1 - r.x0 > self.tile.0 as i32 || y + r.y1 - r.y0 > self.tile.1 as i32 {
            return *self;
        }
        let (fx, fy) = (by.0 - by.0.floor(), by.1 - by.1.floor());
        let mut p = *self;
        match &mut p.field {
            Field::Line { a, b, c } => *c -= *a * fx + *b * fy,
            Field::Round { cx, cy, .. } | Field::Oval { cx, cy, .. } | Field::Turn { cx, cy, .. } => (*cx, *cy) = (*cx + fx, *cy + fy),
        }
        p.origin = (p.origin.0 + by.0.floor() as i32, p.origin.1 + by.1.floor() as i32);
        p.tile = (p.tile.0 + 1, p.tile.1 + 1);
        p.shape = u32::MAX;
        p
    }

    /// The gradient of an SVG shape, over the box `r` (page pixels).
    pub(crate) fn of_svg(server: &crate::svg::Server, r: IRect, ramp: &mut Vec<Entry>) -> Paint {
        use crate::svg::Along;
        let (x, y) = (r.x0 as f32, r.y0 as f32);
        let field = match server.field {
            Along::Line { a, b, c } => Field::Line { a, b, c: c + a * x + b * y },
            Along::Round { cx, cy, m } => Field::Oval { cx: cx - x, cy: cy - y, m },
        };
        let from = ramp.len() as u32;
        let mut push = |pos, [a, r, g, b]: [f32; 4]| ramp.push(Entry { pos, pre: [r / 255.0 * a, g / 255.0 * a, b / 255.0 * a, a], packed: 0 });
        let mut last: Option<(f32, [f32; 4])> = None;
        for &(pos, color, alpha) in &server.stops {
            let c = [alpha, (color >> 16 & 255) as f32, (color >> 8 & 255) as f32, (color & 255) as f32];
            // SVG mixes the colors before the alpha, and the ramp after it. Short pieces make the difference less than 0.02 of a level.
            if let Some((p, l)) = last && l[0] != c[0] && l[1..] != c[1..] && pos > p {
                for i in 1..64 {
                    let k = i as f32 / 64.0;
                    push(p + (pos - p) * k, std::array::from_fn(|i| l[i] + (c[i] - l[i]) * k));
                }
            }
            push(pos, c);
            last = Some((pos, c));
        }
        for e in &mut ramp[from as usize..] {
            e.packed = pack(e.pre);
        }
        let (first, last) = (server.stops[0].0, server.stops[server.stops.len() - 1].0);
        Paint {
            ends: (255, 255),
            tile: ((r.x1 - r.x0) as u32, (r.y1 - r.y0) as u32),
            origin: (r.x0, r.y0),
            repeat: (false, false),
            shape: u32::MAX, tiled: false,
            path: None,
            field,
            ramp: (from, ramp.len() as u32),
            period: (server.repeat && last > first).then_some((0.0, 1.0)),
            gaps: 0.0,
            opaque: server.stops.iter().all(|s| s.2 >= 1.0),
            space: None,
        }
    }
}

/// The start and the end of the line of a linear gradient over a box, with the steps of Chrome (`EndPointsFromAngle` of `CSSGradientValue`):
/// a hard stop often goes exactly through the centers of pixels, and there the last bit of each number decides.
fn line_ends(deg: f32, (w, h): (f32, f32)) -> ((f32, f32), (f32, f32)) {
    let deg = deg.rem_euclid(360.0);
    match deg {
        0.0 => return ((0.0, h), (0.0, 0.0)),
        90.0 => return ((0.0, 0.0), (w, 0.0)),
        180.0 => return ((0.0, 0.0), (0.0, h)),
        270.0 => return ((w, 0.0), (0.0, 0.0)),
        _ => {}
    }
    let (sin, cos) = f64::from((90.0 - deg) * (std::f32::consts::PI / 180.0)).sin_cos();
    let slope = (sin / cos) as f32;
    let square = -1.0 / slope;
    let (hw, hh) = (w / 2.0, h / 2.0);
    let corner = (if deg < 180.0 { hw } else { -hw }, if (90.0..270.0).contains(&deg) { -hh } else { hh });
    let c = corner.1 - square * corner.0;
    let x = c / (slope - square);
    let y = square * x + c;
    ((hw - x, hh + y), (hw + x, hh - y))
}

fn span((a, b): ((f32, f32), (f32, f32))) -> f32 {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    (x * x + y * y).sqrt()
}

/// `t` is 0 at `a` and 1 at `b`, with the steps of Skia (`pts_to_unit_matrix`).
fn unit_line(a: (f32, f32), b: (f32, f32)) -> Field {
    let len = span((a, b));
    if len <= 0.0 {
        return Field::Line { a: 0.0, b: 0.0, c: 1.0 };
    }
    let k = 1.0 / len;
    let (sin, cos) = (-((b.1 - a.1) * k), (b.0 - a.0) * k);
    let c = sin * a.1 + (1.0 - cos) * a.0 - a.0;
    Field::Line { a: cos * k, b: -sin * k, c: c * k }
}

/// `a * b + c` with one rounding, as the processor does it for Skia. `WIDE`: the processor has it. The product of two `f32` is exact in `f64`.
#[inline(always)]
pub(crate) fn mad<const WIDE: bool>(a: f32, b: f32, c: f32) -> f32 {
    if WIDE { a.mul_add(b, c) } else { (f64::from(a) * f64::from(b) + f64::from(c)) as f32 }
}

/// `mad` for one number.
#[inline(always)]
fn fma(a: f32, b: f32, c: f32) -> f32 {
    mad::<false>(a, b, c)
}

/// The turns (0 to 1) clockwise from the right of the point (`x`, `y`), with `y` down: the polynomial of Skia (`xy_to_unit_angle`).
#[inline(always)]
fn turns<const WIDE: bool>(x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let (min, max) = (if ax < ay { ax } else { ay }, if ax > ay { ax } else { ay });
    let m = min / max;
    let s = m * m;
    let a = m * mad::<WIDE>(s, mad::<WIDE>(s, mad::<WIDE>(s, -0.007_054_738_2, 0.024_761_02), -0.051_853_97), 0.159_121_17);
    let a = if ax < ay { 0.25 - a } else { a };
    let a = if x < 0.0 { 0.5 - a } else { a };
    let a = if y < 0.0 { 1.0 - a } else { a };
    if max > 0.0 { a } else { 0.0 }
}

/// What `t` is of the two numbers of `Field::numbers`: the first one, the length, or the angle.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Line,
    Length,
    Angle,
}

/// `t` for `N` pixels from `x`, with `step` between them.
#[inline(always)]
fn place<const WIDE: bool, const N: usize>(kind: Kind, m: &[f32; 6], x: f32, step: f32, y: f32) -> [f32; N] {
    let (u, v) = (mad::<WIDE>(y, m[1], m[2]), mad::<WIDE>(y, m[4], m[5]));
    let x: [f32; N] = std::array::from_fn(|i| x + i as f32 * step);
    let a = x.map(|x| mad::<WIDE>(x, m[0], u));
    if kind == Kind::Line {
        return a;
    }
    let b = x.map(|x| mad::<WIDE>(x, m[3], v));
    if kind == Kind::Length { std::array::from_fn(|i| (a[i] * a[i] + b[i] * b[i]).sqrt()) } else { std::array::from_fn(|i| turns::<WIDE>(a[i], b[i])) }
}

impl Field {
    fn kind(self) -> Kind {
        match self {
            Field::Line { .. } => Kind::Line,
            Field::Round { .. } | Field::Oval { .. } => Kind::Length,
            Field::Turn { .. } => Kind::Angle,
        }
    }

    /// The numbers `m` of `x * m[0] + y * m[1] + m[2]` and `x * m[3] + y * m[4] + m[5]`, for `x` and `y` from the corner of a raster tile that
    /// is at (`x`, `y`) of the tile of the gradient. The steps are those of `SkMatrix`: the last bit of a number can move a color by one.
    fn numbers(self, (x, y): (f32, f32)) -> [f32; 6] {
        let wide = |a: f32, x: f32, b: f32, y: f32| (f64::from(a) * f64::from(x) + f64::from(b) * f64::from(y)) as f32;
        match self {
            Field::Line { a, b, c } => [a, b, wide(a, x, b, y) + c, 0.0, 0.0, 0.0],
            Field::Round { cx, cy, r, squash } => {
                let (k, up) = (1.0 / r, 1.0 / squash);
                let down = (cy - squash * cy) - y;
                [k, 0.0, k * x + -cx * k, 0.0, k * up, k * (-down * up) + -cy * k]
            }
            Field::Oval { cx, cy, m } => [m[0], m[2], wide(m[0], x - cx, m[2], y - cy), m[1], m[3], wide(m[1], x - cx, m[3], y - cy)],
            Field::Turn { cx, cy, sin, cos } => {
                let (tx, ty) = (f64::from(sin * cy + (1.0 - cos) * cx - x), f64::from(-sin * cx + (1.0 - cos) * cy - y));
                let (sin, cos) = (f64::from(sin), f64::from(cos));
                let k = 1.0 / (cos * cos + sin * sin);
                let (s, c) = ((sin * k) as f32, (cos * k) as f32);
                [c, s, ((-sin * ty - cos * tx) * k) as f32 - cx, -s, c, ((sin * tx - cos * ty) * k) as f32 - cy]
            }
        }
    }
}

/// `log2(x)` for `x` in (0, 1], close enough to place the samples of a hint. Bits, not libm.
fn log2(x: f32) -> f32 {
    let bits = x.to_bits();
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    let t = (m - 1.0) / (m + 1.0);
    let s = t * t;
    ((bits >> 23) as i32 - 127) as f32 + 2.885_39 * t * (1.0 + s * (0.333_33 + s * (0.2 + s * 0.142_86)))
}

/// `2^x` for `x <= 0`.
fn exp2(x: f32) -> f32 {
    if x <= -126.0 {
        return 0.0;
    }
    let whole = x.floor();
    let f = (x - whole) * std::f32::consts::LN_2;
    let tail = 1.0 + f * (1.0 + f * (0.5 + f * (0.166_67 + f * (0.041_67 + f * (0.008_33 + f * 0.001_39)))));
    f32::from_bits(((whole as i32 + 127) as u32) << 23) * tail
}

fn pre(c: Color) -> [f32; 4] {
    let [r, g, b, a] = bare_css::wide::find(c).map_or_else(|| [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0), |w| w.fine);
    [r * a, g * a, b * a, a]
}

/// `pre` for sRGB and alpha of 0 to 1.
fn pre_fine([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [r * a, g * a, b * a, a]
}

fn pack(p: [f32; 4]) -> u32 {
    let a = p[3] * 255.0;
    if a < 0.5 {
        return 0;
    }
    let k = 255.0 / p[3];
    let c = |v: f32| (v * k + 0.5).min(255.0) as u32;
    ((a + 0.5) as u32) << 24 | c(p[0]) << 16 | c(p[1]) << 8 | c(p[2])
}

fn mix(a: [f32; 4], b: [f32; 4], f: f32) -> [f32; 4] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f)
}

/// Add the stops to `out` with their places in `t` (CSS Images 4, 3.4.3): `length` pixels and 100 percent are both 1. A hint becomes
/// a few entries along its curve, so that the drawing loop only mixes two colors in a straight line.
fn resolve(stops: &[Stop], space: Option<Mix>, length: f32, current: Color, out: &mut Vec<Entry>) {
    let at = |l: &Linear| l.pct() / 100.0 + l.px() / length;
    let start = out.len();
    let entry = |pos, pre| Entry { pos, pre, packed: 0 };
    // First the places: the ends default to 0 and 1, and no place is before the one that comes before it.
    let mut last = f32::MIN;
    for (i, s) in stops.iter().enumerate() {
        let mut pos = s.at.as_ref().map(at).or_else(|| (i == 0).then_some(0.0)).or_else(|| (i + 1 == stops.len()).then_some(1.0));
        if let Some(p) = &mut pos {
            *p = p.max(last);
            last = *p;
        }
        // A hint has a place, and its color is not used (NaN marks it).
        let color = if s.hint { [f32::NAN; 4] } else { s.fine.map_or_else(|| pre(s.color.unwrap_or(current)), pre_fine) };
        out.push(entry(pos.unwrap_or(f32::NAN), color));
    }
    // A run of stops with no place is spread evenly between its neighbours.
    let list = &mut out[start..];
    let mut i = 1;
    while i < list.len() {
        if !list[i].pos.is_nan() {
            i += 1;
            continue;
        }
        let end = i + list[i..].iter().position(|e| !e.pos.is_nan()).expect("the last stop has a place");
        let (from, step) = (list[i - 1].pos, (list[end].pos - list[i - 1].pos) / (end - i + 1) as f32);
        for (k, e) in list[i..end].iter_mut().enumerate() {
            e.pos = from + step * (k + 1) as f32;
        }
        i = end;
    }
    if stops.iter().any(|s| s.hint) {
        let list: Vec<Entry> = out.split_off(start);
        for (i, &e) in list.iter().enumerate() {
            if !e.pre[0].is_nan() {
                out.push(e);
                continue;
            }
            let (a, b) = (list[i - 1], list[i + 1]);
            let span = b.pos - a.pos;
            let h = if span > 0.0 { ((e.pos - a.pos) / span).clamp(0.0, 1.0) } else { 0.5 };
            if h <= 0.001 {
                out.push(entry(a.pos, b.pre));
            } else if h >= 0.999 {
                out.push(entry(b.pos, a.pre));
            } else {
                // The color at the part `p` of the span is `p ^ (ln .5 / ln h)` of the way. So the part `f` of the way is at `f ^ -log2(h)`.
                let power = -log2(h);
                for k in 1..8 {
                    let f = k as f32 / 8.0;
                    out.push(entry(a.pos + span * exp2(log2(f) * power), mix(a.pre, b.pre, f)));
                }
            }
        }
    }
    if let Some(space) = space.and_then(Space::of) {
        return to_space(space, out, start);
    }
    if let Some(space) = space {
        // Between two stops the colors are on a curve in sRGB. Short lines of a few pixels each stay on it.
        let color = |e: &Entry| {
            let [r, g, b, a] = e.pre;
            if a > 0.0 { [r / a, g / a, b / a, a] } else { [0.0; 4] }
        };
        let list = out.split_off(start);
        for pair in list.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            out.push(a);
            if b.pos > a.pos && a.pre != b.pre {
                let n = ((b.pos - a.pos) * length / 8.0).clamp(32.0, 128.0) as usize;
                let step = (b.pos - a.pos) / n as f32;
                let colors = bare_css::modern_color::between(color(&a), color(&b), space, n);
                out.extend(colors.zip(1..).map(|(c, i)| entry(a.pos + step * i as f32, pre_fine(c))));
            }
        }
        out.extend(list.last());
    }
    for e in &mut out[start..] {
        e.packed = pack(e.pre);
    }
}

/// Turn the colors of the entries from `start` on into the numbers of `space`.
fn to_space(space: Space, out: &mut Vec<Entry>, start: usize) {
    let list = out.split_off(start);
    let mut colors: Vec<_> = list
        .iter()
        .map(|e| {
            let [r, g, b, a] = e.pre;
            let c = if a > 0.0 { [r / a, g / a, b / a, a] } else { [0.0; 4] };
            let bytes = c[..3].iter().all(|v| (v * 255.0 - (v * 255.0).round()).abs() < 1e-3);
            space.from_srgb(if bytes { bare_css::wide::there_and_back(c) } else { c })
        })
        .collect();
    let hues: Vec<f32> = colors.iter().map(|c| c.0[0]).collect();
    let mut last = None;
    let mut add = |e: &Entry, mut c: [f32; 4], hue: f32| {
        if space == Space::Oklch {
            // The shorter way around: the hues go on past 360.
            let near = last.map_or(hue, |l: f32| hue - ((hue - l) / 360.0).round() * 360.0);
            (c[0], last) = (near, Some(near));
        }
        out.push(Entry { pos: e.pos, pre: space.times_alpha(c), packed: pack(e.pre) });
    };
    for (i, (e, (c, has_hue))) in list.iter().zip(&mut colors).enumerate() {
        if *has_hue {
            add(e, *c, hues[i]);
            continue;
        }
        // A gray has no hue: it takes the one of the stop before it, and then the one of the stop after it.
        if i > 0 {
            add(e, *c, hues[i - 1]);
        }
        if i + 1 < list.len() {
            add(e, *c, hues[i + 1]);
        }
    }
}

impl Paint {
    /// The gradient `css` for tiles of `tile` pixels. `current` is the color of the element. The entries go to the end of `ramp`.
    pub fn new(css: &Css, tile: (u32, u32), origin: (i32, i32), repeat: (bool, bool), current: Color, ramp: &mut Vec<Entry>) -> Paint {
        let (w, h) = (tile.0 as f32, tile.1 as f32);
        let px = |l: &Linear, base: f32| l.px() + l.pct() * base / 100.0;
        // The field, and the pixels that are 1 in `t`.
        let mut ends = None;
        let mut line = |deg: f32| {
            let e = line_ends(deg, (w, h));
            ends = Some(e);
            (Field::Line { a: 0.0, b: 0.0, c: 0.0 }, span(e).max(1e-3))
        };
        let (mut field, length) = match css.form {
            Form::Linear(deg) => line(deg),
            // The line is square to the diagonal between the two other corners.
            Form::Corner { right, bottom } => {
                let (rise, run) = (if bottom { -w } else { w }, if right { h } else { -h });
                line(90.0 - f64::from(rise).atan2(f64::from(run)).to_degrees() as f32)
            }
            Form::Radial { circle, size, at } => {
                let (cx, cy) = (px(&at[0], w), px(&at[1], h));
                let (rx, ry) = radii(circle, size, (cx, cy), (w, h));
                let (rx, ry) = (rx.max(1e-3), ry.max(1e-3));
                (Field::Round { cx, cy, r: rx, squash: 1.0 / (rx / ry) }, rx)
            }
            // Its places are percents of a turn, with no pixels.
            // The turns of Skia start at the right, so the points turn by the angle less 90 degrees.
            Form::Conic { from, at } => {
                let a = (from - 90.0) * (std::f32::consts::PI / 180.0);
                let snap = |v: f32| if v.abs() <= 1.0 / 65_536.0 { 0.0 } else { v };
                (Field::Turn { cx: px(&at[0], w), cy: px(&at[1], h), sin: snap(a.sin()), cos: snap(a.cos()) }, 1.0)
            }
        };
        let start = ramp.len();
        resolve(&css.stops, css.mix, length, current, ramp);
        let mut period = None;
        if css.repeating {
            let (first, end) = (ramp[start].pos, ramp[ramp.len() - 1]);
            let size = end.pos - first;
            // A period under half a pixel is one color (the standard takes the average; we take the last one).
            let small = if matches!(field, Field::Turn { .. }) { 1e-4 } else { 0.5 / length };
            if size > small {
                period = Some((first, size));
            } else {
                ramp.truncate(start);
                ramp.push(end);
            }
        }
        if let Some((from, to)) = ends {
            let list = &mut ramp[start..];
            let (first, last) = (list[0].pos, list[list.len() - 1].pos);
            // As in Chrome, the line goes from the first stop to the last one when it repeats or a stop is outside it.
            let whole = period.is_none() && first >= 0.0 && last <= 1.0;
            field = if whole || last <= first {
                unit_line(from, to)
            } else {
                list.iter_mut().for_each(|e| e.pos = (e.pos - first) / (last - first));
                period = period.map(|_| (0.0, 1.0));
                let at = |p: f32| (from.0 + (to.0 - from.0) * p, from.1 + (to.1 - from.1) * p);
                unit_line(at(first), at(last))
            };
        }
        let list = &mut ramp[start..];
        let (first, last) = (list[0].pos, list[list.len() - 1].pos);
        // A circle whose stops go past it is a larger circle.
        if let Field::Round { r, .. } = &mut field && first == 0.0 && (last > 1.0 || period.is_some()) && last > 0.0 {
            *r *= last;
            list.iter_mut().for_each(|e| e.pos /= last);
            period = period.map(|_| (0.0, 1.0));
        }
        let gaps = (list.len() - 1) as f32;
        let gaps = if list.iter().zip(0..).all(|(e, i)| (e.pos - i as f32 / gaps).abs() <= 1.0 / 4096.0) { gaps } else { 0.0 };
        if gaps > 0.0 {
            list.iter_mut().zip(0..).for_each(|(e, i)| e.pos = i as f32 / gaps);
        }
        let opaque = list.iter().all(|e| e.packed >> 24 == 255);
        Paint { tile, origin, repeat, ends: (255, 255), shape: u32::MAX, tiled: false, path: None, field, ramp: (start as u32, ramp.len() as u32), period, gaps, opaque, space: css.mix.and_then(Space::of) }
    }
}

/// The two radii of a radial gradient (CSS Images 3, 3.6.1).
fn radii(circle: bool, size: bare_css::gradient::Size, (cx, cy): (f32, f32), (w, h): (f32, f32)) -> (f32, f32) {
    use bare_css::gradient::Size;
    let (near, far) = (((cx.abs()).min((w - cx).abs()), (cy.abs()).min((h - cy).abs())), ((cx.abs()).max((w - cx).abs()), (cy.abs()).max((h - cy).abs())));
    let both = |r: f32| (r, r);
    let length = |(x, y): (f32, f32)| (f64::from(x) * f64::from(x) + f64::from(y) * f64::from(y)).sqrt() as f32;
    let corner = |(x, y): (f32, f32)| {
        let ratio = x / y;
        let a = (x * x + y * y * ratio * ratio).sqrt();
        if ratio.is_finite() && ratio != 0.0 { (a, a / ratio) } else { (0.0, 0.0) }
    };
    match size {
        Size::Circle(r) => both(r.px() + r.pct() * w / 100.0),
        Size::Ellipse(x, y) => (x.px() + x.pct() * w / 100.0, y.px() + y.pct() * h / 100.0),
        Size::ClosestSide if circle => both(near.0.min(near.1)),
        Size::FarthestSide if circle => both(far.0.max(far.1)),
        Size::ClosestSide => near,
        Size::FarthestSide => far,
        Size::ClosestCorner if circle => both(length(near)),
        Size::FarthestCorner if circle => both(length(far)),
        // The shape of the ellipse of the sides, through the corner.
        Size::ClosestCorner => corner(near),
        Size::FarthestCorner => corner(far),
    }
}

/// The color at `t`. `k` is the entry of the last read: the next place is nearly always in the same segment.
#[inline]
fn color_at(ramp: &[Entry], g: &Paint, mut t: f32, k: &mut usize) -> u32 {
    if let Some((first, size)) = g.period {
        t = first + frac((t - first) / size) * size;
    }
    if t < ramp[*k].pos || ramp.get(*k + 1).is_some_and(|e| t >= e.pos) {
        // Two entries at one place (a hard stop): the later one counts.
        *k = ramp.partition_point(|e| e.pos <= t).saturating_sub(1);
    }
    let a = &ramp[*k];
    match ramp.get(*k + 1) {
        Some(b) if t > a.pos && a.packed != b.packed => {
            let c = mix(a.pre, b.pre, (t - a.pos) / (b.pos - a.pos));
            pack(g.space.map_or(c, |s| s.to_srgb::<false, 1>(c.map(|v| [v])).map(|v| v[0].max(0.0))))
        }
        _ => a.packed,
    }
}

/// The part of `x` above the whole number below it. (`f32::floor` is a call to libm on x86-64.)
#[inline]
fn frac(x: f32) -> f32 {
    let f = x - x as i32 as f32;
    if f < 0.0 { f + 1.0 } else { f }
}

/// The pixels of `css` over a box of `size` pixels, for a picture that is cut in parts (`border-image`).
pub(crate) fn raster(css: &Css, size: (u32, u32), current: Color) -> Vec<u32> {
    let mut ramp = Vec::new();
    let g = Paint::new(css, size, (0, 0), (false, false), current, &mut ramp);
    let (kind, m) = (g.field.kind(), g.field.numbers((0.0, 0.0)));
    let mut k = 0;
    let mut out = Vec::with_capacity(size.0 as usize * size.1 as usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let t = place::<false, 1>(kind, &m, x as f32 + 0.5, 1.0, y as f32 + 0.5)[0];
            out.push(color_at(&ramp, &g, t, &mut k));
        }
    }
    out
}

/// The color along `t`, times its alpha, 0 to 1. It keeps the line of the segment of the last read: the next place is nearly always in it.
struct Walk<'a> {
    ramp: &'a [Entry],
    period: Option<(f32, f32)>,
    gaps: f32,
    /// The segment, and its color `t * f + b`.
    lo: f32,
    hi: f32,
    f: [f32; 4],
    b: [f32; 4],
}

impl Walk<'_> {
    /// The colors at `t`: the red ones, the green ones, the blue ones and the alphas.
    #[inline(always)]
    fn at<const WIDE: bool, const N: usize>(&mut self, mut t: [f32; N]) -> [[f32; N]; 4] {
        if let Some((first, size)) = self.period {
            t = t.map(|t| first + frac((t - first) / size) * size);
        }
        if t.iter().fold(true, |all, &t| all & (t >= self.lo) & (t < self.hi)) {
            return std::array::from_fn(|c| t.map(|t| mad::<WIDE>(t, self.f[c], self.b[c])));
        }
        let mut out = [[0.0; N]; 4];
        for (i, &t) in t.iter().enumerate() {
            if !(t >= self.lo && t < self.hi) {
                self.seek(t);
            }
            for c in 0..4 {
                out[c][i] = mad::<WIDE>(t, self.f[c], self.b[c]);
            }
        }
        out
    }

    #[inline(never)]
    fn seek(&mut self, t: f32) {
        // Two entries at one place (a hard stop): the later one counts.
        let k = self.ramp.partition_point(|e| e.pos <= t);
        let flat = |e: &Entry| ([0.0; 4], e.pre);
        (self.lo, self.hi, (self.f, self.b)) = match (k.checked_sub(1).map(|k| &self.ramp[k]), self.ramp.get(k)) {
            (None, b) => (f32::NEG_INFINITY, b.map_or(f32::INFINITY, |b| b.pos), flat(b.unwrap_or(&self.ramp[0]))),
            (Some(a), None) => (a.pos, f32::INFINITY, flat(a)),
            (Some(a), Some(b)) => {
                let k = if self.gaps > 0.0 { self.gaps } else { 1.0 / (b.pos - a.pos) };
                let f: [f32; 4] = std::array::from_fn(|i| (b.pre[i] - a.pre[i]) * k);
                (a.pos, b.pos, (f, std::array::from_fn(|i| a.pre[i] - f[i] * a.pos)))
            }
        };
    }
}

/// The pattern that Skia adds to the colors of a gradient, so that bands do not show: less than half a level, 8 pixels square
/// (`SkRasterPipeline`, `dither`).
static DITHER: [[f32; 8]; 8] = {
    let mut out = [[0.0; 8]; 8];
    let mut i = 0;
    while i < 64 {
        let (x, y) = (i % 8, i / 8 ^ i % 8);
        let m = (y & 1) << 5 | (x & 1) << 4 | (y & 2) << 2 | (x & 2) << 1 | (y & 4) >> 1 | (x & 4) >> 2;
        out[i / 8][x] = m as f32 / 64.0 - 63.0 / 128.0;
        i += 1;
    }
    out
};

/// Where the raster tile of a pixel of the page starts. Chrome draws a page in tiles of 256 pixels that share a pixel on each side with the
/// next one.
#[inline(always)]
pub(crate) fn raster_tile(p: i32) -> i32 {
    (p - 1).max(0) / 254 * 254
}

/// Where a canvas starts on its page or on its surface, and how far apart the raster tiles are there.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Nest {
    pub x: i32,
    pub y: i32,
    pub step: i32,
    /// Where the pattern starts at the earliest, on the page: the corner of the layer that is open.
    pub from: (i32, i32),
}

impl Nest {
    /// A canvas that starts where the page starts.
    pub const PAGE: Nest = Nest { x: 0, y: 0, step: 254, from: (i32::MIN / 2, i32::MIN / 2) };

    /// The surface `r`. Chrome draws a small one in one tile, and a long one in tiles of 512 pixels (`TileManager`).
    pub fn surface(r: IRect) -> Nest {
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        let step = if w.max(h) <= 512 { 1 << 20 } else if w.min(h) <= 256 { 510 } else { 254 };
        Nest { x: -r.x0, y: -r.y0, step, ..Nest::PAGE }
    }

    /// The layer of the box `r` (`Item::PushEdge`), which starts where the box starts. In each raster tile there is a layer of its own.
    pub fn layer(self, r: IRect, off: (i32, i32)) -> Nest {
        let one = |a: i32, b: i32| self.tile(a) == self.tile(b - 1);
        if one(r.x0 + self.x, r.x1 + self.x) && one(r.y0 + self.y, r.y1 + self.y) { Nest { x: -r.x0, y: -r.y0, step: 1 << 20, ..self } } else { Nest { from: (r.x0 - off.0, r.y0 - off.1), ..self } }
    }

    /// `raster_tile`, here.
    #[inline(always)]
    pub fn tile(self, p: i32) -> i32 {
        if self.step == 254 { raster_tile(p) } else { (p - 1).max(0) / self.step * self.step }
    }
}

/// Between 0 and the alpha `a`.
#[inline(always)]
fn within(v: f32, a: f32) -> f32 {
    let v = if v < a { v } else { a };
    if v > 0.0 { v } else { 0.0 }
}

/// `v` (0 to 1) as 0 to 255, rounded to the nearest one. 2^23: the sum has the whole number in its low bits.
#[inline(always)]
fn whole(v: f32) -> u32 {
    (v * 255.0 + 8_388_608.0).to_bits() & 255
}

/// The part `c` (red, green, blue, alpha) of the pixel `p`, 0 to 1.
#[inline(always)]
fn part_of(p: u32, c: usize) -> f32 {
    (p >> [16, 8, 0, 24][c] & 255) as i32 as f32 * (1.0 / 255.0)
}

/// `cov` of the color `s`, over the pixel `under`: a pixel on the edge of a shape.
pub(crate) fn rim(s: [f32; 4], under: u32, cov: u8) -> u32 {
    let cov = f32::from(cov) * (1.0 / 255.0);
    (0..4).fold(0, |out, c| {
        let u = part_of(under, c);
        // Skia has two ways: it blends with the coverage last when the color has no alpha.
        let v = if s[3] == 1.0 { fma(s[c] - u, cov, u) } else { fma(u, 1.0 - s[3] * cov, s[c] * cov) };
        out | whole(v.clamp(0.0, 1.0)) << [16, 8, 0, 24][c]
    })
}

/// Pixels of one row that are in the same raster tile and the same tile of the gradient.
struct Run {
    from: i32,
    to: i32,
    /// The place of the first one from the corner of the raster tile, and where that corner is in the tile of the gradient.
    x: f32,
    tile: i32,
    /// The column of the pattern for the first one.
    column: usize,
    m: [f32; 6],
}

/// How the colors of a gradient go on the pixels.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// They have no alpha.
    Solid,
    Over,
    /// From the picture of one tile, which has whole colors.
    Picture,
}

/// What the runs of one row share.
#[derive(Clone, Copy)]
struct Line<'a> {
    kind: Kind,
    way: Way,
    space: Option<Space>,
    step: f32,
    y: f32,
    dither: &'a [f32; 8],
}

/// The colors of `N` pixels from the pixel `i` of `run`, with the pattern.
#[inline(always)]
fn colors<const WIDE: bool, const N: usize>(walk: &mut Walk, run: &Run, line: Line, i: usize) -> [[f32; N]; 4] {
    let mut p = walk.at::<WIDE, N>(place::<WIDE, N>(line.kind, &run.m, run.x + i as f32 * line.step, line.step, line.y));
    if let Some(space) = line.space {
        p = space.to_srgb::<WIDE, N>(p);
    }
    let a = p[3];
    for p in &mut p[..3] {
        *p = std::array::from_fn(|k| within(mad::<WIDE>(line.dither[(run.column + i + k) & 7], 1.0 / 255.0, p[k]), a[k]));
    }
    p
}

/// Put `run` in `row`, over the pixels `under`.
#[inline(always)]
fn fill_body<const WIDE: bool>(walk: &mut Walk, run: &Run, line: Line, row: &mut [u32], under: &[u32]) {
    // Along y only: the color is the same, and the pattern starts again after 8 pixels.
    let flat = line.kind == Kind::Line && run.m[0] == 0.0;
    let mut p = [[0.0; 8]; 4];
    for (i, (row, under)) in row.chunks_mut(8).zip(under.chunks(8)).enumerate() {
        if i == 0 || !flat {
            p = colors::<WIDE, 8>(walk, run, line, i * 8);
        }
        let [r, g, b, a] = &p;
        let pack = |v: [[u32; 8]; 4]| -> [u32; 8] { std::array::from_fn(|k| v[3][k] << 24 | v[0][k] << 16 | v[1][k] << 8 | v[2][k]) };
        let mut u = [0; 8];
        u[..under.len()].copy_from_slice(under);
        let out: [u32; 8] = match line.way {
            Way::Solid => std::array::from_fn(|k| 0xff00_0000 | whole(r[k]) << 16 | whole(g[k]) << 8 | whole(b[k])),
            Way::Over => pack(std::array::from_fn(|c| std::array::from_fn(|k| whole(mad::<WIDE>(part_of(u[k], c), 1.0 - a[k], p[c][k]))))),
            Way::Picture => {
                let s = pack(p.map(|v| v.map(whole)));
                std::array::from_fn(|k| tint_one(s[k], u[k]))
            }
        };
        row.copy_from_slice(&out[..row.len()]);
    }
}

/// `fill_body` with the instructions of the processor.
fn fill(walk: &mut Walk, run: &Run, line: Line, row: &mut [u32], under: &[u32]) {
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx2,fma")]
        fn with(walk: &mut Walk, run: &Run, line: Line, row: &mut [u32], under: &[u32]) {
            fill_body::<true>(walk, run, line, row, under);
        }
        if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            // SAFETY: the processor has the features.
            return unsafe { with(walk, run, line, row, under) };
        }
    }
    fill_body::<{ cfg!(target_arch = "aarch64") }>(walk, run, line, row, under);
}

/// Where the tile coordinate of canvas pixels comes from, along one axis.
#[derive(Clone, Copy)]
struct Axis {
    /// The coordinate of canvas pixel 0, and the step for each pixel.
    zero: f32,
    step: f32,
    size: f32,
}

impl Axis {
    #[inline]
    fn at(self, p: i32) -> f32 {
        let u = self.zero + p as f32 * self.step;
        if u >= 0.0 && u < self.size { u } else { u.rem_euclid(self.size) }
    }
}

/// What cuts a gradient.
pub enum Edge<'a> {
    Box,
    Round(Shape),
    Cover(&'a crate::canvas::Cover),
}

impl Canvas<'_> {
    /// Draw `g` inside `r` and `clip`. `off` moves the page, and `s` is the device pixels for each CSS pixel. `r`, `clip` and `shape` are
    /// in device pixels. `row` is a buffer that stays between calls. Not inline: the loop of a display list is hot.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn draw_gradient(&mut self, r: IRect, clip: IRect, off: (i32, i32), s: f32, g: &Paint, ramp: &[Entry], edge: Edge<'_>, row: &mut Vec<u32>) {
        let (shape, cover) = match edge {
            Edge::Box => (None, None),
            Edge::Round(s) => (Some(s), None),
            Edge::Cover(c) => (None, Some(c)),
        };
        let mut r = r;
        let axis = |off: i32, origin: i32, size: u32| Axis { zero: (0.5 - off as f32) / s - origin as f32, step: 1.0 / s, size: size as f32 };
        let (xs, ys) = (axis(off.0, g.origin.0, g.tile.0), axis(off.1, g.origin.1, g.tile.1));
        // Without a repeat, the picture is the one tile.
        let edge = |from: i32, len: u32, off: i32| ((from as f32 * s).round() as i32 + off, ((from + len as i32) as f32 * s).round() as i32 + off);
        if !g.repeat.0 {
            let (a, b) = edge(g.origin.0, g.tile.0, off.0);
            (r.x0, r.x1) = (r.x0.max(a), r.x1.min(b));
        }
        if !g.repeat.1 {
            let (a, b) = edge(g.origin.1, g.tile.1, off.1);
            (r.y0, r.y1) = (r.y0.max(a), r.y1.min(b));
        }
        let (ends, last) = (g.ends, (edge(g.origin.0, g.tile.0, off.0).1 - 1, edge(g.origin.1, g.tile.1, off.1).1 - 1));
        let vis = r.intersect(clip).intersect(self.bounds()).intersect(shape.as_ref().map_or(r, |s| s.r)).intersect(cover.map_or(r, |c| c.r));
        let ramp = &ramp[g.ramp.0 as usize..g.ramp.1 as usize];
        if vis.is_empty() || ramp.is_empty() {
            return;
        }
        let mut walk = Walk { ramp, period: g.period, gaps: g.gaps, lo: 0.0, hi: 0.0, f: [0.0; 4], b: [0.0; 4] };
        // One tile holds all: Chrome draws it in place, with the numbers of the raster tile. It draws the others from the picture of one tile.
        let one = |a: Axis, from: i32, to: i32| a.zero + from as f32 * a.step >= 0.0 && a.zero + (to - 1) as f32 * a.step < a.size;
        let placed = s == 1.0 && !g.tiled && one(xs, r.x0, r.x1) && one(ys, r.y0, r.y1);
        // Where the raster tile of a pixel starts.
        let nest = self.nest;
        // The pattern starts at the raster tile of the page, or at the corner of the picture of one tile.
        let pattern = |p: i32, off: i32, (by, from): (i32, i32), origin: i32, size: u32| {
            let p = p - off;
            (if placed || s != 1.0 { p - (nest.tile(p + by) - by).max(from) } else { (p - origin).rem_euclid(size as i32) } & 7) as usize
        };
        let mut runs: Vec<Run> = Vec::new();
        let mut from = vis.x0;
        while from < vis.x1 {
            let tile = nest.tile(from - off.0 + nest.x) - nest.x;
            // The next raster tile, or the next tile of the gradient.
            let next = tile.saturating_add(nest.step + 1).saturating_add(off.0);
            let u = xs.at(from);
            let to = vis.x1.min(if placed { next } else { from.saturating_add((((xs.size - u) / xs.step).ceil() as i32).max(1)) }).min(if s == 1.0 { vis.x1 } else { next });
            let (x, tile) = if placed { ((from - off.0 - tile) as f32 + 0.5, tile - g.origin.0) } else { (u, 0) };
            runs.push(Run { from, to, x, tile, column: pattern(from, off.0, (nest.x, nest.from.0), g.origin.0, g.tile.0), m: [0.0; 6] });
            from = to;
        }
        let way = if g.opaque { Way::Solid } else if placed { Way::Over } else { Way::Picture };
        row.clear();
        row.resize((vis.x1 - vis.x0) as usize, 0);
        let stride = self.width as usize;
        // The corners, and the columns before and after which they are.
        let round = shape.as_ref().and_then(|s| crate::round::Round::slid(s, None, self.by));
        let (left, right) = round.as_ref().map_or((vis.x0, vis.x1), |r| r.middle());
        let mut last_tile = None;
        for y in vis.y0..vis.y1 {
            let cov = round.as_ref().map_or(&[][..], |r| r.row(y));
            let (at, tile) = if placed {
                let tile = nest.tile(y - off.1 + nest.y) - nest.y;
                ((y - off.1 - tile) as f32 + 0.5, tile - g.origin.1)
            } else {
                (ys.at(y), 0)
            };
            if last_tile != Some(tile) {
                last_tile = Some(tile);
                runs.iter_mut().for_each(|r| r.m = g.field.numbers((r.tile as f32, tile as f32)));
            }
            let dither = &DITHER[pattern(y, off.1, (nest.y, nest.from.1), g.origin.1, g.tile.1)];
            let line = Line { kind: g.field.kind(), way, space: g.space, step: xs.step, y: at, dither };
            let under = &self.pixels[y as usize * stride + vis.x0 as usize..][..row.len()];
            for run in &runs {
                let part = (run.from - vis.x0) as usize..(run.to - vis.x0) as usize;
                fill(&mut walk, run, line, &mut row[part.clone()], &under[part]);
            }
            // `cov` of the color of the pixel `x`, over `u`.
            let mut edge = |x: i32, u: u32, cov: u8| {
                let run = &runs[runs.partition_point(|r| r.to <= x)];
                let p = colors::<false, 1>(&mut walk, run, line, (x - run.from) as usize).map(|v| v[0]);
                // The picture of one tile has whole colors.
                rim(if placed { p } else { p.map(|v| whole(v) as f32 * (1.0 / 255.0)) }, u, cov)
            };
            if let Some(round) = &round {
                for x in (vis.x0..left.min(vis.x1)).chain(right.max(vis.x0)..vis.x1) {
                    let (at, cov) = ((x - vis.x0) as usize, cov[round.col(x)]);
                    if cov < 255 {
                        row[at] = edge(x, under[at], cov);
                    }
                }
            }
            if ends != (255, 255) {
                for x in vis.x0..vis.x1 {
                    let cov = if y == last.1 { ends.1 } else { 255 }.min(if x == last.0 { ends.0 } else { 255 });
                    if cov < 255 {
                        let at = (x - vis.x0) as usize;
                        row[at] = edge(x, under[at], cov);
                    }
                }
            }
            if let Some(c) = cover {
                let from = (y - c.r.y0) as usize * (c.r.x1 - c.r.x0) as usize;
                for x in vis.x0..vis.x1 {
                    let (at, k) = ((x - vis.x0) as usize, from + (x - c.r.x0) as usize);
                    match c.mask[k] {
                        0 => row[at] = under[at],
                        255 => {}
                        cov => row[at] = edge(x, under[at], cov),
                    }
                    if let Some(&cov) = c.again.get(k).filter(|&&c| c != 0) {
                        row[at] = edge(x, row[at], cov);
                    }
                }
            }
            self.put_row(y, vis.x0, row, shape.as_ref().filter(|_| round.is_none()));
        }
    }

    /// Put the finished colors `row` on the line `y` from `x0`, cut by the corners of `shape` that are too big for a mask. The row is inside
    /// the canvas.
    fn put_row(&mut self, y: i32, x0: i32, row: &[u32], shape: Option<&Shape>) {
        let x1 = x0 + row.len() as i32;
        // The pixels from `left` to `right` are whole. The others are in a corner.
        let (left, right) = shape.map_or((x0, x1), |s| {
            let (l, r) = s.zone(y);
            let left = (s.r.x0 + l).clamp(x0, x1);
            (left, (s.r.x1 - r).clamp(left, x1))
        });
        let at = y as usize * self.width as usize;
        self.pixels[at + left as usize..at + right as usize].copy_from_slice(&row[(left - x0) as usize..(right - x0) as usize]);
        if let Some(s) = shape {
            for x in (x0..left).chain(right..x1) {
                self.plot(x, y, row[(x - x0) as usize], s.cov(x, y));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_polynomial_functions_are_close() {
        for (x, y, t) in [(0.0, -1.0, 0.75), (1.0, -1.0, 0.875), (1.0, 0.0, 0.0), (0.0, 1.0, 0.25), (-1.0, 0.0, 0.5), (-1.0, -1.0, 0.625)] {
            assert!((turns::<false>(x, y) - t).abs() < 1e-4, "({x}, {y}): {}", turns::<false>(x, y));
        }
        for x in [0.001f32, 0.125, 0.5, 0.75, 1.0] {
            assert!((log2(x) - x.log2()).abs() < 1e-3, "{x}");
            assert!((exp2(x.log2()) - x).abs() < 1e-3, "{x}");
        }
    }
}
