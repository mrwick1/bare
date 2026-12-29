//! Lines of 1 px, with the coverage that Chrome gets.
//!
//! Skia draws a smooth line that is at most 1 px wide as a "hairline" and not as a filled outline: a curve becomes a few straight lines, and
//! each line covers two pixels in each column (or row, when it is steep). This is a port of the parts of `SkScan_Antihair.cpp` and
//! `SkScan_Hairline.cpp`.
//!
//! Skia: Copyright 2011 Google Inc. Its BSD 3-clause license is `data/licenses/skia.txt`.

use crate::analytic::{Dot, Pt, Seg};
use crate::canvas::IRect;
use bare_css::path::Verb;

const HALF: i32 = 1 << 15;

/// A box of `w` by `h` that lines are drawn in.
struct Mask<'a> {
    /// The coverage of the upright and the level lines, when the middle of the box is left out and grows later.
    px: Option<&'a mut [u8]>,
    w: i32,
    h: i32,
    /// The pixels in the order of the lines: each one covers what is there.
    again: &'a mut Vec<Dot>,
    /// `None`: nothing is cut.
    clip: Option<IRect>,
    /// Only the pixels in it are drawn.
    shown: IRect,
}

/// A line of `lines`, from `a` to `b` in 1/64 px, with the clip that cuts it and the pixels that it is drawn in.
#[derive(Clone, Copy, PartialEq)]
pub struct Line {
    pub a: (i32, i32),
    pub b: (i32, i32),
    pub clip: Option<IRect>,
    pub shown: IRect,
}

/// All the pixels.
pub const ALL: IRect = IRect { x0: i32::MIN, y0: i32::MIN, x1: i32::MAX, y1: i32::MAX };

impl Mask<'_> {
    fn add(&mut self, x: i32, y: i32, a: i32, straight: bool, pair: bool) {
        let s = self.shown;
        if a > 0 && (0..self.w).contains(&x) && (0..self.h).contains(&y) && (s.x0..s.x1).contains(&x) && (s.y0..s.y1).contains(&y) {
            let at = (y * self.w + x) as usize;
            // Where two lines meet, each one covers what is there.
            if let (Some(px), true) = (&mut self.px, straight)
                && px[at] == 0
                && !self.again.iter().any(|d| d.at == at)
            {
                px[at] = a as u8;
                return;
            }
            self.again.push(Dot { at, cov: a as u8, pair: pair && !straight });
        }
    }

    /// The two pixels that the line covers at the column `u` (at the row `u` when `steep`), where its middle is at `v` (16.16).
    fn pair(&mut self, u: i32, v: i32, coverage: i32, steep: bool, straight: bool, pair: bool) {
        let v = v + HALF;
        let (at, a) = (v >> 16, (v >> 8) & 0xff);
        for (at, a) in [(at - 1, ((255 - a) * coverage) >> 6), (at, (a * coverage) >> 6)] {
            let (x, y) = if steep { (at, u) } else { (u, at) };
            self.add(x, y, a, straight, pair);
        }
    }

    /// `do_anti_hairline`, with the points in 1/64 px.
    fn line(&mut self, a: (i32, i32), b: (i32, i32)) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let steep = dx.abs() <= dy.abs();
        if dx.abs().max(dy.abs()) > 511 * 64 {
            let mid = ((a.0 >> 1) + (b.0 >> 1), (a.1 >> 1) + (b.1 >> 1));
            self.line(a, mid);
            return self.line(mid, b);
        }
        let turn = |p: (i32, i32)| if steep { (p.1, p.0) } else { p };
        let (mut a, mut b) = (turn(a), turn(b));
        if a.0 > b.0 {
            std::mem::swap(&mut a, &mut b);
        }
        if a.0 == b.0 {
            return;
        }
        let slope = ((b.1 - a.1) << 16) / (b.0 - a.0);
        let mut v = (a.1 << 10) + if slope == 0 { 0 } else { (slope * (32 - (a.0 & 63)) + 32) >> 6 };
        let (mut first, mut end) = (a.0 >> 6, (b.0 + 63) >> 6);
        let (mut start, mut stop) = if end - first == 1 { (b.0 - a.0, 0) } else { (64 - (a.0 & 63), b.0 & 63) };
        if let Some(c) = self.clip {
            let (from, to) = if steep { (c.y0, c.y1) } else { (c.x0, c.x1) };
            if first < from {
                v += slope * (from - first);
                (first, start) = (from, 64);
                if end - first == 1 {
                    (start, stop) = (((b.0 - 1) & 63) + 1, 0);
                }
            }
            if end > to {
                (end, stop) = (to, 0);
            }
            if first >= end {
                return;
            }
        }
        // Skia draws a line that can leave the clip, or is next to its edge, through a blitter that knows no pairs.
        let far = v + (end - first - 1) * slope;
        let (low, high) = (((v.min(far) - HALF) >> 16) - 1, ((v.max(far) + HALF + 0xffff) >> 16) + 1);
        let pair = self.clip.is_none_or(|c| {
            let (from, to) = if steep { (c.x0, c.x1) } else { (c.y0, c.y1) };
            from <= low && high <= to
        });
        for u in first..end {
            let coverage = if u == first { start } else if u == end - 1 && stop > 0 { stop } else { 64 };
            self.pair(u, v, coverage, steep, slope == 0, pair);
            v += slope;
        }
    }
}

/// Draw `segs` as lines of 1 px in a box of `w` by `h`, whose corner is `corner` in their numbers. `clip` cuts the box later: Skia cuts each
/// line there first, 1 px outside of it, and that changes its slope a bit. `px`: see `Mask`. `again`: the pixels.
pub fn draw(segs: &[Seg], px: Option<&mut [u8]>, again: &mut Vec<Dot>, clip: Option<IRect>, corner: (i32, i32), size: (usize, usize)) {
    let mut all = Vec::new();
    lines(segs, clip, corner, ALL, &mut all);
    draw_lines(&all, px, again, size);
}

/// Draw the lines in a box of `w` by `h`, as `draw`.
pub fn draw_lines(all: &[Line], px: Option<&mut [u8]>, again: &mut Vec<Dot>, (w, h): (usize, usize)) {
    let mut mask = Mask { px, w: w as i32, h: h as i32, again, clip: None, shown: ALL };
    for l in all {
        (mask.clip, mask.shown) = (l.clip, l.shown);
        mask.line(l.a, l.b);
    }
}

/// The lines that `draw` draws for `segs`, from the corner of its box.
pub fn lines(segs: &[Seg], clip: Option<IRect>, corner: (i32, i32), shown: IRect, out: &mut Vec<Line>) {
    let moved = |c: IRect| IRect { x0: c.x0.saturating_sub(corner.0), y0: c.y0.saturating_sub(corner.1), x1: c.x1.saturating_sub(corner.0), y1: c.y1.saturating_sub(corner.1) };
    let around = clip.map(|c| [c.x0 as f32 - 1.0, c.y0 as f32 - 1.0, c.x1 as f32 + 1.0, c.y1 as f32 + 1.0]);
    let clip = clip.map(moved);
    let dot6 = |p: Pt| ((p.0 * 64.0) as i32 - corner.0 * 64, (p.1 * 64.0) as i32 - corner.1 * 64);
    for s in segs {
        let (n, at): (u32, &dyn Fn(f32) -> Pt) = match s {
            // A conic is quads here already (`Seg::quads`).
            Seg::Line(..) | Seg::Conic(..) => (1, &|_| s.end()),
            &Seg::Quad(a, b, c) => {
                let away = |a: f32, b: f32, c: f32| ((a + c) / 2.0 - b).abs().ceil() as u32;
                let (x, y) = (away(a.0, b.0, c.0), away(a.1, b.1, c.1));
                let d = x.max(y) + x.min(y) / 2;
                let level = ((33 - d.leading_zeros()) >> 1).min(5);
                let one = |a: f32, b: f32, c: f32, t: f32| {
                    let k = 2.0 * (b - a);
                    ((c - 2.0 * b + a) * t + k) * t + a
                };
                (1 << level, &move |t| (one(a.0, b.0, c.0, t), one(a.1, b.1, c.1, t)))
            }
            &Seg::Cubic(a, b, c, d) => {
                let far = |a: f32, b: f32, c: f32, d: f32| {
                    let (k, l) = (1.0f32 / 3.0, 2.0f32 / 3.0);
                    (b - (k * d + l * a)).abs().max((c - (k * a + l * d)).abs())
                };
                let diff = far(a.0, b.0, c.0, d.0).max(far(a.1, b.1, c.1, d.1));
                let (mut n, mut tol) = (1, 0.125);
                while n < 512 && diff >= tol {
                    n *= 2;
                    tol *= 4.0;
                }
                let one = |a: f32, b: f32, c: f32, d: f32, t: f32| (((d + 3.0 * (b - c) - a) * t + 3.0 * (c - 2.0 * b + a)) * t + 3.0 * (b - a)) * t + a;
                (n, &move |t| (one(a.0, b.0, c.0, d.0, t), one(a.1, b.1, c.1, d.1, t)))
            }
        };
        let mut from = s.start();
        for i in 1..=n {
            let to = if i == n { s.end() } else { at(i as f32 / n as f32) };
            if let Some([a, b]) = around.map_or(Some([from, to]), |c| crate::clipper::inside([from, to], c)) {
                let (a, b) = (dot6(a), dot6(b));
                // The box of the line. Skia looks at the clip only inside of it.
                let own = IRect { x0: (a.0.min(b.0) >> 6) - 1, y0: (a.1.min(b.1) >> 6) - 1, x1: ((a.0.max(b.0) + 63) >> 6) + 1, y1: ((a.1.max(b.1) + 63) >> 6) + 1 };
                out.push(Line { a, b, clip: clip.map(|c| c.intersect(own)).filter(|&c| c != own), shown });
            }
            from = to;
        }
    }
}

/// Make the ends of each open line longer by its cap (1 round, 2 square): `extend_pts`. A part that is one point becomes a short line.
pub fn caps(path: &mut Vec<Verb>, cap: u8) {
    if cap == 0 {
        return;
    }
    let by = if cap == 2 { 0.5 } else { std::f32::consts::PI / 8.0 };
    // Move the first point, and the ones on it, away from the next one.
    let longer = |p: &mut [Pt], or: f32| {
        let (n, v) = match p[1..].iter().position(|q| *q != p[0]) {
            Some(i) => {
                let v = (p[0].0 - p[i + 1].0, p[0].1 - p[i + 1].1);
                let len = v.0.hypot(v.1);
                (i + 1, (v.0 / len, v.1 / len))
            }
            None => (p.len() - 1, (or, 0.0)),
        };
        p[..n].iter_mut().for_each(|q| *q = (q.0 + v.0 * by, q.1 + v.1 * by));
    };
    let (mut i, mut start) = (0, (0.0, 0.0));
    while i < path.len() {
        if let Verb::Move(p) = path[i] {
            start = p;
        } else {
            path.insert(i, Verb::Move(start));
        }
        let end = path[i + 1..].iter().position(|v| matches!(v, Verb::Move(_) | Verb::Close)).map_or(path.len(), |n| i + 1 + n);
        let closed = path.get(end) == Some(&Verb::Close);
        if closed && end == i + 1 {
            path[end] = Verb::Line(start);
            i = end - 1;
            continue;
        }
        for (k, first) in [(i + 1, true), (end - 1, false)] {
            if end == i + 1 {
                break;
            }
            let from = path[k - 1].end().unwrap_or(start);
            let (mut p, n) = match path[k] {
                Verb::Line(b) => ([from, b, b, b], 2),
                Verb::Quad(b, c) | Verb::Conic(b, c, _) => ([from, b, c, c], 3),
                Verb::Cubic(b, c, d) => ([from, b, c, d], 4),
                _ => continue,
            };
            let p = &mut p[..n];
            if closed && p.iter().any(|q| *q != p[0]) {
                continue;
            }
            if first {
                longer(p, 1.0);
                path[k - 1] = Verb::Move(p[0]);
            } else {
                p.reverse();
                longer(p, -1.0);
                p.reverse();
            }
            path[k] = match path[k] {
                Verb::Line(_) => Verb::Line(p[1]),
                Verb::Quad(..) => Verb::Quad(p[1], p[2]),
                Verb::Conic(_, _, w) => Verb::Conic(p[1], p[2], w),
                _ => Verb::Cubic(p[1], p[2], p[3]),
            };
        }
        i = end + closed as usize;
    }
}
