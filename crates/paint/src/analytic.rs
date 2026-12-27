//! Fill an outline into a coverage mask, with the numbers that Chrome gets.
//!
//! Chrome draws a letter with the analytic anti-aliasing of Skia: `SkScan_AAAPath.cpp`, `SkAnalyticEdge.cpp` and
//! `SkEdgeBuilder.cpp`. This file is a port of the parts that a glyph needs. The rounding is a part of the result:
//! the ends of an edge snap to a quarter of a pixel in y, a curve is cut in a power of two of lines, and coverage is
//! added in 8 bits. An exact area is a better number, but not the same picture.
//!
//! The cost is O(edges * rows that they cross). It is paid once for each entry of the glyph cache.
//!
//! Skia: Copyright 2011 Google Inc. Its BSD 3-clause license is `data/licenses/skia.txt`.

/// 16.16 fixed point.
type Fixed = i32;
const ONE: Fixed = 1 << 16;
const MAX: Fixed = i32::MAX;
/// The sides of a mask that this file can fill: a coordinate times 2^18 must fit in 32 bits.
pub const MAX_SIDE: usize = 8000;

pub type Pt = (f32, f32);

/// One piece of an outline, in pixels, with y down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line(Pt, Pt),
    Quad(Pt, Pt, Pt),
    Cubic(Pt, Pt, Pt, Pt),
    /// With the weight of its middle point. `Seg::quads` makes quads of it: Skia does that in the numbers of a raster tile, and they round.
    Conic(Pt, Pt, Pt, f32),
}

impl Seg {
    pub fn start(&self) -> Pt {
        match *self {
            Seg::Line(a, _) | Seg::Quad(a, ..) | Seg::Cubic(a, ..) | Seg::Conic(a, ..) => a,
        }
    }
    pub fn end(&self) -> Pt {
        match *self {
            Seg::Line(_, b) | Seg::Quad(_, _, b) | Seg::Cubic(_, _, _, b) | Seg::Conic(_, _, b, _) => b,
        }
    }
    /// Move each point.
    pub fn each(&mut self, to: impl Fn(&mut Pt)) {
        match self {
            Seg::Line(a, b) => [a, b].into_iter().for_each(to),
            Seg::Quad(a, b, c) | Seg::Conic(a, b, c, _) => [a, b, c].into_iter().for_each(to),
            Seg::Cubic(a, b, c, d) => [a, b, c, d].into_iter().for_each(to),
        }
    }
    /// All points, and how many of them count.
    pub fn points(&self) -> ([Pt; 4], usize) {
        match *self {
            Seg::Line(a, b) => ([a, b, b, b], 2),
            Seg::Quad(a, b, c) | Seg::Conic(a, b, c, _) => ([a, b, c, c], 3),
            Seg::Cubic(a, b, c, d) => ([a, b, c, d], 4),
        }
    }
    /// Give this piece to `add`, a conic as its quads.
    pub fn quads(self, mut add: impl FnMut(Seg)) {
        let Seg::Conic(a, b, c, w) = self else { return add(self) };
        let mut quads = Vec::new();
        crate::round::conic(&mut quads, [a, b, c], w);
        quads.into_iter().for_each(add);
    }
}

fn mul(a: Fixed, b: Fixed) -> Fixed {
    ((a as i64 * b as i64) >> 16) as i32
}
fn ceil(x: Fixed) -> Fixed {
    x.wrapping_add(ONE - 1) & !(ONE - 1)
}
fn floor(x: Fixed) -> Fixed {
    x & !(ONE - 1)
}
fn ceil_int(x: Fixed) -> i32 {
    x.wrapping_add(ONE - 1) >> 16
}
fn snap_y(y: Fixed) -> Fixed {
    y.wrapping_add(ONE >> 3) >> 14 << 14
}

fn div(a: i32, b: i32) -> Fixed {
    (((a as i64) << 16) / b as i64).clamp(-(MAX as i64), MAX as i64) as i32
}

/// `2^22 / x`: the table of Skia holds the same numbers.
fn inverse(x: i32) -> i32 {
    if x == 0 { 0 } else { (1 << 22) / x }
}

fn quick_div(a: i32, b: i32) -> Fixed {
    if (8..1024).contains(&b.abs()) && a.abs() < 1 << 12 {
        return a.wrapping_mul(inverse(b)) >> 6;
    }
    div(a, b)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Line,
    Quad,
    Cubic,
}

#[derive(Clone, Copy)]
struct Edge {
    next: usize,
    prev: usize,
    x: Fixed,
    dx: Fixed,
    upper_x: Fixed,
    y: Fixed,
    upper_y: Fixed,
    lower_y: Fixed,
    /// `abs(1 / dx)`.
    dy: Fixed,
    kind: Kind,
    /// How many lines of the curve are left: positive for a quad, negative for a cubic.
    count: i32,
    shift: u32,
    winding: i32,
    // The curve, cut in lines by forward differences.
    cx: Fixed,
    cy: Fixed,
    cdx: Fixed,
    cdy: Fixed,
    cddx: Fixed,
    cddy: Fixed,
    cdddx: Fixed,
    cdddy: Fixed,
    last_x: Fixed,
    last_y: Fixed,
    snapped_x: Fixed,
    snapped_y: Fixed,
    fixed_shift: u32,
}

const EMPTY: Edge = Edge {
    next: 0, prev: 0, x: 0, dx: 0, upper_x: 0, y: 0, upper_y: 0, lower_y: 0, dy: MAX, kind: Kind::Line, count: 0, shift: 0, winding: 1,
    cx: 0, cy: 0, cdx: 0, cdy: 0, cddx: 0, cddy: 0, cdddx: 0, cdddy: 0, last_x: 0, last_y: 0, snapped_x: 0, snapped_y: 0, fixed_shift: 0,
};

/// A coordinate in 1/256 pixel. Skia cuts here, it does not round.
pub(crate) fn dot8(v: f32) -> i32 {
    (v * 256.0) as i32
}

fn curve_shift(dx: i32, dy: i32) -> u32 {
    let (dx, dy) = (dx.abs(), dy.abs());
    let dist = if dx > dy { dx + (dy >> 1) } else { dy + (dx >> 1) };
    let dist = (dist + (1 << 4)) >> 5;
    (32 - dist.leading_zeros()) >> 1
}

impl Edge {
    fn line(a: Pt, b: Pt) -> Option<Edge> {
        let (mut x0, mut y0) = (dot8(a.0) << 8, snap_y(dot8(a.1) << 8));
        let (mut x1, mut y1) = (dot8(b.0) << 8, snap_y(dot8(b.1) << 8));
        let mut e = EMPTY;
        if y0 > y1 {
            std::mem::swap(&mut x0, &mut x1);
            std::mem::swap(&mut y0, &mut y1);
            e.winding = -1;
        }
        let dy = (y1 - y0) >> 10;
        if dy == 0 {
            return None;
        }
        let dx = (x1 - x0) >> 10;
        let slope = quick_div(dx, dy);
        e.place(x0, y0, y1, slope, dx, dy, slope.abs());
        Some(e)
    }

    #[allow(clippy::too_many_arguments)]
    fn place(&mut self, x0: Fixed, y0: Fixed, y1: Fixed, slope: Fixed, dx: i32, dy: i32, look: i32) {
        self.x = x0;
        self.dx = slope;
        self.upper_x = x0;
        self.y = y0;
        self.upper_y = y0;
        self.lower_y = y1;
        self.dy = if dx == 0 || slope == 0 {
            MAX
        } else if look < 1024 {
            inverse(look)
        } else {
            quick_div(dy, dx).abs()
        };
    }

    /// The next line of a curve. False when it has no height.
    fn update_line(&mut self, mut x0: Fixed, mut y0: Fixed, mut x1: Fixed, mut y1: Fixed, slope: Fixed) -> bool {
        if y0 > y1 {
            std::mem::swap(&mut x0, &mut x1);
            std::mem::swap(&mut y0, &mut y1);
            self.winding = -self.winding;
        }
        let (dx, dy) = ((x1 - x0) >> 10, (y1 - y0) >> 10);
        if dy == 0 {
            return false;
        }
        self.place(x0, y0, y1, slope, dx, dy, (slope >> 10).abs());
        true
    }

    fn quad(p: [Pt; 3]) -> Option<Edge> {
        let (mut x0, mut y0) = (dot8(p[0].0), dot8(p[0].1));
        let (x1, y1) = (dot8(p[1].0), dot8(p[1].1));
        let (mut x2, mut y2) = (dot8(p[2].0), dot8(p[2].1));
        let mut e = Edge { kind: Kind::Quad, ..EMPTY };
        if y0 > y2 {
            std::mem::swap(&mut x0, &mut x2);
            std::mem::swap(&mut y0, &mut y2);
            e.winding = -1;
        }
        // `dot6` of a value that is 4 times as big: a quad inside a quarter of a pixel is nothing.
        if (y0 + 32) >> 6 == (y2 + 32) >> 6 {
            return None;
        }
        let shift = curve_shift((2 * x1 - x0 - x2) >> 2, (2 * y1 - y0 - y2) >> 2).clamp(1, 6);
        e.count = 1 << shift;
        e.shift = shift - 1;
        let set = |v0: i32, v1: i32, v2: i32| {
            let a = (v0 - v1 - v1 + v2) << 9;
            let b = (v1 - v0) << 10;
            ((v0 << 10) >> 2, (b + (a >> shift)) >> 2, (a >> (shift - 1)) >> 2, (v2 << 10) >> 2)
        };
        (e.cx, e.cdx, e.cddx, e.last_x) = set(x0, x1, x2);
        (e.cy, e.cdy, e.cddy, e.last_y) = set(y0, y1, y2);
        e.cy = snap_y(e.cy);
        e.last_y = snap_y(e.last_y);
        e.snapped_x = e.cx;
        e.snapped_y = e.cy;
        e.update_quad().then_some(e)
    }

    fn update_quad(&mut self) -> bool {
        let (mut ok, mut count) = (false, self.count);
        let (mut oldx, mut oldy, mut dx, mut dy) = (self.cx, self.cy, self.cdx, self.cdy);
        let shift = self.shift;
        loop {
            let (newx, newy, sx, sy, slope);
            count -= 1;
            let slope_to = |x: Fixed, y: Fixed| {
                let d = (y - self.snapped_y) >> 10;
                if d != 0 { quick_div((x - self.snapped_x) >> 10, d) } else { MAX }
            };
            if count > 0 {
                newx = oldx + (dx >> shift);
                newy = oldy + (dy >> shift);
                if (dy >> shift).abs() >= ONE * 2 && (dy.abs() as i64) << 6 > dx.abs() as i64 {
                    slope = slope_to(newx, newy);
                    sy = self.last_y.min((newy + (ONE >> 1)) & !(ONE - 1));
                    sx = newx.wrapping_sub(mul(slope, newy - sy));
                } else {
                    sy = self.last_y.min(snap_y(newy));
                    sx = newx;
                    slope = slope_to(newx, sy);
                }
                dx += self.cddx;
                dy += self.cddy;
            } else {
                newx = self.last_x;
                newy = self.last_y;
                sy = newy;
                sx = newx;
                slope = slope_to(newx, newy);
            }
            if slope < MAX {
                ok = self.update_line(self.snapped_x, self.snapped_y, sx, sy, slope);
            }
            oldx = newx;
            oldy = newy;
            // Skia keeps the old snapped point until a line has a height.
            if count <= 0 || ok {
                self.snapped_x = sx;
                self.snapped_y = sy;
                break;
            }
        }
        self.cx = oldx;
        self.cy = oldy;
        self.cdx = dx;
        self.cdy = dy;
        self.count = count;
        ok
    }

    fn cubic(p: [Pt; 4]) -> Option<Edge> {
        let mut x = p.map(|p| dot8(p.0));
        let mut y = p.map(|p| dot8(p.1));
        let mut e = Edge { kind: Kind::Cubic, ..EMPTY };
        if y[0] > y[3] {
            x.reverse();
            y.reverse();
            e.winding = -1;
        }
        if (y[0] + 32) >> 6 == (y[3] + 32) >> 6 {
            return None;
        }
        let far = |[a, b, c, d]: [i32; 4]| {
            let one = ((a * 8 - b * 15 + 6 * c + d) * 19) >> 9;
            let two = ((a + 6 * b - c * 15 + d * 8) * 19) >> 9;
            one.abs().max(two.abs())
        };
        let shift = (curve_shift(far(x), far(y)) + 1).min(6);
        let down = (shift + 6).saturating_sub(10);
        let up = if shift + 6 < 10 { 10 - shift } else { 6 };
        e.count = -(1 << shift);
        e.shift = shift;
        e.fixed_shift = down;
        let set = |[a, b, c, d]: [i32; 4]| {
            let bb = (3 * (b - a)) << up;
            let cc = (3 * (a - b - b + c)) << up;
            let dd = (d + 3 * (b - c) - a) << up;
            let third = (3 * dd as i64) >> (shift - 1);
            ((a << 10) >> 2, (bb + (cc >> shift) + (dd >> (2 * shift))) >> 2, ((2 * cc as i64 + third) as i32) >> 2, (third as i32) >> 2, (d << 10) >> 2)
        };
        (e.cx, e.cdx, e.cddx, e.cdddx, e.last_x) = set(x);
        (e.cy, e.cdy, e.cddy, e.cdddy, e.last_y) = set(y);
        e.cy = snap_y(e.cy);
        e.snapped_y = e.cy;
        e.last_y = snap_y(e.last_y);
        e.update_cubic().then_some(e)
    }

    fn update_cubic(&mut self) -> bool {
        let mut count = self.count;
        let (mut oldx, mut oldy) = (self.cx, self.cy);
        loop {
            let (newx, mut newy);
            count += 1;
            if count < 0 {
                newx = oldx + (self.cdx >> self.fixed_shift);
                self.cdx += self.cddx >> self.shift;
                self.cddx += self.cdddx;
                newy = oldy + (self.cdy >> self.fixed_shift);
                self.cdy += self.cddy >> self.shift;
                self.cddy += self.cdddy;
            } else {
                newx = self.last_x;
                newy = self.last_y;
            }
            newy = newy.max(oldy);
            let mut sy = snap_y(newy);
            if self.last_y < sy {
                sy = self.last_y;
                count = 0;
            }
            let d = (sy - self.snapped_y) >> 10;
            let slope = if d == 0 { MAX } else { div((newx - oldx) >> 10, d) };
            let ok = self.update_line(oldx, self.snapped_y, newx, sy, slope);
            oldx = newx;
            oldy = newy;
            self.snapped_y = sy;
            if count >= 0 || ok {
                self.cx = newx;
                self.cy = newy;
                self.count = count;
                return ok;
            }
        }
    }

    fn update(&mut self) -> bool {
        match self.count {
            0 => false,
            1.. => self.update_quad(),
            _ => self.update_cubic(),
        }
    }

    fn go(&mut self, y: Fixed) {
        if y == self.y.wrapping_add(ONE) {
            self.x = self.x.saturating_add(self.dx);
        } else if y != self.y {
            self.x = (self.upper_x as i64 + ((self.dx as i64 * (y - self.upper_y) as i64) >> 16)).clamp(i32::MIN as i64, MAX as i64) as i32;
        }
        self.y = y;
    }

    fn go_part(&mut self, y: Fixed, shift: u32) {
        self.y = y;
        self.x = self.x.saturating_add(self.dx >> shift);
    }

    /// Does the slope change little here? Then the walk of a convex outline skips the parts of a row.
    fn smooth(&self, next: &Edge) -> bool {
        match self.count {
            0 => next.dx.saturating_sub(self.dx).saturating_abs() <= ONE && next.lower_y.wrapping_sub(next.upper_y) >= ONE,
            1.. => {
                self.cdx.abs() >> 1 >= self.cddx.abs() && self.cdy.abs() >> 1 >= self.cddy.abs() && (self.cdy - self.cddy) >> self.shift >= ONE
            }
            _ => {
                self.cdx.abs() >> 1 >= self.cddx.abs() >> self.shift
                    && self.cdy.abs() >> 1 >= self.cddy.abs() >> self.shift
                    && (self.cdy - (self.cddy >> self.shift)) >> self.fixed_shift >= ONE
            }
        }
    }
}

/// Join a vertical line to the vertical line before it. True: `e` needs no place of its own.
fn join(list: &mut Vec<Edge>, e: &Edge, convex: bool) -> bool {
    let Some(last) = list.last_mut() else { return false };
    let near = |a: Fixed, b: Fixed| (a - b).abs() < 0x100;
    if e.dx != 0 || last.kind != Kind::Line || last.dx != 0 || e.x != last.x {
        return false;
    }
    if e.winding == last.winding {
        if e.lower_y == last.upper_y {
            last.upper_y = e.upper_y;
            last.y = last.upper_y;
            return true;
        }
        if near(e.upper_y, last.lower_y) {
            last.lower_y = e.lower_y;
            return true;
        }
        return false;
    }
    if convex {
        return false;
    }
    if near(e.upper_y, last.upper_y) {
        if near(e.lower_y, last.lower_y) {
            list.pop();
        } else if e.lower_y < last.lower_y {
            last.upper_y = e.lower_y;
            last.y = last.upper_y;
        } else {
            last.upper_y = last.lower_y;
            last.y = last.upper_y;
            last.lower_y = e.lower_y;
            last.winding = e.winding;
        }
        return true;
    }
    if near(e.lower_y, last.lower_y) {
        if e.upper_y > last.upper_y {
            last.lower_y = e.upper_y;
        } else {
            last.lower_y = last.upper_y;
            last.upper_y = e.upper_y;
            last.y = last.upper_y;
            last.winding = e.winding;
        }
        return true;
    }
    false
}

pub(crate) fn mix(a: Pt, b: Pt, t: f32) -> Pt {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// `n / d` when it is inside 0 and 1.
pub(crate) fn unit(n: f32, d: f32) -> Option<f32> {
    let (n, d) = if n < 0.0 { (-n, -d) } else { (n, d) };
    let r = n / d;
    (d != 0.0 && n != 0.0 && n < d && r > 0.0 && r < 1.0).then_some(r)
}

/// The parts of a quad that go only up or only down.
pub(crate) fn monotonic(p: [Pt; 3], mut add: impl FnMut([Pt; 3])) {
    let (a, mut b, c) = (p[0].1, p[1].1, p[2].1);
    let (ab, bc) = (a - b, if a - b < 0.0 { c - b } else { b - c });
    if ab == 0.0 || bc < 0.0 {
        if let Some(t) = unit(a - b, a - b - b + c) {
            let (l, r) = (mix(p[0], p[1], t), mix(p[1], p[2], t));
            let mid = mix(l, r, t);
            add([p[0], (l.0, mid.1), mid]);
            add([mid, (r.0, mid.1), p[2]]);
            return;
        }
        b = if (a - b).abs() < (b - c).abs() { a } else { c };
    }
    add([p[0], (p[1].0, b), p[2]]);
}

/// `n / d` in 64 bits when it is inside 0 and 1.
fn unit64(n: f64, d: f64) -> Option<f32> {
    let (n, d) = if n < 0.0 { (-n, -d) } else { (n, d) };
    let r = (n / d) as f32;
    (d != 0.0 && n != 0.0 && n < d && r > 0.0 && r < 1.0).then_some(r)
}

/// The parts of a cubic that go only up or only down.
pub(crate) fn monotonic_cubic(p: [Pt; 4], mut add: impl FnMut([Pt; 4])) {
    let [a, b, c, d] = p.map(|p| p.1);
    let (qa, qb, qc) = (d - a + 3.0 * (b - c), 2.0 * (a - b - b + c), b - a);
    let mut roots = [None, None];
    if qa == 0.0 {
        roots[0] = unit(-qc, qb);
    } else {
        let (qa, qb, qc) = (f64::from(qa), f64::from(qb), f64::from(qc));
        let dr = qb * qb - 4.0 * qa * qc;
        if dr >= 0.0 {
            let q = if qb < 0.0 { -(qb - dr.sqrt()) * 0.5 } else { -(qb + dr.sqrt()) * 0.5 };
            roots = [unit64(q, qa), unit64(qc, q)];
        }
    }
    // Both cuts are made in the whole curve (`SkChopCubicAt`).
    let cut = |t: f32| {
        let (ab, bc, cd) = (mix(p[0], p[1], t), mix(p[1], p[2], t), mix(p[2], p[3], t));
        let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
        (ab, abc, mix(abc, bcd, t), bcd, cd)
    };
    let first = |(ab, abc, mid, ..): (Pt, Pt, Pt, Pt, Pt)| [p[0], ab, (abc.0, mid.1), mid];
    let last = |(.., mid, bcd, cd): (Pt, Pt, Pt, Pt, Pt)| [mid, (bcd.0, mid.1), cd, p[3]];
    match roots {
        [Some(s), Some(t)] if s != t => {
            let (s, t) = (s.min(t), s.max(t));
            let (one, two) = (cut(s), cut(t));
            add(first(one));
            add([one.2, (mix(one.1, one.3, t).0, one.2.1), (mix(two.1, two.3, s).0, two.2.1), two.2]);
            add(last(two));
        }
        [Some(t), _] | [None, Some(t)] => {
            let at = cut(t);
            add(first(at));
            add(last(at));
        }
        _ => add(p),
    }
}

/// Is the outline one contour that turns only one way?
pub fn is_convex(segs: &[Seg]) -> bool {
    if segs.windows(2).any(|s| s[0].end() != s[1].start()) {
        return false;
    }
    let Some(first) = segs.first().map(Seg::start) else { return false };
    // An outline that changes its direction more than 3 times goes around more than once (`IsConcaveBySign`).
    let (mut at, mut signs, mut changes) = (first, (2, 2), (0, 0));
    for p in segs.iter().flat_map(|s| { let (p, n) = s.points(); p.into_iter().take(n).skip(1) }).chain([first]) {
        if p != at {
            let now = ((p.0 < at.0) as u8, (p.1 < at.1) as u8);
            changes = (changes.0 + (now.0 != signs.0) as u32, changes.1 + (now.1 != signs.1) as u32);
            signs = now;
            at = p;
        }
    }
    if changes.0 > 3 || changes.1 > 3 {
        return false;
    }
    let (mut last, mut last_vec, mut first_vec): (Pt, Option<Pt>, Pt) = (first, None, (0.0, 0.0));
    let (mut turn, mut reversals) = (0.0f32, 0);
    let mut step = |last_vec: &mut Option<Pt>, v: Pt| {
        let Some(l) = *last_vec else {
            *last_vec = Some(v);
            return true;
        };
        let cross = l.0 * v.1 - l.1 * v.0;
        if cross == 0.0 {
            if l.0 * v.0 + l.1 * v.1 < 0.0 {
                *last_vec = Some(v);
                reversals += 1;
                return reversals < 3;
            }
            return true;
        }
        if turn != 0.0 && turn != cross.signum() {
            return false;
        }
        turn = cross.signum();
        *last_vec = Some(v);
        true
    };
    for s in segs {
        let (p, n) = s.points();
        for &p in &p[1..n] {
            if p == last {
                continue;
            }
            let v = (p.0 - last.0, p.1 - last.1);
            if last_vec.is_none() {
                first_vec = v;
            }
            if !step(&mut last_vec, v) {
                return false;
            }
            last = p;
        }
    }
    if last != first && !step(&mut last_vec, (first.0 - last.0, first.1 - last.1)) {
        return false;
    }
    step(&mut last_vec, first_vec)
}

/// The box of an outline that is one upright rectangle: x0, y0, x1, y1.
pub fn as_rect(segs: &[Seg]) -> Option<[f32; 4]> {
    let mut p: [Pt; 4] = [(0.0, 0.0); 4];
    let mut n = 0;
    for s in segs {
        let Seg::Line(a, b) = *s else { return None };
        if a == b {
            continue;
        }
        if n == 4 || (a.0 != b.0 && a.1 != b.1) {
            return None;
        }
        p[n] = a;
        n += 1;
    }
    if n != 4 || (p[0].0 == p[1].0) == (p[1].0 == p[2].0) || segs.last()?.end() != p[0] {
        return None;
    }
    let (a, b) = (p[0], p[2]);
    Some([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)])
}

/// The mask that is filled. Skia fills a small one (32 pixels wide or less) by adding to it. A bigger one gets full rows
/// at once, and the parts of a row through a buffer, which makes a coverage near 0 or 255 exactly that.
struct Out<'a> {
    mask: &'a mut [u8],
    w: i32,
    small: bool,
    row: Vec<u8>,
    row_y: i32,
    /// The pixels that do not go into `mask`. `None`: all do.
    again: Option<&'a mut Vec<Dot>>,
}

fn part(alpha: u8, of: u8) -> u8 {
    ((alpha as u32 * of as u32) >> 8) as u8
}
fn part_fixed(alpha: u8, height: Fixed) -> u8 {
    ((alpha as i32 * height + (ONE >> 1)) >> 16) as u8
}
fn near_ends(a: u8) -> u8 {
    if a > 247 { 255 } else if a < 8 { 0 } else { a }
}

/// The coverage of a layer `a` over the coverage `under`.
pub fn layered(under: u8, a: u8) -> u8 {
    a + (((255 - a as u32) * under as u32 + 128) * 257 >> 16) as u8
}

impl Out<'_> {
    fn flush(&mut self) {
        if self.row_y < 0 {
            return;
        }
        let y = self.row_y;
        self.row_y = -1;
        for x in 0..self.w {
            let a = near_ends(std::mem::take(&mut self.row[x as usize]));
            self.over(x, y, a);
        }
    }

    /// Draw on what is there.
    fn over(&mut self, x: i32, y: i32, a: u8) {
        if a != 0 && (0..self.w).contains(&x) {
            let at = (y * self.w + x) as usize;
            if let Some(p) = self.mask.get_mut(at) {
                if let (Some(again), true) = (&mut self.again, *p != 0) {
                    return again.push(Dot { at, cov: a, pair: false });
                }
                *p = layered(*p, a);
            }
        }
    }

    fn add(&mut self, x: i32, y: i32, a: u8) {
        if !self.small && y != self.row_y {
            self.flush();
            self.row_y = y;
        }
        if (0..self.w).contains(&x) {
            let p = if self.small { self.mask.get_mut((y * self.w + x) as usize) } else { self.row.get_mut(x as usize) };
            if let Some(p) = p {
                *p = p.saturating_add(a);
            }
        }
    }

    /// A pixel of a whole row that no other shape touches.
    fn set(&mut self, x: i32, y: i32, a: u8) {
        if !self.small {
            self.over(x, y, a);
        } else if (0..self.w).contains(&x) {
            if let Some(p) = self.mask.get_mut((y * self.w + x) as usize) {
                *p = a;
            }
        }
    }

    /// `alpha` for a pixel, as a part of `full`. `shared`: another shape can touch this pixel.
    fn single(&mut self, x: i32, y: i32, alpha: u8, full: u8, shared: bool) {
        if full == 255 && !shared { self.set(x, y, alpha) } else { self.add(x, y, part(alpha, full)) }
    }

    fn put(&mut self, x: i32, y: i32, alpha: u8, full: u8, shared: bool) {
        if full == 255 && !shared && !self.small { self.over(x, y, alpha) } else { self.add(x, y, alpha) }
    }

    /// An edge that crosses two pixels of the row.
    fn pair(&mut self, x: i32, y: i32, alphas: [u8; 2], full: u8, shared: bool) {
        for (x, alpha) in (x..).zip(alphas) {
            match &mut self.again {
                Some(again) if full == 255 && !shared && !self.small => {
                    if alpha != 0 && (0..self.w).contains(&x) {
                        again.push(Dot { at: (y * self.w + x) as usize, cov: alpha, pair: true });
                    }
                }
                _ => self.put(x, y, alpha, full, shared),
            }
        }
    }
}

fn trapezoid(a: Fixed, b: Fixed) -> u8 {
    (((a + b) / 2) >> 8).min(255) as u8
}
fn triangle(a: Fixed, b: Fixed) -> u8 {
    ((a >> 11).wrapping_mul(a >> 11).wrapping_mul(b >> 11) >> 8) as u8
}
fn low(x: Fixed) -> u8 {
    (x >> 8) as u8
}

/// Take away what is right of the line from (l, top) to (r, bottom).
fn cut_above(alphas: &mut [u8], l: Fixed, r: Fixed, dy: Fixed, full: u8) {
    let n = ceil_int(r) as usize;
    let mut cut = |i: usize, d: u8| if let Some(a) = alphas.get_mut(i) { *a = a.saturating_sub(d) };
    if n == 1 {
        cut(0, part(((((n as i32) << 17) - l - r) >> 9) as u8, full));
    } else if n > 1 {
        let first = ONE - l;
        let last = r - (((n - 1) as i32) << 16);
        let height = mul(first, dy);
        cut(0, (mul(first, height) >> 9) as u8);
        let mut a = height.saturating_add(dy >> 1);
        for i in 1..n - 1 {
            cut(i, low(a));
            a = a.saturating_add(dy);
        }
        cut(n - 1, full.wrapping_sub(triangle(last, dy)));
    }
}

/// Take away what is left of the line from (l, top) to (r, bottom).
fn cut_below(alphas: &mut [u8], l: Fixed, r: Fixed, dy: Fixed, full: u8) {
    let n = ceil_int(r) as usize;
    let mut cut = |i: usize, d: u8| if let Some(a) = alphas.get_mut(i) { *a = a.saturating_sub(d) };
    if n == 1 {
        cut(0, part(trapezoid(l, r), full));
    } else if n > 1 {
        let first = ONE - l;
        let last = r - (((n - 1) as i32) << 16);
        let height = mul(last, dy);
        cut(n - 1, (mul(last, height) >> 9) as u8);
        let mut a = height.saturating_add(dy >> 1);
        for i in (1..n - 1).rev() {
            cut(i, low(a));
            a = a.saturating_add(dy);
        }
        cut(0, full.wrapping_sub(triangle(first, dy)));
    }
}

/// The left and the right side of a part of a row: x at its top and its bottom, and `Edge::dy`.
#[derive(Clone, Copy)]
struct Side(Fixed, Fixed, Fixed);

fn slow_row(o: &mut Out, alphas: &mut Vec<u8>, y: i32, l: Side, r: Side, full: u8, shared: bool) {
    let (Side(ul, ll, ldy), Side(ur, lr, rdy)) = (l, r);
    let left = ul >> 16;
    let len = ceil_int(lr) - left;
    if len <= 0 {
        return;
    }
    if len == 1 {
        return o.single(left, y, trapezoid(ur - ul, lr - ll), full, shared);
    }
    alphas.clear();
    alphas.resize(len as usize, full);
    let (from, to) = (ul >> 16, ceil_int(ll));
    if from + 2 == to {
        let first = (from << 16) + ONE - ul;
        let second = ll - ul - first;
        alphas[0] = alphas[0].saturating_sub(full.wrapping_sub(triangle(first, ldy)));
        alphas[1] = alphas[1].saturating_sub(triangle(second, ldy));
    } else if from < to {
        cut_below(&mut alphas[(from - left) as usize..], ul - (from << 16), ll - (from << 16), ldy, full);
    }
    let (from, to) = (ur >> 16, ceil_int(lr));
    if from + 2 == to {
        let first = (from << 16) + ONE - ur;
        let second = lr - ur - first;
        let n = len as usize;
        alphas[n - 2] = alphas[n - 2].saturating_sub(triangle(first, rdy));
        alphas[n - 1] = alphas[n - 1].saturating_sub(full.wrapping_sub(triangle(second, rdy)));
    } else if from < to {
        cut_above(&mut alphas[(from - left) as usize..], ur - (from << 16), lr - (from << 16), rdy, full);
    }
    for (i, &a) in alphas.iter().enumerate() {
        o.put(left + i as i32, y, a, full, shared);
    }
}

/// Fill between two edges in one row, or in a part of it (`full` is how much of the row).
fn fill_row(o: &mut Out, alphas: &mut Vec<u8>, y: i32, l: Side, r: Side, full: u8, shared: bool) {
    let (Side(mut ul, mut ll, ldy), Side(mut ur, mut lr, rdy)) = (l, r);
    if ul > ur {
        return;
    }
    if ll > lr {
        // The edges cross.
        ll = (ul.min(ll).max(ur.min(lr)) + ul.max(ll).min(ur.max(lr))) / 2;
        lr = ll;
    }
    if ul == ur && ll == lr {
        return;
    }
    if ul > ll {
        std::mem::swap(&mut ul, &mut ll);
    }
    if ur > lr {
        std::mem::swap(&mut ur, &mut lr);
    }
    let (from, to) = (ceil(ll), floor(ur));
    if from > to {
        return slow_row(o, alphas, y, Side(ul, ll, ldy), Side(ur, lr, rdy), full, shared);
    }
    if ul < from {
        match ceil_int(from - ul) {
            1 => o.single(ul >> 16, y, trapezoid(from - ul, from - ll), full, shared),
            2 => {
                let first = from - ONE - ul;
                let second = ll - ul - first;
                o.pair(ul >> 16, y, [triangle(first, ldy), full.wrapping_sub(triangle(second, ldy))], full, shared);
            }
            _ => slow_row(o, alphas, y, Side(ul, ll, ldy), Side(from, from, MAX), full, shared),
        }
    }
    for x in from >> 16..to >> 16 {
        o.put(x, y, full, full, shared);
    }
    if lr > to {
        match ceil_int(lr - to) {
            1 => o.single(to >> 16, y, trapezoid(ur - to, lr - to), full, shared),
            2 => {
                let first = to + ONE - ur;
                let second = lr - ur - first;
                o.pair(to >> 16, y, [full.wrapping_sub(triangle(first, rdy)), triangle(second, rdy)], full, shared);
            }
            _ => slow_row(o, alphas, y, Side(to, to, MAX), Side(ur, lr, rdy), full, shared),
        }
    }
}

/// The edges, as a list that is sorted by x where the walk is. 0 is the head and the last one is the tail.
struct Walk {
    e: Vec<Edge>,
    /// `Whole::gap`, in pixels.
    gap: (Fixed, i64),
}

impl Walk {
    fn remove(&mut self, i: usize) {
        let (p, n) = (self.e[i].prev, self.e[i].next);
        self.e[p].next = n;
        self.e[n].prev = p;
    }
    fn insert(&mut self, i: usize, after: usize) {
        let n = self.e[after].next;
        self.e[i].prev = after;
        self.e[i].next = n;
        self.e[n].prev = i;
        self.e[after].next = i;
    }
    /// The first edge from `i` to the left that is not right of `x`.
    fn back(&self, mut i: usize, x: Fixed) -> usize {
        while i != 0 && self.e[i].x > x {
            i = self.e[i].prev;
        }
        i
    }
    fn sort_back(&mut self, i: usize) {
        let at = self.back(self.e[i].prev, self.e[i].x);
        if self.e[at].next != i {
            self.remove(i);
            self.insert(i, at);
        }
    }
    /// Will the edge cross the one on its left in the next row?
    fn crosses(&self, i: usize) -> bool {
        let (p, e) = (&self.e[self.e[i].prev], &self.e[i]);
        let (a, b) = (i64::from(p.x.wrapping_add(p.dx)), i64::from(e.x.wrapping_add(e.dx)));
        e.prev != 0 && a > b && (a > b + self.gap.1 || p.x > self.gap.0 || e.x < self.gap.0)
    }
    fn insert_new(&mut self, mut i: usize, y: Fixed, next: &mut Fixed) {
        let soon = |v: Fixed, next: &mut Fixed| if v > y && v < *next { *next = v };
        let quarter = y + (ONE >> 2);
        if self.e[i].upper_y > y {
            return soon(self.e[i].upper_y, next);
        }
        let prev = self.e[i].prev;
        if self.e[prev].x <= self.e[i].x {
            while self.e[i].upper_y <= y {
                if self.crosses(i) {
                    *next = quarter;
                }
                soon(self.e[i].lower_y, next);
                i = self.e[i].next;
            }
            return soon(self.e[i].upper_y, next);
        }
        let mut start = self.back(prev, self.e[i].x);
        loop {
            let after = self.e[i].next;
            loop {
                let n = self.e[start].next;
                if n == i {
                    break;
                }
                if self.e[n].x >= self.e[i].x {
                    self.remove(i);
                    self.insert(i, start);
                    break;
                }
                start = n;
            }
            if self.crosses(i) || (self.e[i].next != self.e.len() - 1 && self.crosses(self.e[i].next)) {
                *next = quarter;
            }
            soon(self.e[i].lower_y, next);
            start = i;
            i = after;
            if self.e[i].upper_y > y {
                break;
            }
        }
        soon(self.e[i].upper_y, next);
    }
}

fn walk(w: &mut Walk, o: &mut Out, stop: i32, (lo, right): (Fixed, Fixed), skip_crossings: bool, evenodd: bool, soft: bool) {
    let tail = w.e.len() - 1;
    let mut alphas = Vec::new();
    (w.e[0].x, w.e[0].upper_x, w.e[tail].x, w.e[tail].upper_x) = (lo, lo, right, right);
    let first = w.e[0].next;
    let mut y = w.e[first].upper_y.max(0);
    let mut soon = MAX;
    let see = |v: Fixed, y: Fixed, soon: &mut Fixed| if v > y && v < *soon { *soon = v };
    let mut i = first;
    while w.e[i].upper_y <= y {
        w.e[i].go(y);
        see(w.e[i].lower_y, y, &mut soon);
        i = w.e[i].next;
    }
    see(w.e[i].upper_y, y, &mut soon);
    loop {
        let (mut wind, mut inside) = (0, false);
        let mut prev_x = lo;
        let mut next_y = soon.min(ceil(y + 1));
        soon = MAX;
        let mut shift = 0;
        if (next_y - y) & (ONE >> 2) != 0 {
            shift = 2;
            next_y = y + (ONE >> 2);
        } else if (next_y - y) & (ONE >> 1) != 0 {
            shift = 1;
        }
        let full = part_fixed(255, next_y - y);
        let (mut left_e, mut left, mut left_dy, mut prev_right) = (0, lo, 0, lo >> 16);
        let mut i = w.e[0].next;
        while w.e[i].upper_y <= y {
            wind += w.e[i].winding;
            let was = inside;
            inside = if evenodd { wind & 1 != 0 } else { wind != 0 };
            if was && !inside {
                let r = w.e[i].x.min(right);
                w.e[i].go_part(next_y, shift);
                let e = w.e[i];
                let left_x = w.e[left_e].x;
                let mut shared = soft;
                if full == 255 && !soft {
                    let n = &w.e[e.next];
                    shared = prev_right > left >> 16 || prev_right > left_x >> 16
                        || (n.upper_y < next_y && e.x as i64 + ONE as i64 >= n.x as i64 - n.dx.abs() as i64);
                }
                fill_row(o, &mut alphas, y >> 16, Side(left, left_x.max(lo), left_dy), Side(r, e.x.min(right), e.dy), full, shared);
                prev_right = ceil_int(r.max(e.x));
            } else {
                if inside && !was {
                    left = w.e[i].x.max(lo);
                    left_dy = w.e[i].dy;
                    left_e = i;
                }
                w.e[i].go_part(next_y, shift);
            }
            let next = w.e[i].next;
            let e = &mut w.e[i];
            while e.lower_y <= next_y && e.count != 0 {
                // The next line of the curve starts where this one is.
                if e.count > 0 {
                    e.snapped_x = e.x;
                } else {
                    e.cx = e.x;
                }
                e.snapped_y = e.y;
                if !e.update() {
                    break;
                }
            }
            if e.lower_y <= next_y {
                w.remove(i);
            } else {
                see(e.lower_y, next_y, &mut soon);
                let x = e.x;
                if x < prev_x { w.sort_back(i) } else { prev_x = x }
                if !skip_crossings && w.crosses(i) {
                    soon = next_y + (ONE >> 2);
                }
            }
            i = next;
        }
        if inside {
            let e = &w.e[left_e];
            let shared = soft || full == 255 && e.upper_y < next_y && w.e[e.prev].x as i64 + ONE as i64 >= e.x as i64 - e.dx.abs() as i64;
            fill_row(o, &mut alphas, y >> 16, Side(left, e.x.max(lo), left_dy), Side(right, right, 0), full, shared);
        }
        y = next_y;
        if y >= stop << 16 {
            return;
        }
        w.insert_new(i, y, &mut soon);
    }
}

fn walk_convex(w: &mut Walk, o: &mut Out, stop: i32, (lo, right): (Fixed, Fixed)) {
    let mut alphas = Vec::new();
    let mut l = w.e[0].next;
    let mut r = w.e[l].next;
    let mut cur = w.e[r].next;
    let mut y = w.e[l].upper_y.max(w.e[r].upper_y);
    loop {
        while w.e[l].lower_y <= y || w.e[r].lower_y <= y {
            for side in [&mut l, &mut r] {
                while w.e[*side].lower_y <= y {
                    if !w.e[*side].update() {
                        if w.e[cur].upper_y >> 16 >= stop {
                            return;
                        }
                        *side = cur;
                        cur = w.e[cur].next;
                    }
                }
            }
            y = y.max(w.e[l].upper_y).max(w.e[r].upper_y);
        }
        if y >> 16 >= stop {
            return;
        }
        w.e[l].go(y);
        w.e[r].go(y);
        if (w.e[l].x, w.e[l].dx) > (w.e[r].x, w.e[r].dx) {
            std::mem::swap(&mut l, &mut r);
        }
        let (le, re) = (w.e[l], w.e[r]);
        let mut bottom = le.lower_y.min(re.lower_y);
        let next = &w.e[cur];
        let smooth = if next.upper_y >= stop << 16 {
            false
        } else if le.lower_y + ONE < re.lower_y {
            le.smooth(next)
        } else if le.lower_y > re.lower_y + ONE {
            re.smooth(next)
        } else {
            let other = &w.e[next.next];
            let (a, b) = if other.upper_x < next.upper_x { (other, next) } else { (next, other) };
            other.upper_y < stop << 16 && le.smooth(a) && re.smooth(b)
        };
        if smooth {
            bottom = ceil(bottom);
        }
        bottom = bottom.min(stop << 16);
        let (mut left, mut rite) = (le.x.clamp(lo, right), re.x.clamp(lo, right));
        if le.dx == 0 && re.dx == 0 {
            upright(o, left, rite, y, bottom);
        } else {
            const HALF: Fixed = ONE >> 5;
            let snap = |x: Fixed| x & !((ONE >> 4) - 1);
            left += HALF;
            rite += HALF;
            while y < bottom {
                let next_y = ceil(y + 1).min(bottom);
                let dy = next_y - y;
                let (dl, dr) = if dy == ONE { (le.dx, re.dx) } else { (mul(le.dx, dy), mul(re.dx, dy)) };
                let next_l = left.saturating_add(dl).clamp(lo + HALF, right + HALF);
                let next_r = rite.saturating_add(dr).clamp(lo + HALF, right + HALF);
                let full = part_fixed(255, dy);
                fill_row(o, &mut alphas, y >> 16, Side(snap(left), snap(next_l), le.dy), Side(snap(rite), snap(next_r), re.dy), full, false);
                (left, rite, y) = (next_l, next_r, next_y);
            }
            left -= HALF;
            rite -= HALF;
        }
        y = bottom;
        for (i, x) in [(l, left), (r, rite)] {
            w.e[i].x = x;
            w.e[i].y = y;
        }
    }
}

/// Fill the box between two upright edges.
fn upright(o: &mut Out, left: Fixed, rite: Fixed, y: Fixed, bottom: Fixed) {
    let (l, r) = (ceil_int(left), rite >> 16);
    let (part_l, part_r) = ((l << 16) - left, rite - (r << 16));
    let (top, bot) = (ceil_int(y), bottom >> 16);
    let (mut part_t, mut part_b) = ((top << 16) - y, bottom - (bot << 16));
    if top > bot {
        part_t -= ONE - part_b;
        part_b = 0;
    }
    let a = |f: Fixed| part_fixed(255, f);
    if r >= l {
        let ends = |o: &mut Out, y: i32, h: Fixed| {
            if part_l > 0 {
                o.add(l - 1, y, a(mul(h, part_l)));
            }
            for x in l..r {
                o.add(x, y, a(h));
            }
            if part_r > 0 {
                o.add(r, y, a(mul(h, part_r)));
            }
        };
        if part_t > 0 {
            ends(o, top - 1, part_t);
        }
        for y in top..bot {
            if a(part_l) > 0 {
                o.set(l - 1, y, a(part_l));
            }
            for x in l..r {
                o.set(x, y, 255);
            }
            if a(part_r) > 0 {
                o.set(r, y, a(part_r));
            }
        }
        if part_b > 0 {
            ends(o, bot, part_b);
        }
    } else if rite > left {
        let width = rite - left;
        if part_t > 0 {
            o.add(l - 1, top - 1, a(mul(part_t, width)));
        }
        for y in top..bot {
            if a(width) > 0 {
                o.set(l - 1, y, a(width));
            }
        }
        if part_b > 0 {
            o.add(l - 1, bot, a(mul(part_b, width)));
        }
    }
}

/// The smallest box of whole pixels around all points: x0, y0, x1, y1.
pub fn bounds(segs: impl IntoIterator<Item = Seg>) -> Option<[f32; 4]> {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for s in segs {
        let (p, n) = s.points();
        for &(x, y) in &p[..n] {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    let b = [b[0].floor(), b[1].floor(), b[2].ceil(), b[3].ceil()];
    (b[0] < b[2] && b[1] < b[3]).then_some(b)
}

/// Fill `segs` into `mask` (`w` by `h` bytes, all 0). Every point is inside the mask. The mask is the clip.
pub fn fill(segs: &[Seg], mask: &mut [u8], w: usize, h: usize) {
    fill_as(segs, mask, w, h, Whole { h, small: is_small(w, h), convex: is_convex(segs), evenodd: false, points: 0, ends: (true, true), soft: false, at: (0.0, 0.0), gap: (0, 0) });
}

/// Does Skia fill a mask of this size at once? A bigger one it fills row by row, with a little other rounding.
pub fn is_small(w: usize, h: usize) -> bool {
    w <= 32 && w.next_multiple_of(4) * h <= 1024
}

/// The points of an outline as Skia counts them: with the start of each contour, and without the line that closes it.
pub fn points(segs: &[Seg]) -> usize {
    let (mut n, mut start, mut at) = (0, (f32::NAN, f32::NAN), (f32::NAN, f32::NAN));
    for s in segs {
        if s.start() != at {
            start = s.start();
        }
        at = s.end();
        n += s.points().1 - 1 + (at == start && !matches!(s, Seg::Line(..))) as usize;
    }
    n
}

/// What is known about a shape when its mask leaves out equal rows and columns.
pub struct Whole {
    /// The rows of the shape.
    pub h: usize,
    /// `is_small` of the shape.
    pub small: bool,
    /// The outline turns only one way.
    pub convex: bool,
    /// The even-odd rule, and not the non-zero one.
    pub evenodd: bool,
    /// `points` of the outline when `segs` is not all of it or its conics are quads by now, else 0.
    pub points: usize,
    /// The clip, which is a raster tile most times, starts where the mask starts, and ends where the mask ends. The curves are not exact, and Skia
    /// stops them there and not at the box of the shape.
    pub ends: (bool, bool),
    /// The clip has soft edges (`Canvas::soft`). Skia then fills a shape that is not convex only through the buffer of a row (`forceRLE`).
    pub soft: bool,
    /// Where the mask starts in the numbers of `segs`. The curves are cut before they move there: the cut rounds in these numbers.
    pub at: Pt,
    /// A column of the mask, and how many columns of the shape are left out after it.
    pub gap: (i32, i32),
}

/// `fill`, with the numbers of the whole shape.
pub fn fill_as(segs: &[Seg], mask: &mut [u8], w: usize, h: usize, whole: Whole) {
    fill_layers(segs, mask, w, h, whole, None);
}

/// A pixel that is drawn after the mask.
#[derive(Clone, Copy)]
pub struct Dot {
    /// Its place in the mask.
    pub at: usize,
    pub cov: u8,
    /// Skia has one more formula for the color of the pixels of an edge that crosses two of them in a row (`canvas::between`).
    pub pair: bool,
}

/// `fill_as` for a mask that is drawn once, in one color. Skia draws the edges of a big shape pixel by pixel on the page, and it can come back
/// to a pixel in the same row. Each layer rounds the color, so `again` gets the later layers and the pairs, in order.
pub fn fill_layers(segs: &[Seg], mask: &mut [u8], w: usize, h: usize, whole: Whole, again: Option<&mut Vec<Dot>>) {
    let Whole { h: rows, small, convex, evenodd, points: known, ends, soft, at, gap } = whole;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return;
    }
    if small && w >= 3 {
        if let Some([x0, y0, x1, y1]) = as_rect(segs) {
            return fill_rect([x0 - at.0, y0 - at.1, x1 - at.0, y1 - at.1], mask, w, h);
        }
    }
    let mut list: Vec<Edge> = Vec::with_capacity(segs.len() * 2 + 2);
    let to = |p: Pt| (p.0 - at.0, p.1 - at.1);
    for s in segs {
        match *s {
            Seg::Line(a, b) => {
                if let Some(e) = Edge::line(to(a), to(b)) {
                    if !join(&mut list, &e, convex) {
                        list.push(e);
                    }
                }
            }
            Seg::Quad(a, b, c) => monotonic([a, b, c], |p| list.extend(Edge::quad(p.map(to)))),
            Seg::Cubic(a, b, c, d) => monotonic_cubic([a, b, c, d], |p| list.extend(Edge::cubic(p.map(to)))),
            Seg::Conic(..) => debug_assert!(false, "Seg::quads was not called"),
        }
    }
    if list.is_empty() {
        return;
    }
    list.sort_by_key(|e| (e.upper_y, e.x, e.dx));
    let end = Edge { x: MAX, upper_x: MAX, y: MAX, upper_y: MAX, lower_y: MAX, ..EMPTY };
    list.insert(0, Edge { x: i32::MIN, upper_x: i32::MIN, upper_y: i32::MIN, lower_y: i32::MIN, ..EMPTY });
    list.push(end);
    let n = list.len();
    for (i, e) in list.iter_mut().enumerate() {
        e.prev = i.saturating_sub(1);
        e.next = (i + 1).min(n - 1);
    }
    let mut walker = Walk { e: list, gap: (gap.0 << 16, i64::from(gap.1) << 16) };
    let mut o = Out { mask, w: w as i32, small, row: vec![0; if small { 0 } else { w }], row_y: -1, again };
    let far = |stop: bool| if small || stop { 0 } else { 256 << 16 };
    let sides = (-far(ends.0), ((w as i32) << 16) + far(ends.1));
    if convex && n >= 4 {
        walk_convex(&mut walker, &mut o, h as i32, sides);
    } else {
        let points = if known > 0 { known } else { points(segs) };
        walk(&mut walker, &mut o, h as i32, sides, points > rows * 2, evenodd, soft);
    }
    if !small {
        o.flush();
    }
}

fn fill_rect([x0, y0, x1, y1]: [f32; 4], mask: &mut [u8], w: usize, h: usize) {
    let a = |v: f32| near_ends((v * 255.0) as u8);
    let (l, r) = (1.0 - x0, x1 - (w - 1) as f32);
    for (y, row) in mask.chunks_exact_mut(w).enumerate() {
        let v = if h == 1 {
            y1 - y0
        } else if y == 0 {
            1.0 - y0
        } else if y == h - 1 {
            y1 - (h - 1) as f32
        } else {
            1.0
        };
        row.fill(a(v));
        row[0] = a(l * v);
        row[w - 1] = a(r * v);
    }
}
