//! The part of an outline inside a box, cut as Skia cuts it (`SkEdgeClipper`, `SkLineClipper`): each curve also ends where it turns around in x,
//! and what is left or right of the box becomes a line along its side. The pieces have other line segments than the whole curve has, so the
//! soft pixels of an outline that reaches out of its clip differ from those of one that does not.

use crate::analytic::{Pt, Seg, mix, monotonic, monotonic_cubic, unit};

/// `clip`: left, top, right and bottom. `cull`: what is right of the box counts for nothing (the outline is not convex).
pub fn cut(segs: &[Seg], clip: [f32; 4], cull: bool) -> Vec<Seg> {
    let mut c = Clipper { clip, cull, out: Vec::with_capacity(segs.len() + 8) };
    for s in segs {
        let (p, n) = s.points();
        let (top, low) = p[..n].iter().fold((f32::MAX, f32::MIN), |m, p| (m.0.min(p.1), m.1.max(p.1)));
        match *s {
            Seg::Line(a, b) => c.line([a, b]),
            _ if top >= clip[3] || low <= clip[1] => {}
            Seg::Quad(a, b, d) => monotonic([a, b, d], |p| monotonic(p.map(turn), |p| c.quad(p.map(turn)))),
            Seg::Cubic(a, b, d, e) => monotonic_cubic([a, b, d, e], |p| monotonic_cubic(p.map(turn), |p| c.cubic(p.map(turn)))),
            Seg::Conic(..) => debug_assert!(false, "Seg::quads was not called"),
        }
    }
    c.out
}

/// Swap x and y.
fn turn((x, y): Pt) -> Pt {
    (y, x)
}

struct Clipper {
    clip: [f32; 4],
    cull: bool,
    out: Vec<Seg>,
}

impl Clipper {
    fn side(&mut self, x: f32, y0: f32, y1: f32, back: bool) {
        self.out.push(if back { Seg::Line((x, y1), (x, y0)) } else { Seg::Line((x, y0), (x, y1)) });
    }

    fn line(&mut self, p: [Pt; 2]) {
        let [left, top, right, bottom] = self.clip;
        let (hi, lo) = if p[0].1 < p[1].1 { (0, 1) } else { (1, 0) };
        if p[lo].1 <= top || p[hi].1 >= bottom {
            return;
        }
        let mut t = p;
        if p[hi].1 < top {
            t[hi] = (across(p.map(turn), top), top);
        }
        if t[lo].1 > bottom {
            t[lo] = (across(p.map(turn), bottom), bottom);
        }
        let back = p[0].0 >= p[1].0;
        let (a, b) = if back { (t[1], t[0]) } else { (t[0], t[1]) };
        if b.0 <= left {
            return self.out.push(Seg::Line((left, t[0].1), (left, t[1].1)));
        }
        if a.0 >= right {
            if !self.cull {
                self.out.push(Seg::Line((right, t[0].1), (right, t[1].1)));
            }
            return;
        }
        let (mut from, mut to) = (a, b);
        if a.0 < left {
            from = (left, across(t, left));
            self.side(left, a.1, from.1, back);
        }
        if b.0 > right {
            to = (right, across(t, right));
            self.side(right, to.1, b.1, back);
        }
        self.out.push(if back { Seg::Line(to, from) } else { Seg::Line(from, to) });
    }

    /// `p` goes one way in x and in y.
    fn quad(&mut self, mut p: [Pt; 3]) {
        let [left, top, right, bottom] = self.clip;
        let mut back = p[0].1 > p[2].1;
        if back {
            p.reverse();
        }
        if p[2].1 <= top || p[0].1 >= bottom {
            return;
        }
        if p[0].1 < top {
            if let Some([_, _, m, r, _]) = chop_quad(p, |p| p.1, top) {
                (p[0], p[1]) = ((m.0, top), (r.0, r.1.max(top)));
            } else {
                p.iter_mut().for_each(|p| p.1 = p.1.max(top));
            }
        }
        if p[2].1 > bottom {
            if let Some([_, l, m, ..]) = chop_quad(p, |p| p.1, bottom) {
                (p[1], p[2]) = ((l.0, l.1.min(bottom)), (m.0, bottom));
            } else {
                p.iter_mut().for_each(|p| p.1 = p.1.min(bottom));
            }
        }
        if p[0].0 > p[2].0 {
            p.reverse();
            back = !back;
        }
        if p[2].0 <= left {
            return self.side(left, p[0].1, p[2].1, back);
        }
        if p[0].0 >= right {
            if !self.cull {
                self.side(right, p[0].1, p[2].1, back);
            }
            return;
        }
        if p[0].0 < left {
            let Some([_, _, m, r, _]) = chop_quad(p, |p| p.0, left) else { return self.side(left, p[0].1, p[2].1, back) };
            self.side(left, p[0].1, m.1, back);
            (p[0], p[1]) = ((left, m.1), (r.0.max(left), r.1));
        }
        if p[2].0 > right {
            if let Some([_, l, m, _, end]) = chop_quad(p, |p| p.0, right) {
                (p[1], p[2]) = ((l.0.min(right), l.1), (right, m.1));
                self.side(right, m.1, end.1, back);
            } else {
                (p[1].0, p[2].0) = (p[1].0.min(right), right);
            }
        }
        self.out.push(if back { Seg::Quad(p[2], p[1], p[0]) } else { Seg::Quad(p[0], p[1], p[2]) });
    }

    /// `p` goes one way in x and in y.
    fn cubic(&mut self, mut p: [Pt; 4]) {
        let [left, top, right, bottom] = self.clip;
        let mut back = p[0].1 > p[3].1;
        if back {
            p.reverse();
        }
        if p[3].1 <= top || p[0].1 >= bottom {
            return;
        }
        if p[0].1 < top {
            let [_, _, _, m, r, s, _] = chop_cubic(p, |p| p.1, top);
            (p[0], p[1], p[2]) = ((m.0, top), (r.0, r.1.max(top)), s);
        }
        if p[3].1 > bottom {
            let [_, k, l, m, ..] = chop_cubic(p, |p| p.1, bottom);
            (p[1], p[2], p[3]) = (k, (l.0, l.1.min(bottom)), (m.0, bottom));
        }
        if p[0].0 > p[3].0 {
            p.reverse();
            back = !back;
        }
        if p[3].0 <= left {
            return self.side(left, p[0].1, p[3].1, back);
        }
        if p[0].0 >= right {
            if !self.cull {
                self.side(right, p[0].1, p[3].1, back);
            }
            return;
        }
        if p[0].0 < left {
            let [_, _, _, m, r, s, _] = chop_cubic(p, |p| p.0, left);
            self.side(left, p[0].1, m.1, back);
            (p[0], p[1], p[2]) = ((left, m.1), (r.0.max(left), r.1), s);
        }
        if p[3].0 > right {
            let [_, k, l, m, _, _, end] = chop_cubic(p, |p| p.0, right);
            (p[1], p[2], p[3]) = (k, (l.0.min(right), l.1), (right, m.1));
            self.side(right, m.1, end.1, back);
        }
        if back {
            p.reverse();
        }
        self.out.push(Seg::Cubic(p[0], p[1], p[2], p[3]));
    }
}

/// The part of a line in the box `clip`: `SkLineClipper::IntersectLine`.
pub fn inside(p: [Pt; 2], [left, top, right, bottom]: [f32; 4]) -> Option<[Pt; 2]> {
    let apart = |a: f32, b: f32, low: f32, high: f32| {
        let (a, b) = (a.min(b), a.max(b));
        b < low || high < a || (a < b && (b == low || high == a))
    };
    if apart(p[0].0, p[1].0, left, right) || apart(p[0].1, p[1].1, top, bottom) {
        return None;
    }
    let mut t = p;
    let (hi, lo) = if p[0].1 < p[1].1 { (0, 1) } else { (1, 0) };
    if t[hi].1 < top {
        t[hi] = (across(p.map(turn), top), top);
    }
    if t[lo].1 > bottom {
        t[lo] = (across(p.map(turn), bottom), bottom);
    }
    let (a, b) = if t[0].0 < t[1].0 { (0, 1) } else { (1, 0) };
    if (t[b].0 <= left || t[a].0 >= right) && (t[0].0 != t[1].0 || t[0].0 < left || t[0].0 > right) {
        return None;
    }
    if t[a].0 < left {
        t[a] = (left, across(t, left));
    }
    if t[b].0 > right {
        t[b] = (right, across(t, right));
    }
    Some(t)
}

/// The y of the line `p` at `x`, between its ends.
fn across([a, b]: [Pt; 2], x: f32) -> f32 {
    if (b.0 - a.0).abs() <= 1.0 / 4096.0 {
        return (a.1 + b.1) * 0.5;
    }
    let y = f64::from(a.1) + (f64::from(x) - f64::from(a.0)) * (f64::from(b.1) - f64::from(a.1)) / (f64::from(b.0) - f64::from(a.0));
    (y as f32).clamp(a.1.min(b.1), a.1.max(b.1))
}

/// Cut a quad where `axis` is `at`: the points of the two parts, which share the middle one.
fn chop_quad(p: [Pt; 3], axis: impl Fn(Pt) -> f32, at: f32) -> Option<[Pt; 5]> {
    let [c0, c1, c2] = p.map(axis);
    let (a, b, c) = (c0 - c1 - c1 + c2, 2.0 * (c1 - c0), c0 - at);
    let t = if a == 0.0 {
        unit(-c, b)?
    } else {
        let dr = f64::from(b) * f64::from(b) - 4.0 * f64::from(a) * f64::from(c);
        if dr < 0.0 {
            return None;
        }
        let r = dr.sqrt() as f32;
        let q = if b < 0.0 { -(b - r) / 2.0 } else { -(b + r) / 2.0 };
        match (unit(q, a), unit(c, q)) {
            (Some(s), Some(t)) => s.min(t),
            (s, t) => s.or(t)?,
        }
    };
    let (l, r) = (mix(p[0], p[1], t), mix(p[1], p[2], t));
    Some([p[0], l, mix(l, r, t), r, p[2]])
}

/// `chop_quad` for a cubic that goes one way along `axis`.
fn chop_cubic(p: [Pt; 4], axis: impl Fn(Pt) -> f32, at: f32) -> [Pt; 7] {
    let c = p.map(|p| f64::from(axis(p)));
    let up = c[3] >= c[0];
    let (mut low, mut high) = (0.0f64, 1.0f64);
    for _ in 0..40 {
        let t = (low + high) / 2.0;
        let u = 1.0 - t;
        let v = u * u * u * c[0] + 3.0 * u * t * (u * c[1] + t * c[2]) + t * t * t * c[3];
        if (v < f64::from(at)) == up { low = t } else { high = t }
    }
    let t = low as f32;
    let (ab, bc, cd) = (mix(p[0], p[1], t), mix(p[1], p[2], t), mix(p[2], p[3], t));
    let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
    [p[0], ab, abc, mix(abc, bcd, t), bcd, cd, p[3]]
}
