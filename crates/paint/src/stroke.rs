//! The outline of a line along curves, with the points that Chrome gets.
//!
//! This is a port of `SkStroke.cpp`, `SkStrokerPriv.cpp` and the parts of `SkGeometry.cpp` that they need. Each edge of the line is a list of
//! parabolas that stay close to the true edge. Where they are cut is a part of the picture, so the order of the numbers is the same too.
//!
//! The cost is O(steps * parabolas for each), and the depth of the cuts has a limit.
//!
//! Skia: Copyright 2008 The Android Open Source Project and Google Inc. Its BSD 3-clause license is `data/licenses/skia.txt`.

use crate::analytic::Seg;
use crate::svg::How;
use bare_css::path::{Pt, Verb, arc_conics};

const NEAR: f32 = 1.0 / 4096.0;
const QUARTER: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// How a line looks: half of its width, its caps (0 butt, 1 round, 2 square), its joins (0 miter, 1 round, 2 bevel) and the limit of a miter.
#[derive(Clone, Copy, Debug)]
pub struct Pen {
    pub half: f32,
    pub cap: u8,
    pub join: u8,
    pub miter: f32,
}

fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}
fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}
fn times(a: Pt, k: f32) -> Pt {
    (a.0 * k, a.1 * k)
}
fn neg(a: Pt) -> Pt {
    (-a.0, -a.1)
}
fn dot(a: Pt, b: Pt) -> f32 {
    a.0 * b.0 + a.1 * b.1
}
fn cross(a: Pt, b: Pt) -> f32 {
    a.0 * b.1 - a.1 * b.0
}
fn square(a: Pt) -> f32 {
    dot(a, a)
}
fn is_near(a: Pt, b: Pt, by: f32) -> bool {
    (a.0 - b.0).abs() <= by && (a.1 - b.1).abs() <= by
}

/// `v` made `len` long. `None`: it has no direction.
fn long(v: Pt, len: f32) -> Option<Pt> {
    let (x, y) = (v.0 as f64, v.1 as f64);
    let k = len as f64 / (x * x + y * y).sqrt();
    let to = ((x * k) as f32, (y * k) as f32);
    (to.0.is_finite() && to.1.is_finite() && to != (0.0, 0.0)).then_some(to)
}

/// The normal of the direction `v`, 1 long.
fn normal(v: Pt) -> Option<Pt> {
    long(v, 1.0).map(|(x, y)| (y, -x))
}

/// The roots of `a t^2 + b t + c` between 0 and 1, and how many.
fn roots(a: f32, b: f32, c: f32) -> ([f32; 2], usize) {
    let mut out = ([0.0; 2], 0);
    let mut put = |n: f64, d: f64| {
        let (n, d) = if n < 0.0 { (-n, -d) } else { (n, d) };
        if d == 0.0 || n == 0.0 || n >= d {
            return;
        }
        let r = (n / d) as f32;
        if r > 0.0 && r < 1.0 {
            out.0[out.1] = r;
            out.1 += 1;
        }
    };
    if !(a.is_finite() && b.is_finite() && c.is_finite()) {
        return out;
    }
    if a == 0.0 {
        put(-c as f64, b as f64);
        return out;
    }
    let (a, b, c) = (a as f64, b as f64, c as f64);
    let d = b * b - 4.0 * a * c;
    if d < 0.0 {
        return out;
    }
    let d = d.sqrt();
    let q = if b < 0.0 { -(b - d) * 0.5 } else { -(b + d) * 0.5 };
    put(q, a);
    put(c, q);
    if out.1 == 2 {
        if out.0[0] > out.0[1] {
            out.0.swap(0, 1);
        } else if out.0[0] == out.0[1] {
            out.1 = 1;
        }
    }
    out
}

/// A curve that the pen goes along.
#[derive(Clone, Copy)]
enum Curve {
    Quad([Pt; 3]),
    Conic([Pt; 3], f32),
    Cubic([Pt; 4]),
}

fn quad_at([a, b, c]: [Pt; 3], t: f32) -> Pt {
    let one = |a: f32, b: f32, c: f32| {
        let k = b - a;
        ((c - (b + b) + a) * t + (k + k)) * t + a
    };
    (one(a.0, b.0, c.0), one(a.1, b.1, c.1))
}

fn cubic_at([a, b, c, d]: [Pt; 4], t: f32) -> Pt {
    let one = |a: f32, b: f32, c: f32, d: f32| {
        let k = c - (b + b) + a;
        (((d + 3.0 * (b - c) - a) * t + 3.0 * k) * t + 3.0 * (b - a)) * t + a
    };
    (one(a.0, b.0, c.0, d.0), one(a.1, b.1, c.1, d.1))
}

fn cubic_speed([a, b, c, d]: [Pt; 4], t: f32) -> Pt {
    let one = |a: f32, b: f32, c: f32, d: f32| {
        let k = c - (b + b) + a;
        ((d + 3.0 * (b - c) - a) * t + (k + k)) * t + (b - a)
    };
    (one(a.0, b.0, c.0, d.0), one(a.1, b.1, c.1, d.1))
}

impl Curve {
    /// The point at `t`, and the direction there.
    fn at(&self, t: f32) -> (Pt, Pt) {
        match *self {
            Curve::Quad(p) => {
                let [a, b, c] = p;
                let v = if (t == 0.0 && a == b) || (t == 1.0 && b == c) {
                    sub(c, a)
                } else {
                    let k = sub(b, a);
                    let v = add(times(sub(sub(c, b), k), t), k);
                    add(v, v)
                };
                (quad_at(p, t), if v == (0.0, 0.0) { sub(c, a) } else { v })
            }
            Curve::Conic([a, b, c], w) => {
                let one = |a: f32, b: f32, c: f32| {
                    let bw = b * w;
                    let (n2, n1) = (c - (bw + bw) + a, 2.0 * (bw - a));
                    let d1 = 2.0 * (w - 1.0);
                    let at = ((n2 * t + n1) * t + a) / ((-d1 * t + d1) * t + 1.0);
                    let (ca, k) = (c - a, w * (b - a));
                    let (a2, a1) = (w * ca - ca, ca - k - k);
                    (at, (a2 * t + a1) * t + k)
                };
                let ((x, dx), (y, dy)) = (one(a.0, b.0, c.0), one(a.1, b.1, c.1));
                let v = if (t == 0.0 && a == b) || (t == 1.0 && b == c) { sub(c, a) } else { (dx, dy) };
                ((x, y), if v == (0.0, 0.0) { sub(c, a) } else { v })
            }
            Curve::Cubic(p) => {
                let [a, b, c, d] = p;
                let mut v = match () {
                    _ if t == 0.0 && a == b => sub(c, a),
                    _ if t == 1.0 && c == d => sub(d, b),
                    _ => cubic_speed(p, t),
                };
                if v == (0.0, 0.0) {
                    v = if t.abs() <= NEAR {
                        sub(c, a)
                    } else if (1.0 - t).abs() <= NEAR {
                        sub(d, b)
                    } else {
                        // The last side of the first part, when the curve is cut at `t`.
                        let mix = |a: Pt, b: Pt| add(times(sub(b, a), t), a);
                        let (ab, bc, cd) = (mix(a, b), mix(b, c), mix(c, d));
                        let (abc, bcd) = (mix(ab, bc), mix(bc, cd));
                        let mid = mix(abc, bcd);
                        let v = sub(mid, abc);
                        if v == (0.0, 0.0) { sub(mid, ab) } else { v }
                    };
                    if v == (0.0, 0.0) {
                        v = sub(d, a);
                    }
                }
                (cubic_at(p, t), v)
            }
        }
    }

    /// How many cuts are allowed.
    fn limit(&self, tangents: bool) -> u32 {
        match self {
            Curve::Cubic(_) if tangents => 24,
            Curve::Cubic(_) => 15,
            _ => 16,
        }
    }
}

/// A point of an edge, with the direction there, as long as half the width.
#[derive(Clone, Copy)]
struct End {
    t: f32,
    at: Pt,
    dir: Pt,
}

enum Fit {
    Split,
    /// A line is good enough. `true`: the ends go in opposite directions.
    Line(bool),
    /// The middle point of the parabola.
    Quad(Pt),
}

/// The square of the distance from `p` to the line from `a` along `v`.
fn off(p: Pt, a: Pt, v: Pt) -> f32 {
    let t = dot(v, sub(p, a)) / square(v);
    let to = if (0.0..=1.0).contains(&t) { add(a, times(v, t)) } else { a };
    square(sub(to, p))
}

/// The same, to the line from `a` to `b`.
fn off_line(p: Pt, a: Pt, b: Pt) -> f32 {
    let v = sub(b, a);
    let t = dot(v, sub(p, a)) / square(v);
    let to = if (0.0..=1.0).contains(&t) { add(times(a, 1.0 - t), times(b, t)) } else { a };
    square(sub(to, p))
}

/// Are all points on one line? The two that are the farthest apart make the line.
fn straight(p: &[Pt], slop: f32) -> bool {
    let (mut most, mut ends) = (-1.0, (0, 0));
    for i in 0..p.len() - 1 {
        for k in i + 1..p.len() {
            let v = sub(p[k], p[i]);
            let d = v.0.abs().max(v.1.abs());
            if most < d {
                (most, ends) = (d, (i, k));
            }
        }
    }
    (0..p.len()).filter(|i| *i != ends.0 && *i != ends.1).all(|i| off_line(p[i], p[ends.0], p[ends.1]) <= most * most * slop)
}

/// Is the angle at the middle point under 90 degrees?
fn sharp(p: [Pt; 3]) -> bool {
    let (mut small, mut large) = (sub(p[1], p[0]), sub(p[1], p[2]));
    let mut len = square(large);
    if square(small) > len {
        len = square(small);
        std::mem::swap(&mut small, &mut large);
    }
    long(small, len).is_some_and(|s| dot(s, large) > 0.0)
}

/// `SkFindCubicMaxCurvature`.
fn bends(p: &[Pt; 4]) -> ([f32; 3], usize) {
    let one = |p: [f32; 4]| {
        let (a, b, c) = (p[1] - p[0], p[2] - 2.0 * p[1] + p[0], p[3] + 3.0 * (p[1] - p[2]) - p[0]);
        [c * c, 3.0 * b * c, 2.0 * b * b + c * a, a * b]
    };
    let (x, y) = (one(p.map(|p| p.0)), one(p.map(|p| p.1)));
    let k: [f32; 4] = std::array::from_fn(|i| x[i] + y[i]);
    if k[0].abs() <= NEAR {
        let (r, n) = roots(k[1], k[2], k[3]);
        return ([r[0], r[1], 0.0], n);
    }
    let inv = 1.0 / k[0];
    let (a, b, c) = (k[1] * inv, k[2] * inv, k[3] * inv);
    let (q, r) = ((a * a - b * 3.0) / 9.0, (2.0 * a * a * a - 9.0 * a * b + 27.0 * c) / 54.0);
    let q3 = q * q * q;
    let (d, third) = (r * r - q3, a / 3.0);
    if d < 0.0 {
        let theta = (r / q3.sqrt()).clamp(-1.0, 1.0).acos();
        let k = -2.0 * q.sqrt();
        let one = |by: f32| (k * ((theta + by) / 3.0).cos() - third).clamp(0.0, 1.0);
        let mut t = [one(0.0), one(std::f32::consts::TAU), one(-std::f32::consts::TAU)];
        t.sort_by(f32::total_cmp);
        let mut n = 1;
        for i in 1..3 {
            if t[i] != t[n - 1] {
                t[n] = t[i];
                n += 1;
            }
        }
        return (t, n);
    }
    let mut a = (r.abs() + d.sqrt()).powf(0.333_333_3);
    if r > 0.0 {
        a = -a;
    }
    if a != 0.0 {
        a += q / a;
    }
    ([(a - third).clamp(0.0, 1.0), 0.0, 0.0], 1)
}

/// `SkFindCubicCusp`: where the curve turns back on a point.
fn cusp(p: &[Pt; 4]) -> Option<f32> {
    let same = |test: usize, line: usize| {
        let v = sub(p[line + 1], p[line]);
        cross(v, sub(p[test], p[line])) * cross(v, sub(p[test + 1], p[line])) >= 0.0
    };
    if p[0] == p[1] || p[2] == p[3] || same(0, 2) || same(2, 0) {
        return None;
    }
    let (t, n) = bends(p);
    let slop = (square(sub(p[1], p[0])) + square(sub(p[2], p[1])) + square(sub(p[3], p[2]))) * 1e-8;
    t[..n].iter().copied().find(|&t| t > 0.0 && t < 1.0 && square(cubic_speed(*p, t)) < slop)
}

/// The arc on a circle around `c` with the radius `r`, from the unit vector `from` to `to`: `SkConic::BuildUnitArc`.
fn round(out: &mut Vec<Verb>, c: Pt, r: f32, from: Pt, to: Pt, clockwise: bool) -> bool {
    let (x, mut y) = (dot(from, to), cross(from, to));
    if y.abs() <= NEAR && x > 0.0 && (if clockwise { y >= 0.0 } else { y <= 0.0 }) {
        return false;
    }
    if !clockwise {
        y = -y;
    }
    let quadrant = match () {
        _ if y == 0.0 => 2,
        _ if x == 0.0 => if y > 0.0 { 1 } else { 3 },
        _ => (y < 0.0) as usize * 2 + ((x < 0.0) != (y < 0.0)) as usize,
    };
    const Q: [Pt; 8] = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0), (-1.0, -1.0), (0.0, -1.0), (1.0, -1.0)];
    let place = |p: Pt| {
        let v = if clockwise { p.1 } else { -p.1 };
        (r * (from.0 * p.0 - from.1 * v) + c.0, r * (from.1 * p.0 + from.0 * v) + c.1)
    };
    for i in 0..quadrant {
        out.push(Verb::Conic(place(Q[i * 2 + 1]), place(Q[(i * 2 + 2) % 8]), QUARTER));
    }
    let last = Q[(quadrant * 2) % 8];
    let k = dot(last, (x, y));
    if k < 1.0 {
        let half = ((1.0 + k) / 2.0).sqrt();
        if let Some(mid) = long((last.0 + x, last.1 + y), 1.0 / half)
            && !is_near(last, mid, NEAR)
        {
            out.push(Verb::Conic(place(mid), place((x, y)), half));
        }
    }
    true
}

struct Stroker {
    pen: Pen,
    /// How far a parabola may be from the edge, and its square.
    slop: f32,
    scale: f32,
    /// The answer and the edge on the inner side of the first turn, of the outline that is open.
    outer: Vec<Verb>,
    inner: Vec<Verb>,
    dots: Vec<Verb>,
    /// The first point, its unit normal, and the point of the edge beside it.
    first: (Pt, Pt, Pt),
    /// The last point of the line, with its unit normal.
    prev: (Pt, Pt),
    /// The number of steps in the open outline. `None`: there is none.
    count: Option<u32>,
    /// Where the open outline starts in `outer`.
    at: usize,
    was_line: bool,
    joined: bool,
    depth: u32,
    tangents: bool,
}

fn set_end(v: &mut [Verb], to: Pt) {
    if let Some(Verb::Move(p) | Verb::Line(p) | Verb::Quad(_, p) | Verb::Conic(_, p, _)) = v.last_mut() {
        *p = to;
    }
}

/// Add `v` (a `Move` and more) from its end to its start.
fn reverse(out: &mut Vec<Verb>, v: &[Verb]) {
    for i in (1..v.len()).rev() {
        let to = v[i - 1].end().unwrap_or_default();
        out.push(match v[i] {
            Verb::Quad(c, _) => Verb::Quad(c, to),
            Verb::Conic(c, _, w) => Verb::Conic(c, to, w),
            _ => Verb::Line(to),
        });
    }
}

impl Stroker {
    fn join(&mut self, to: Pt, line: bool, join: u8) {
        let (pivot, from) = self.prev;
        let (r, k) = (self.pen.half, dot(from, to));
        let turn = from.0 * to.1 > from.1 * to.0;
        let (outer, inner) = if turn { (&mut self.outer, &mut self.inner) } else { (&mut self.inner, &mut self.outer) };
        let (before, after) = if turn { (from, to) } else { (neg(from), neg(to)) };
        let by = times(after, r);
        let near_line = k >= 0.0 && (1.0 - k).abs() <= NEAR;
        match join {
            1 => {
                if near_line || !round(outer, pivot, r, before, after, turn) {
                    return;
                }
            }
            0 => {
                if near_line {
                    return;
                }
                let least = 1.0 / self.pen.miter;
                let half = ((1.0 + k) / 2.0).sqrt();
                let back = k < 0.0 && (1.0 + k).abs() <= NEAR;
                let mid = if back {
                    None
                } else if k == 0.0 && least <= QUARTER {
                    Some(times(add(before, after), r))
                } else if half < least {
                    None
                } else {
                    let mid = if k < 0.0 {
                        let m = (after.1 - before.1, before.0 - after.0);
                        if turn { m } else { neg(m) }
                    } else {
                        add(before, after)
                    };
                    long(mid, r / half)
                };
                if let Some(mid) = mid {
                    let to = add(pivot, mid);
                    if self.was_line { set_end(outer, to) } else { outer.push(Verb::Line(to)) }
                }
                if !line || mid.is_none() {
                    outer.push(Verb::Line(add(pivot, by)));
                }
            }
            _ => outer.push(Verb::Line(add(pivot, by))),
        }
        inner.push(Verb::Line(pivot));
        inner.push(Verb::Line(sub(pivot, by)));
    }

    /// The cap at `pivot`, on the side that `normal` (as long as half the width) and a quarter turn give, up to `to`.
    fn cap(&mut self, pivot: Pt, normal: Pt, to: Pt, line: bool) {
        let along = (-normal.1, normal.0);
        let mid = add(pivot, along);
        match self.pen.cap {
            1 => self.outer.extend([Verb::Conic(add(mid, normal), mid, QUARTER), Verb::Conic(sub(mid, normal), to, QUARTER)]),
            2 if line => {
                set_end(&mut self.outer, add(add(pivot, normal), along));
                self.outer.push(Verb::Line(add(sub(pivot, normal), along)));
            }
            2 => self.outer.extend([Verb::Line(add(add(pivot, normal), along)), Verb::Line(add(sub(pivot, normal), along)), Verb::Line(to)]),
            _ => self.outer.push(Verb::Line(to)),
        }
    }

    fn move_to(&mut self, p: Pt) {
        self.finish(false, false);
        self.count = Some(0);
        self.first.0 = p;
        self.prev.0 = p;
        self.joined = false;
    }

    /// `preJoinTo`: the unit normal of the step to `to`.
    fn start(&mut self, to: Pt, line: bool, join: u8) -> Option<Pt> {
        let unit = match normal(times(sub(to, self.prev.0), self.scale)) {
            Some(n) => n,
            None if self.pen.cap == 0 => return None,
            // A point has no direction: its caps are upright.
            None => (1.0, 0.0),
        };
        if self.count.unwrap_or(0) == 0 {
            let by = times(unit, self.pen.half);
            self.first = (self.first.0, unit, add(self.prev.0, by));
            self.at = self.outer.len();
            self.outer.push(Verb::Move(self.first.2));
            self.inner.push(Verb::Move(sub(self.prev.0, by)));
        } else {
            self.join(unit, line, join);
        }
        self.was_line = line;
        Some(unit)
    }

    fn end(&mut self, to: Pt, unit: Pt) {
        self.joined = true;
        self.prev = (to, unit);
        self.count = Some(self.count.unwrap_or(0) + 1);
    }

    /// `more`: a step that is longer than a point comes in this outline.
    fn line_to(&mut self, to: Pt, join: u8, more: bool) {
        let teeny = is_near(self.prev.0, to, NEAR * self.slop);
        if teeny && (self.pen.cap == 0 || self.joined || more) {
            return;
        }
        let Some(unit) = self.start(to, true, join) else { return };
        let by = times(unit, self.pen.half);
        self.outer.push(Verb::Line(add(to, by)));
        self.inner.push(Verb::Line(sub(to, by)));
        self.end(to, unit);
    }

    fn curve_to(&mut self, curve: Curve) {
        let join = self.pen.join;
        let none = |a: Pt, b: Pt| long(sub(b, a), 1.0).is_none();
        // The points where a curve on one line turns back.
        let (to, tangent, turns) = match curve {
            Curve::Quad([a, b, c]) | Curve::Conic([a, b, c], _) => {
                if none(a, b) || none(b, c) {
                    return self.line_to(c, join, false);
                }
                let mut turns = None;
                if straight(&[a, b, c], 0.000_005) {
                    let (v, k) = (sub(b, a), (a.0 - b.0 - b.0 + c.0, a.1 - b.1 - b.1 + c.1));
                    let (n, d) = (-dot(v, k), square(k));
                    let t = if n <= 0.0 { 0.0 } else if n >= d { 1.0 } else { n / d };
                    if t == 0.0 || (t == 1.0 && matches!(curve, Curve::Quad(_))) || t.is_nan() {
                        return self.line_to(c, join, false);
                    }
                    turns = Some(([curve.at(t).0; 3], 1));
                }
                (c, b, turns)
            }
            Curve::Cubic(p) => {
                let [a, b, c, d] = p;
                let (ab, bc, cd) = (none(a, b), none(b, c), none(c, d));
                if ab as u8 + bc as u8 + cd as u8 >= 2 {
                    return self.line_to(d, join, false);
                }
                let mut turns = None;
                if straight(&p, 0.000_01) {
                    let (t, n) = bends(&p);
                    let (mut at, mut k) = ([a; 3], 0);
                    for &t in t[..n].iter().filter(|t| **t > 0.0 && **t < 1.0) {
                        at[k] = cubic_at(p, t);
                        k += (at[k] != a && at[k] != d) as usize;
                    }
                    if k == 0 {
                        return self.line_to(d, join, false);
                    }
                    turns = Some((at, k));
                }
                (d, if ab { c } else { b }, turns)
            }
        };
        if let Some((at, n)) = turns {
            self.line_to(at[0], join, false);
            for &p in &at[1..n] {
                self.line_to(p, 1, false);
            }
            return self.line_to(to, 1, false);
        }
        let Some(unit) = self.start(tangent, false, join) else { return self.line_to(to, join, false) };
        let (mut parts, mut n) = ([1.0; 3], 1);
        if let Curve::Cubic([a, b, c, d]) = curve {
            // `SkFindCubicInflections`.
            let (u, v, w) = (sub(b, a), (c.0 - 2.0 * b.0 + a.0, c.1 - 2.0 * b.1 + a.1), (d.0 + 3.0 * (b.0 - c.0) - a.0, d.1 + 3.0 * (b.1 - c.1) - a.1));
            let (r, k) = roots(cross(v, w), cross(u, w), cross(u, v));
            parts[..k].copy_from_slice(&r[..k]);
            n = k + 1;
        }
        let mut last = 0.0;
        for &next in &parts[..n] {
            for side in [1.0, -1.0] {
                (self.depth, self.tangents) = (0, false);
                let (a, b) = (self.beside(&curve, last, side).0, self.beside(&curve, next, side).0);
                self.cut(&curve, side, a, b);
            }
            last = next;
        }
        let mut last = unit;
        match curve {
            Curve::Cubic(p) => {
                if let Some(t) = cusp(&p) {
                    let (c, r) = (cubic_at(p, t), self.pen.half);
                    circle(&mut self.dots, c, r, r);
                }
                let [a, b, c, d] = p;
                let v = if none(c, d) { sub(d, b) } else { sub(d, c) };
                if !(none(a, b) && none(a, c)) && let Some(n) = normal(v) {
                    last = n;
                }
            }
            Curve::Quad([_, b, c]) | Curve::Conic([_, b, c], _) => last = normal(times(sub(c, b), self.scale)).unwrap_or(last),
        }
        self.end(to, last);
    }

    /// The point of the edge at `t`, and the point in the middle of the line.
    fn beside(&self, curve: &Curve, t: f32, side: f32) -> (End, Pt) {
        let (at, v) = curve.at(t);
        let dir = long(v, self.pen.half).unwrap_or((self.pen.half, 0.0));
        (End { t, at: (at.0 + side * dir.1, at.1 - side * dir.0), dir }, at)
    }

    /// `intersectRay`: a parabola with the directions of its ends.
    fn meet(&self, a: End, b: End) -> Fit {
        let d = cross(a.dir, b.dir);
        if d == 0.0 || !d.is_finite() {
            return Fit::Line(dot(a.dir, b.dir) < 0.0);
        }
        let v = sub(a.at, b.at);
        let (na, nb) = (cross(b.dir, v), cross(a.dir, v));
        if (na >= 0.0) == (nb >= 0.0) {
            return if off(a.at, b.at, b.dir).max(off(b.at, a.at, a.dir)) <= self.slop * self.slop { Fit::Line(false) } else { Fit::Split };
        }
        let k = na / d;
        if k > k - 1.0 { Fit::Quad(add(a.at, times(a.dir, k))) } else { Fit::Line(dot(a.dir, b.dir) < 0.0) }
    }

    /// `strokeCloseEnough`: is the parabola close to the edge, which is at `on` in the middle? `mid` is the middle of the line there.
    fn close(&self, q: [Pt; 3], on: Pt, mid: Pt) -> bool {
        let within = |p: Pt, by: f32| square(sub(on, p)) <= by * by;
        if within(quad_at(q, 0.5), self.slop) {
            return !sharp(q);
        }
        let outside = |v: f32, q: [f32; 3]| v + self.slop < q[0].min(q[1]).min(q[2]) || v - self.slop > q[0].max(q[1]).max(q[2]);
        if outside(on.0, q.map(|p| p.0)) || outside(on.1, q.map(|p| p.1)) {
            return false;
        }
        let v = sub(mid, on);
        let [c, b, a] = q.map(|p| cross(v, sub(p, on)));
        let (r, n) = roots(a + (c - 2.0 * b), 2.0 * (b - c), c);
        n == 1 && within(quad_at(q, r[0]), self.slop * (1.0 - (r[0] - 0.5).abs() * 2.0)) && !sharp(q)
    }

    /// Add the edge between `a` and `b`. `false`: a number is not finite, and the rest of the curve is left out.
    fn cut(&mut self, curve: &Curve, side: f32, a: End, b: End) -> bool {
        let t = (a.t + b.t) * 0.5;
        let cubic = matches!(curve, Curve::Cubic(_));
        let (mid, on) = self.beside(curve, t, side);
        let edge = |s: &mut Stroker, v: Verb| if side > 0.0 { s.outer.push(v) } else { s.inner.push(v) };
        let fit = self.meet(a, b);
        if cubic && !self.tangents {
            // Until the directions meet, a cubic is only looked at for a line.
            match fit {
                Fit::Quad(_) => self.tangents = true,
                _ => {
                    if (matches!(fit, Fit::Line(_)) || square(sub(a.at, b.at)) <= self.slop * self.slop) && off_line(mid.at, a.at, b.at) < self.slop * self.slop {
                        edge(self, Verb::Line(b.at));
                        return true;
                    }
                }
            }
        }
        if !cubic || self.tangents {
            match fit {
                Fit::Quad(c) if self.close([a.at, c, b.at], mid.at, on) => {
                    edge(self, Verb::Quad(c, b.at));
                    return true;
                }
                Fit::Line(opposite) if !cubic || !opposite => {
                    edge(self, Verb::Line(b.at));
                    return true;
                }
                _ => {}
            }
        }
        if !(b.at.0.is_finite() && b.at.1.is_finite()) {
            return false;
        }
        self.depth += 1;
        if self.depth > curve.limit(self.tangents) {
            edge(self, Verb::Line(b.at));
            return true;
        }
        for (from, to) in [(a, mid), (mid, b)] {
            let t = (from.t + to.t) * 0.5;
            if !(from.t < t && t < to.t) {
                edge(self, Verb::Line(b.at));
                self.depth -= 1;
                return true;
            }
            if !self.cut(curve, side, from, to) {
                return false;
            }
        }
        self.depth -= 1;
        true
    }

    /// The end of an outline. `line`: its last step was a line.
    fn finish(&mut self, close: bool, line: bool) {
        if self.count.is_some_and(|n| n > 0) {
            if close {
                self.join(self.first.1, line, self.pen.join);
                self.outer.push(Verb::Close);
                if let Some(p) = self.inner.last().and_then(Verb::end) {
                    self.outer.push(Verb::Move(p));
                    reverse(&mut self.outer, &self.inner);
                    self.outer.push(Verb::Close);
                }
            } else if let Some(p) = self.inner.last().and_then(Verb::end) {
                let r = self.pen.half;
                self.cap(self.prev.0, times(self.prev.1, r), p, line);
                reverse(&mut self.outer, &self.inner);
                self.cap(self.first.0, times(self.first.1, -r), self.first.2, self.was_line);
                self.outer.push(Verb::Close);
            }
            self.outer.append(&mut self.dots);
        }
        self.inner.clear();
        self.count = None;
    }

    /// Is the open outline only a point?
    fn is_point(&self) -> bool {
        let same = |v: &[Verb]| v.iter().filter_map(Verb::end).all(|p| Some(p) == v.first().and_then(Verb::end));
        same(&self.inner) && same(&self.outer[self.at.min(self.outer.len())..])
    }
}

/// Add a circle or an ellipse, as Skia adds an oval: from the right, clockwise.
pub fn circle(out: &mut Vec<Verb>, c: Pt, rx: f32, ry: f32) {
    let (l, t, r, b) = (c.0 - rx, c.1 - ry, c.0 + rx, c.1 + ry);
    out.extend([
        Verb::Move((r, c.1)),
        Verb::Conic((r, b), (c.0, b), QUARTER),
        Verb::Conic((l, b), (l, c.1), QUARTER),
        Verb::Conic((l, t), (c.0, t), QUARTER),
        Verb::Conic((r, t), (r, c.1), QUARTER),
        Verb::Close,
    ]);
}

/// The box that `path` is, when it is one closed box with upright sides: `[x0, y0, x1, y1]`.
fn as_box(path: &[Verb]) -> Option<[f32; 4]> {
    let [Verb::Move(a), Verb::Line(b), Verb::Line(c), Verb::Line(d), rest @ ..] = path else { return None };
    if !matches!(rest, [Verb::Close]) && !matches!(rest, [Verb::Line(e), Verb::Close] if e == a) {
        return None;
    }
    let upright = (a.1 == b.1 && b.0 == c.0 && c.1 == d.1 && d.0 == a.0) || (a.0 == b.0 && b.1 == c.1 && c.0 == d.0 && d.1 == a.1);
    (upright && a.0 != c.0 && a.1 != c.1).then(|| [a.0.min(c.0), a.1.min(c.1), a.0.max(c.0), a.1.max(c.1)])
}

/// The outline of the line that `pen` draws along `path`, to fill with the non-zero rule. `scale`: the pixels for each unit.
pub fn outline(path: &[Verb], pen: Pen, scale: f32) -> Vec<Verb> {
    let mut pen = pen;
    let mut out = Vec::with_capacity(path.len() * 6);
    let r = pen.half;
    if r.is_nan() || r <= 0.0 {
        return out;
    }
    if let Some([x0, y0, x1, y1]) = as_box(path) {
        let join = if pen.join == 0 && pen.miter < std::f32::consts::SQRT_2 { 2 } else { pen.join };
        let (l, t, rt, b) = (x0 - r, y0 - r, x1 + r, y1 + r);
        let poly = |out: &mut Vec<Verb>, p: &[Pt]| {
            out.push(Verb::Move(p[0]));
            out.extend(p[1..].iter().map(|&p| Verb::Line(p)));
            out.push(Verb::Close);
        };
        match join {
            0 => poly(&mut out, &[(l, t), (rt, t), (rt, b), (l, b)]),
            1 => {
                out.extend([Verb::Move((l, y1)), Verb::Line((l, y0)), Verb::Conic((l, t), (x0, t), QUARTER), Verb::Line((x1, t)), Verb::Conic((rt, t), (rt, y0), QUARTER)]);
                out.extend([Verb::Line((rt, y1)), Verb::Conic((rt, b), (x1, b), QUARTER), Verb::Line((x0, b)), Verb::Conic((l, b), (l, y1), QUARTER), Verb::Close]);
            }
            _ => poly(&mut out, &[(x0, t), (x1, t), (rt, y0), (rt, y1), (x1, b), (x0, b), (l, y1), (l, y0)]),
        }
        if r * 2.0 < (x1 - x0).min(y1 - y0) {
            let (l, t, rt, b) = (x0 + r, y0 + r, x1 - r, y1 - r);
            poly(&mut out, &[(l, t), (l, b), (rt, b), (rt, t)]);
        }
        return out;
    }
    if pen.join == 0 && pen.miter <= 1.0 {
        pen.join = 2;
    }
    let slop = 1.0 / (scale * 4.0);
    let o = (0.0, 0.0);
    let mut s = Stroker { pen, slop, scale, outer: out, inner: Vec::new(), dots: Vec::new(), first: (o, o, o), prev: (o, o), count: None, at: 0, was_line: false, joined: false, depth: 0, tangents: false };
    let mut line = false;
    let mut start = o;
    for (i, &v) in path.iter().enumerate() {
        // A step after a `Close` starts a new outline.
        if s.count.is_none() && !matches!(v, Verb::Move(_) | Verb::Close) {
            s.move_to(start);
        }
        let from = s.prev.0;
        match v {
            Verb::Move(p) => {
                start = p;
                s.move_to(p);
            }
            Verb::Line(p) => {
                let more = || {
                    let mut at = p;
                    path[i + 1..].iter().take_while(|v| !matches!(v, Verb::Move(_) | Verb::Close)).any(|v| {
                        let was = at;
                        at = v.end().unwrap_or(at);
                        was != at
                    })
                };
                let more = is_near(from, p, NEAR * slop) && more();
                s.line_to(p, pen.join, more);
                line = true;
            }
            Verb::Quad(c, p) => {
                s.curve_to(Curve::Quad([from, c, p]));
                line = false;
            }
            Verb::Conic(c, p, w) => {
                s.curve_to(Curve::Conic([from, c, p], w));
                line = false;
            }
            Verb::Cubic(b, c, p) => {
                s.curve_to(Curve::Cubic([from, b, c, p]));
                line = false;
            }
            Verb::Arc(a, p) => {
                arc_conics(from, a, p, |v| match v {
                    Verb::Conic(c, p, w) => {
                        let from = s.prev.0;
                        s.curve_to(Curve::Conic([from, c, p], w));
                        line = false;
                    }
                    _ => {
                        s.line_to(p, pen.join, false);
                        line = true;
                    }
                });
            }
            Verb::Close => {
                // Back to the start with a line, when the last step did not end there.
                if s.count.is_some() && from != start {
                    s.line_to(start, pen.join, false);
                    line = true;
                }
                if pen.cap != 0 && s.count == Some(0) {
                    s.line_to(start, pen.join, false);
                    line = true;
                } else if pen.cap != 0 && s.count.is_some() && s.is_point() {
                    line = true;
                } else {
                    s.finish(true, line);
                }
            }
        }
    }
    s.finish(false, line);
    s.outer
}

/// The outline of a line of 2 times `half` along `segs`, all in pixels.
pub fn along(segs: &[Seg], half: f32) -> Vec<Seg> {
    crate::svg::segs(&outline(&path_of(segs), Pen { half, cap: 0, join: 0, miter: 4.0 }, 1.0), true)
}

/// The path that `segs` make: a new part starts where a piece does not start at the end of the one before it.
pub fn path_of(segs: &[Seg]) -> Vec<Verb> {
    let mut path = Vec::with_capacity(segs.len() + 2);
    let (mut at, mut start) = (None, (0.0, 0.0));
    for s in segs {
        if at != Some(s.start()) {
            start = s.start();
            path.push(Verb::Move(start));
        }
        path.push(match *s {
            Seg::Line(_, p) => Verb::Line(p),
            Seg::Quad(_, c, p) => Verb::Quad(c, p),
            Seg::Cubic(_, a, b, p) => Verb::Cubic(a, b, p),
            Seg::Conic(_, a, p, w) => Verb::Conic(a, p, w),
        });
        at = Some(s.end());
        if s.end() == start && s.start() != start {
            path.push(Verb::Close);
            at = None;
        }
    }
    path
}

/// `segs` as polygons, apart by a NaN point. `wide`: the width of a `How::Frame`.
pub fn flat(segs: &[Seg], how: How, wide: Pt) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::new();
    if let (How::Box | How::Frame, Some(r)) = (how, segs.first()) {
        let ((x0, y0), (x1, y1), (w, h)) = (r.start(), r.end(), (wide.0 / 2.0, wide.1 / 2.0));
        out.extend([(x0 - w, y0 - h), (x1 + w, y0 - h), (x1 + w, y1 + h), (x0 - w, y1 + h)]);
        if how == How::Frame && x1 - x0 > wide.0 && y1 - y0 > wide.1 {
            out.extend([(f32::NAN, f32::NAN), (x0 + w, y0 + h), (x0 + w, y1 - h), (x1 - w, y1 - h), (x1 - w, y0 + h)]);
        }
        return out;
    }
    let mut at = None;
    for s in segs {
        if at != Some(s.start()) {
            if at.is_some() {
                out.push((f32::NAN, f32::NAN));
            }
            out.push(s.start());
        }
        let n = if let Seg::Line(..) = s { 1 } else { 16 };
        out.extend((1..=n).map(|i| {
            let t = i as f32 / n as f32;
            match *s {
                Seg::Line(_, b) => b,
                Seg::Quad(a, b, c) => quad_at([a, b, c], t),
                Seg::Cubic(a, b, c, d) => cubic_at([a, b, c, d], t),
                Seg::Conic(a, b, c, w) => {
                    let (u, v, k) = ((1.0 - t) * (1.0 - t), t * t, 2.0 * w * t * (1.0 - t));
                    let one = |a: f32, b: f32, c: f32| (a * u + b * k + c * v) / (u + k + v);
                    (one(a.0, b.0, c.0), one(a.1, b.1, c.1))
                }
            }
        }));
        at = Some(s.end());
    }
    out
}
