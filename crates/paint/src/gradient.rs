//! Draw a CSS gradient (`docs/internal/design-css-gradients.md`). No bitmap. Each pixel takes the color at its center from the stops
//! (`Walk`), as a float, and the pattern of Skia (`DITHER`) before it is rounded. `Gradient::new` turns the computed value and the size of one tile into numbers. `Canvas::draw_gradient` draws them.

use crate::canvas::{Canvas, IRect, Shape, tint_one};
use bare_css::calc::Linear;
use bare_css::color::Color;
use bare_css::gradient::{Form, Gradient as Css, Mix, Stop};

/// One place of the ramp: `t`, the premultiplied color there (r, g, b of 0 to 255 times the alpha of 0 to 1, then the alpha of 0 to
/// 255), and the same color as `0xAARRGGBB`.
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
    /// The distance from (`cx`, `cy`), with `kx` and `ky` the inverse radii.
    Round { cx: f32, cy: f32, kx: f32, ky: f32 },
    /// `Round` after any matrix: an oval that is turned.
    Oval { cx: f32, cy: f32, m: [f32; 4] },
    /// The turns clockwise around (`cx`, `cy`), from the angle that `sin` and `cos` turn to the right.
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
    /// For an SVG shape: its outline in `DisplayList::segs`.
    pub(crate) path: Option<(u32, u32, crate::svg::How)>,
    field: Field,
    /// The entries in `DisplayList::ramp`.
    ramp: (u32, u32),
    /// The first place and the length of one period, for a repeating gradient.
    period: Option<(f32, f32)>,
    opaque: bool,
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
        let mut push = |pos, [a, r, g, b]: [f32; 4]| ramp.push(Entry { pos, pre: [r * a, g * a, b * a, a * 255.0], packed: 0 });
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
            shape: u32::MAX,
            path: None,
            field,
            ramp: (from, ramp.len() as u32),
            period: (server.repeat && last > first).then_some((0.0, 1.0)),
            opaque: server.stops.iter().all(|s| s.2 >= 1.0),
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
    let (sin, cos) = f64::from(90.0 - deg).to_radians().sin_cos();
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
    let c = (f64::from(sin) * f64::from(a.1) + f64::from(1.0 - cos) * f64::from(a.0)) as f32 - a.0;
    Field::Line { a: cos * k, b: -sin * k, c: c * k }
}

/// `a * b + c` with one rounding, as the processor does it for Skia. The product of two `f32` is exact in `f64`.
#[inline(always)]
fn fma(a: f32, b: f32, c: f32) -> f32 {
    (f64::from(a) * f64::from(b) + f64::from(c)) as f32
}

/// The turns (0 to 1) clockwise from the right of the point (`x`, `y`), with `y` down: the polynomial of Skia (`xy_to_unit_angle`).
#[inline]
fn turns(x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let max = ax.max(ay);
    if max == 0.0 {
        return 0.0;
    }
    let m = ax.min(ay) / max;
    let s = m * m;
    let mut a = m * (0.159_121_17 + s * (-0.051_853_97 + s * (0.024_761_02 + s * -0.007_054_738_2)));
    if ax < ay {
        a = 0.25 - a;
    }
    if x < 0.0 {
        a = 0.5 - a;
    }
    if y < 0.0 {
        a = 1.0 - a;
    }
    a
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
    let a = f32::from(c.a) / 255.0;
    [f32::from(c.r) * a, f32::from(c.g) * a, f32::from(c.b) * a, f32::from(c.a)]
}

/// `pre` for sRGB and alpha of 0 to 1.
fn pre_fine([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [r * a, g * a, b * a, a].map(|v| v * 255.0)
}

fn pack(p: [f32; 4]) -> u32 {
    let a = p[3];
    if a < 0.5 {
        return 0;
    }
    let k = 255.0 / a;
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
    if let Some(space) = space {
        // Between two stops the colors are on a curve in sRGB. Short lines of a few pixels each stay on it.
        let color = |e: &Entry| {
            let [r, g, b, a] = e.pre;
            if a > 0.0 { [r / a, g / a, b / a, a / 255.0] } else { [0.0; 4] }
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
                (Field::Round { cx, cy, kx: 1.0 / rx, ky: 1.0 / ry }, rx)
            }
            // Its places are percents of a turn, with no pixels.
            // The turns of Skia start at the right, so the points turn by the angle less 90 degrees.
            Form::Conic { from, at } => {
                let a = f64::from(from).to_radians();
                (Field::Turn { cx: px(&at[0], w), cy: px(&at[1], h), sin: -a.cos() as f32, cos: a.sin() as f32 }, 1.0)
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
        let opaque = ramp[start..].iter().all(|e| e.packed >> 24 == 255);
        Paint { tile, origin, repeat, ends: (255, 255), shape: u32::MAX, path: None, field, ramp: (start as u32, ramp.len() as u32), period, opaque }
    }
}

/// The two radii of a radial gradient (CSS Images 3, 3.6.1).
fn radii(circle: bool, size: bare_css::gradient::Size, (cx, cy): (f32, f32), (w, h): (f32, f32)) -> (f32, f32) {
    use bare_css::gradient::Size;
    let (near, far) = (((cx.abs()).min((w - cx).abs()), (cy.abs()).min((h - cy).abs())), ((cx.abs()).max((w - cx).abs()), (cy.abs()).max((h - cy).abs())));
    let both = |r: f32| (r, r);
    match size {
        Size::Circle(r) => both(r.px() + r.pct() * w / 100.0),
        Size::Ellipse(x, y) => (x.px() + x.pct() * w / 100.0, y.px() + y.pct() * h / 100.0),
        Size::ClosestSide if circle => both(near.0.min(near.1)),
        Size::FarthestSide if circle => both(far.0.max(far.1)),
        Size::ClosestSide => near,
        Size::FarthestSide => far,
        Size::ClosestCorner if circle => both((near.0 * near.0 + near.1 * near.1).sqrt()),
        Size::FarthestCorner if circle => both((far.0 * far.0 + far.1 * far.1).sqrt()),
        // The shape of the ellipse of the sides, through the corner.
        Size::ClosestCorner => (near.0 * std::f32::consts::SQRT_2, near.1 * std::f32::consts::SQRT_2),
        Size::FarthestCorner => (far.0 * std::f32::consts::SQRT_2, far.1 * std::f32::consts::SQRT_2),
    }
}

/// The color at `t`. `k` is the entry of the last read: the next place is nearly always in the same segment.
#[inline]
fn color_at(ramp: &[Entry], period: Option<(f32, f32)>, mut t: f32, k: &mut usize) -> u32 {
    if let Some((first, size)) = period {
        t = first + frac((t - first) / size) * size;
    }
    if t < ramp[*k].pos || ramp.get(*k + 1).is_some_and(|e| t >= e.pos) {
        // Two entries at one place (a hard stop): the later one counts.
        *k = ramp.partition_point(|e| e.pos <= t).saturating_sub(1);
    }
    let a = &ramp[*k];
    match ramp.get(*k + 1) {
        Some(b) if t > a.pos && a.packed != b.packed => pack(mix(a.pre, b.pre, (t - a.pos) / (b.pos - a.pos))),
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
    let mut k = 0;
    let mut out = Vec::with_capacity(size.0 as usize * size.1 as usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let (u, v) = (x as f32 + 0.5, y as f32 + 0.5);
            let t = match g.field {
                Field::Line { a, b, c } => fma(u, a, fma(v, b, c)),
                Field::Round { cx, cy, kx, ky } => ((u - cx) * kx).hypot((v - cy) * ky),
                Field::Oval { cx, cy, m } => ((u - cx) * m[0] + (v - cy) * m[2]).hypot((u - cx) * m[1] + (v - cy) * m[3]),
                Field::Turn { cx, cy, sin, cos } => turns(cos * (u - cx) + sin * (v - cy), cos * (v - cy) - sin * (u - cx)),
            };
            out.push(color_at(&ramp, g.period, t, &mut k));
        }
    }
    out
}

/// The color along `t`, premultiplied, 0 to 255. It keeps the line of the segment of the last read: the next place is nearly always in it.
struct Walk<'a> {
    ramp: &'a [Entry],
    period: Option<(f32, f32)>,
    /// The segment, and its color `t * f + b`.
    lo: f32,
    hi: f32,
    f: [f32; 4],
    b: [f32; 4],
}

impl<'a> Walk<'a> {
    fn new(ramp: &'a [Entry], period: Option<(f32, f32)>) -> Walk<'a> {
        Walk { ramp, period, lo: 0.0, hi: 0.0, f: [0.0; 4], b: [0.0; 4] }
    }

    #[inline(always)]
    fn at(&mut self, mut t: f32) -> [f32; 4] {
        if let Some((first, size)) = self.period {
            t = first + frac((t - first) / size) * size;
        }
        if !(t >= self.lo && t < self.hi) {
            self.seek(t);
        }
        std::array::from_fn(|i| t * self.f[i] + self.b[i])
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
                let f: [f32; 4] = std::array::from_fn(|i| (b.pre[i] - a.pre[i]) / (b.pos - a.pos));
                (a.pos, b.pos, (f, std::array::from_fn(|i| a.pre[i] - a.pos * f[i])))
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
}

impl Nest {
    /// A canvas that starts where the page starts.
    pub const PAGE: Nest = Nest { x: 0, y: 0, step: 254 };

    /// The surface `r`. Chrome draws a small one in one tile, and a long one in tiles of 512 pixels (`TileManager`).
    pub fn surface(r: IRect) -> Nest {
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        let step = if w.max(h) <= 512 { 1 << 20 } else if w.min(h) <= 256 { 510 } else { 254 };
        Nest { x: -r.x0, y: -r.y0, step }
    }

    /// The layer of the box `r` (`Item::PushEdge`), which starts where the box starts. A box in more than one raster tile keeps the tiles of the page.
    pub fn layer(self, r: IRect) -> Nest {
        let one = |a: i32, b: i32| self.tile(a) == self.tile(b - 1);
        if one(r.x0 + self.x, r.x1 + self.x) && one(r.y0 + self.y, r.y1 + self.y) { Nest { x: -r.x0, y: -r.y0, step: 1 << 20 } } else { self }
    }

    /// `raster_tile`, here.
    #[inline(always)]
    pub fn tile(self, p: i32) -> i32 {
        if self.step == 254 { raster_tile(p) } else { (p - 1).max(0) / self.step * self.step }
    }
}

/// The color `p` with `d` of the pattern, over the pixel `under`.
#[inline(always)]
fn over(p: [f32; 4], d: f32, under: u32) -> u32 {
    let u = [under >> 16 & 255, under >> 8 & 255, under & 255, under >> 24].map(|c| c as f32);
    let rest = 1.0 - p[3] / 255.0;
    // 2^23: the sum has the whole number in its low bits, rounded to the nearest one.
    let d = [d, d, d, 0.0];
    let c: [u32; 4] = std::array::from_fn(|i| ((p[i] + d[i]).max(0.0).min(p[3]) + u[i] * rest + 8_388_608.0).to_bits());
    (c[3] & 255) << 24 | (c[0] & 255) << 16 | (c[1] & 255) << 8 | c[2] & 255
}

/// The color `p` with `d` of the pattern, in the picture of one tile.
#[inline(always)]
fn level(p: [f32; 4], d: f32) -> u32 {
    let c = [p[3], (p[0] + d).max(0.0).min(p[3]), (p[1] + d).max(0.0).min(p[3]), (p[2] + d).max(0.0).min(p[3])];
    c.iter().fold(0, |out, v| out << 8 | (v + 8_388_608.0).to_bits() & 255)
}

/// `cov` of the color `p` with `d` of the pattern, over the pixel `under`: a pixel on the edge of a shape.
fn rim((p, d): ([f32; 4], f32), under: u32, cov: u8) -> u32 {
    let u = [under >> 16 & 255, under >> 8 & 255, under & 255, under >> 24].map(|c| c as f32);
    let d = [d, d, d, 0.0];
    let (cov, a) = (f32::from(cov) * (1.0 / 255.0), p[3] / 255.0);
    let c: [u32; 4] = std::array::from_fn(|i| {
        let s = (p[i] + d[i]).max(0.0).min(p[3]);
        // Skia has two ways: it blends with the coverage last when the color has no alpha.
        (if a == 1.0 { fma(s - u[i], cov, u[i]) } else { fma(u[i], 1.0 - a * cov, s * cov) } + 8_388_608.0).to_bits() & 255
    });
    c[3] << 24 | c[0] << 16 | c[1] << 8 | c[2]
}

/// `over` for a color with no alpha.
#[inline(always)]
fn solid(p: [f32; 4], d: f32) -> u32 {
    let c: [u32; 4] = std::array::from_fn(|i| ((p[i] + d).max(0.0).min(255.0) + 8_388_608.0).to_bits());
    0xff00_0000 | (c[0] & 255) << 16 | (c[1] & 255) << 8 | c[2] & 255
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
        let mut walk = Walk::new(ramp, g.period);
        // One tile holds all: Chrome draws it in place, with the numbers of the raster tile. It draws the others from the picture of one tile.
        let one = |a: Axis, from: i32, to: i32| a.zero + from as f32 * a.step >= 0.0 && a.zero + (to - 1) as f32 * a.step < a.size;
        let placed = s == 1.0 && one(xs, r.x0, r.x1) && one(ys, r.y0, r.y1);
        // Where the raster tile of a pixel starts.
        let nest = self.nest;
        let tile = |p: i32, by: i32| nest.tile(p + by) - by;
        // The pattern starts at the raster tile of the page, or at the corner of the picture of one tile.
        let place = |p: i32, off: i32, by: i32, origin: i32, size: u32| {
            let p = p - off;
            if placed || s != 1.0 {
                return ((p - tile(p, by)) & 7) as usize;
            }
            let p = p - origin;
            (if (0..size as i32).contains(&p) { p } else { p.rem_euclid(size as i32) } & 7) as usize
        };
        // The picture of one tile has whole colors.
        let texel = |p: [f32; 4], d: f32| if placed { (p, d) } else { ([16, 8, 0, 24].map(|by| (level(p, d) >> by & 255) as f32), 0.0) };
        let column = |x| place(x, off.0, nest.x, g.origin.0, g.tile.0);
        row.clear();
        row.resize((vis.x1 - vis.x0) as usize, 0);
        let stride = self.width as usize;
        // The corners, and the columns before and after which they are.
        let round = shape.as_ref().and_then(|s| crate::round::Round::slid(s, None, self.by));
        let (left, right) = round.as_ref().map_or((vis.x0, vis.x1), |r| r.middle());
        for y in vis.y0..vis.y1 {
            let cov = round.as_ref().map_or(&[][..], |r| r.row(y));
            let v = ys.at(y);
            let dither = &DITHER[place(y, off.1, nest.y, g.origin.1, g.tile.1)];
            let under = &self.pixels[y as usize * stride + vis.x0 as usize..][..row.len()];
            macro_rules! each {
                ($color:expr) => { each!((vis.x0, vis.x1), $color) };
                (($from:expr, $to:expr), $color:expr) => {{
                    #[allow(unused_mut)]
                    let mut color = $color;
                    let part = ($from - vis.x0) as usize..($to - vis.x0) as usize;
                    let columns = row[part.clone()].iter_mut().zip(&under[part]).zip($from..);
                    if g.opaque {
                        columns.for_each(|((p, _), x)| *p = solid(color(x), dither[column(x)]));
                    } else if placed {
                        columns.for_each(|((p, &u), x)| *p = over(color(x), dither[column(x)], u));
                    } else {
                        columns.for_each(|((p, &u), x)| *p = tint_one(level(color(x), dither[column(x)]), u));
                    }
                    if let Some(round) = &round {
                        for x in ($from..left.min($to)).chain(right.max($from)..$to) {
                            let (at, cov) = ((x - vis.x0) as usize, cov[round.col(x)]);
                            if cov < 255 {
                                row[at] = rim(texel(color(x), dither[column(x)]), under[at], cov);
                            }
                        }
                    }
                    if ends != (255, 255) {
                        for x in $from..$to {
                            let cov = if y == last.1 { ends.1 } else { 255 }.min(if x == last.0 { ends.0 } else { 255 });
                            if cov < 255 {
                                let at = (x - vis.x0) as usize;
                                row[at] = rim(texel(color(x), dither[column(x)]), under[at], cov);
                            }
                        }
                    }
                    if let Some(c) = cover {
                        let from = (y - c.r.y0) as usize * (c.r.x1 - c.r.x0) as usize;
                        for x in $from..$to {
                            let (at, k) = ((x - vis.x0) as usize, from + (x - c.r.x0) as usize);
                            match c.mask[k] {
                                0 => row[at] = under[at],
                                255 => {}
                                cov => row[at] = rim(texel(color(x), dither[column(x)]), under[at], cov),
                            }
                            if let Some(&cov) = c.again.get(k).filter(|&&c| c != 0) {
                                row[at] = rim(texel(color(x), dither[column(x)]), row[at], cov);
                            }
                        }
                    }
                }};
            }
            match g.field {
                // Along y only: one color for the row.
                Field::Line { a, b, c } if a == 0.0 => {
                    let down = |y: i32| {
                        let (py, ty) = (y - off.1, tile(y - off.1, nest.y));
                        fma((py - ty) as f32 + 0.5, b, (f64::from(b) * f64::from(ty - g.origin.1)) as f32 + c)
                    };
                    let color = walk.at(if placed { down(y) } else { fma(v, b, c) });
                    each!(|_| color)
                }
                Field::Line { a, b, c } if placed => {
                    let (py, ty) = (y - off.1, tile(y - off.1, nest.y));
                    let mut from = vis.x0;
                    while from < vis.x1 {
                        // The columns of one raster tile.
                        let tx = tile(from - off.0, nest.x);
                        let to = vis.x1.min(tx + nest.step + 1 + off.0);
                        let c = (f64::from(a) * f64::from(tx - g.origin.0) + f64::from(b) * f64::from(ty - g.origin.1)) as f32 + c;
                        let base = f64::from(fma((py - ty) as f32 + 0.5, b, c));
                        let (a, zero) = (f64::from(a), 0.5 - f64::from(tx + off.0));
                        each!((from, to), |x| walk.at(((f64::from(x) + zero) * a + base) as f32));
                        from = to;
                    }
                }
                Field::Line { a, b, c } => {
                    let base = fma(v, b, c);
                    each!(|x| walk.at(fma(xs.at(x), a, base)))
                }
                Field::Round { cx, cy, kx, ky } => {
                    let dy = (v - cy) * ky;
                    each!(|x| {
                        let dx = (xs.at(x) - cx) * kx;
                        walk.at((dx * dx + dy * dy).sqrt())
                    })
                }
                Field::Oval { cx, cy, m } => {
                    let (ax, ay) = ((v - cy) * m[2], (v - cy) * m[3]);
                    each!(|x| {
                        let u = xs.at(x) - cx;
                        let (dx, dy) = (u * m[0] + ax, u * m[1] + ay);
                        walk.at((dx * dx + dy * dy).sqrt())
                    })
                }
                Field::Turn { cx, cy, sin, cos } => {
                    let dy = v - cy;
                    each!(|x| {
                        let dx = xs.at(x) - cx;
                        walk.at(turns(cos * dx + sin * dy, cos * dy - sin * dx))
                    })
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
            assert!((turns(x, y) - t).abs() < 1e-4, "({x}, {y}): {}", turns(x, y));
        }
        for x in [0.001f32, 0.125, 0.5, 0.75, 1.0] {
            assert!((log2(x) - x.log2()).abs() < 1e-3, "{x}");
            assert!((exp2(x.log2()) - x).abs() < 1e-3, "{x}");
        }
    }
}
