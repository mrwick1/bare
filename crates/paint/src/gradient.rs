//! Draw a CSS gradient (`docs/internal/design-css-gradients.md`). No bitmap and no color table: each pixel takes the color at its center
//! from the stops. `Gradient::new` turns the computed value and the size of one tile into numbers. `Canvas::draw_gradient` draws them.

use crate::canvas::{Canvas, IRect, Shape, blend};
use bare_css::calc::Linear;
use bare_css::color::Color;
use bare_css::gradient::{Form, Gradient as Css, Stop};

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
    /// The turns clockwise from `from`, around (`cx`, `cy`).
    Turn { cx: f32, cy: f32, from: f32 },
}

/// One gradient of a box.
#[derive(Debug, Clone, Copy)]
pub struct Paint {
    /// The size of one tile, where the first one starts (page pixels), and whether it repeats along x and y.
    pub tile: (u32, u32),
    pub origin: (i32, i32),
    pub repeat: (bool, bool),
    /// The place of the round corners in `DisplayList::shapes`, or `u32::MAX`.
    pub shape: u32,
    field: Field,
    /// The entries in `DisplayList::ramp`.
    ramp: (u32, u32),
    /// The first place and the length of one period, for a repeating gradient.
    period: Option<(f32, f32)>,
    opaque: bool,
}

/// The sine and cosine of an angle in degrees. Exact for the right angles, which are most of them.
fn direction(deg: f32) -> (f32, f32) {
    let deg = deg.rem_euclid(360.0);
    match deg {
        0.0 => (0.0, 1.0),
        90.0 => (1.0, 0.0),
        180.0 => (0.0, -1.0),
        270.0 => (-1.0, 0.0),
        _ => {
            let (s, c) = f64::from(deg).to_radians().sin_cos();
            (s as f32, c as f32)
        }
    }
}

/// The turns (0 to 1) clockwise from up of the point (`x`, `y`), with `y` down. A polynomial: the error is under 0.002 degrees, and libm
/// is not linked for it.
fn turns(x: f32, y: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let max = ax.max(ay);
    if max == 0.0 {
        return 0.0;
    }
    let m = ax.min(ay) / max;
    let s = m * m;
    let mut a = m * (0.999_866 + s * (-0.330_299_5 + s * (0.180_141 + s * (-0.085_133 + s * 0.020_835_1)))) / std::f32::consts::TAU;
    // `a` is from the near axis. Make it from up.
    if ax > ay {
        a = 0.25 - a;
    }
    if y > 0.0 {
        a = 0.5 - a;
    }
    if x < 0.0 {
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
fn resolve(stops: &[Stop], length: f32, current: Color, out: &mut Vec<Entry>) {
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
        let color = if s.hint { [f32::NAN; 4] } else { pre(s.color.unwrap_or(current)) };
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
        let line = |dx: f32, dy: f32| {
            let length = ((w * dx).abs() + (h * dy).abs()).max(1e-3);
            (Field::Line { a: dx / length, b: dy / length, c: 0.5 - (w * dx + h * dy) / (2.0 * length) }, length)
        };
        let (field, length) = match css.form {
            Form::Linear(deg) => {
                let (s, c) = direction(deg);
                line(s, -c)
            }
            // The line is square to the diagonal between the two other corners.
            Form::Corner { right, bottom } => {
                let d = (w * w + h * h).sqrt().max(1e-3);
                line(if right { h / d } else { -h / d }, if bottom { w / d } else { -w / d })
            }
            Form::Radial { circle, size, at } => {
                let (cx, cy) = (px(&at[0], w), px(&at[1], h));
                let (rx, ry) = radii(circle, size, (cx, cy), (w, h));
                let (rx, ry) = (rx.max(1e-3), ry.max(1e-3));
                (Field::Round { cx, cy, kx: 1.0 / rx, ky: 1.0 / ry }, rx)
            }
            // Its places are percents of a turn, with no pixels.
            Form::Conic { from, at } => (Field::Turn { cx: px(&at[0], w), cy: px(&at[1], h), from: from / 360.0 }, 1.0),
        };
        let start = ramp.len();
        resolve(&css.stops, length, current, ramp);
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
        let opaque = ramp[start..].iter().all(|e| e.packed >> 24 == 255);
        Paint { tile, origin, repeat, shape: u32::MAX, field, ramp: (start as u32, ramp.len() as u32), period, opaque }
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
        t -= ((t - first) / size).floor() * size;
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

impl Canvas<'_> {
    /// Draw `g` inside `r` and `clip`. `off` moves the page, and `s` is the device pixels for each CSS pixel. `r`, `clip` and `shape` are
    /// in device pixels. `row` is a buffer that stays between calls. Not inline: the loop of a display list is hot.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub fn draw_gradient(&mut self, r: IRect, clip: IRect, off: (i32, i32), s: f32, g: &Paint, ramp: &[Entry], shape: Option<Shape>, row: &mut Vec<u32>) {
        let mut vis = r.intersect(clip).intersect(self.bounds());
        let axis = |off: i32, origin: i32, size: u32| Axis { zero: (0.5 - off as f32) / s - origin as f32, step: 1.0 / s, size: size as f32 };
        let (xs, ys) = (axis(off.0, g.origin.0, g.tile.0), axis(off.1, g.origin.1, g.tile.1));
        // Without a repeat, the picture is the one tile.
        let edge = |from: i32, len: u32, off: i32| ((from as f32 * s).round() as i32 + off, ((from + len as i32) as f32 * s).round() as i32 + off);
        if !g.repeat.0 {
            let (a, b) = edge(g.origin.0, g.tile.0, off.0);
            (vis.x0, vis.x1) = (vis.x0.max(a), vis.x1.min(b));
        }
        if !g.repeat.1 {
            let (a, b) = edge(g.origin.1, g.tile.1, off.1);
            (vis.y0, vis.y1) = (vis.y0.max(a), vis.y1.min(b));
        }
        let ramp = &ramp[g.ramp.0 as usize..g.ramp.1 as usize];
        if vis.is_empty() || ramp.is_empty() {
            return;
        }
        let mut k = 0;
        // Along y only: one color for each row, the same cost as a `background-color`.
        if let Field::Line { a: 0.0, b, c } = g.field {
            for y in vis.y0..vis.y1 {
                let color = color_at(ramp, g.period, ys.at(y) * b + c, &mut k);
                let line = IRect { y0: y, y1: y + 1, ..vis };
                match shape {
                    Some(shape) => self.fill_shape(&shape, color, line),
                    None => self.fill(line, color),
                }
            }
            return;
        }
        row.clear();
        row.resize((vis.x1 - vis.x0) as usize, 0);
        // Along x only: each row is the same.
        let along_x = matches!(g.field, Field::Line { b: 0.0, .. });
        for y in vis.y0..vis.y1 {
            if !along_x || y == vis.y0 {
                let v = ys.at(y);
                let columns = row.iter_mut().zip(vis.x0..);
                match g.field {
                    Field::Line { a, b, c } => {
                        let base = v * b + c;
                        columns.for_each(|(p, x)| *p = color_at(ramp, g.period, xs.at(x) * a + base, &mut k));
                    }
                    Field::Round { cx, cy, kx, ky } => {
                        let dy = (v - cy) * ky;
                        columns.for_each(|(p, x)| {
                            let dx = (xs.at(x) - cx) * kx;
                            *p = color_at(ramp, g.period, (dx * dx + dy * dy).sqrt(), &mut k);
                        });
                    }
                    Field::Turn { cx, cy, from } => columns.for_each(|(p, x)| {
                        let t = turns(xs.at(x) - cx, v - cy) - from;
                        *p = color_at(ramp, g.period, t - t.floor(), &mut k);
                    }),
                }
            }
            self.put_row(y, vis.x0, row, g.opaque, shape.as_ref());
        }
    }

    /// Put the colors `row` on the line `y` from `x0`, cut by the round corners of `shape`. The row is inside the canvas.
    fn put_row(&mut self, y: i32, x0: i32, row: &[u32], opaque: bool, shape: Option<&Shape>) {
        let x1 = x0 + row.len() as i32;
        // The pixels from `left` to `right` are whole. The others are in a corner.
        let (left, right) = shape.map_or((x0, x1), |s| {
            let (l, r) = s.zone(y);
            let left = (s.r.x0 + l).clamp(x0, x1);
            (left, (s.r.x1 - r).clamp(left, x1))
        });
        let at = y as usize * self.width as usize;
        let whole = &row[(left - x0) as usize..(right - x0) as usize];
        let dst = &mut self.pixels[at + left as usize..at + right as usize];
        if opaque {
            dst.copy_from_slice(whole);
        } else {
            for (d, &p) in dst.iter_mut().zip(whole) {
                *d = match p >> 24 {
                    255 => p,
                    0 => *d,
                    a => blend(p, *d, a),
                };
            }
        }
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
        for (x, y, t) in [(0.0, -1.0, 0.0), (1.0, -1.0, 0.125), (1.0, 0.0, 0.25), (0.0, 1.0, 0.5), (-1.0, 0.0, 0.75), (-1.0, -1.0, 0.875)] {
            assert!((turns(x, y) - t).abs() < 1e-5, "({x}, {y}): {}", turns(x, y));
        }
        for x in [0.001f32, 0.125, 0.5, 0.75, 1.0] {
            assert!((log2(x) - x.log2()).abs() < 1e-3, "{x}");
            assert!((exp2(x.log2()) - x).abs() < 1e-3, "{x}");
        }
    }
}
