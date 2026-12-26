//! Lines of 1 px, with the coverage that Chrome gets.
//!
//! Skia draws a smooth line that is at most 1 px wide as a "hairline" and not as a filled outline: a curve becomes a few straight lines, and
//! each line covers two pixels in each column (or row, when it is steep). This is a port of the parts of `SkScan_Antihair.cpp` and
//! `SkScan_Hairline.cpp` for lines with no caps.
//!
//! Skia: Copyright 2011 Google Inc. Its BSD 3-clause license is `data/licenses/skia.txt`.

use crate::analytic::{Pt, Seg};

const HALF: i32 = 1 << 15;

/// A mask of `w` by `h` that lines are drawn in. Two lines on one pixel cover it as two layers of the color do.
struct Mask<'a> {
    px: &'a mut [u8],
    w: i32,
    h: i32,
}

impl Mask<'_> {
    fn add(&mut self, x: i32, y: i32, a: i32) {
        if a > 0 && (0..self.w).contains(&x) && (0..self.h).contains(&y) {
            let p = &mut self.px[(y * self.w + x) as usize];
            *p = 255 - ((255 - *p as i32) * (255 - a) + 127).div_euclid(255) as u8;
        }
    }

    /// The two pixels that the line covers at the column `u` (at the row `u` when `steep`), where its middle is at `v` (16.16).
    fn pair(&mut self, u: i32, v: i32, coverage: i32, steep: bool) {
        let v = v + HALF;
        let (at, a) = (v >> 16, (v >> 8) & 0xff);
        for (at, a) in [(at - 1, ((255 - a) * coverage) >> 6), (at, (a * coverage) >> 6)] {
            let (x, y) = if steep { (at, u) } else { (u, at) };
            self.add(x, y, a);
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
        let (first, end) = (a.0 >> 6, (b.0 + 63) >> 6);
        let (start, stop) = if end - first == 1 { (b.0 - a.0, 0) } else { (64 - (a.0 & 63), b.0 & 63) };
        for u in first..end {
            let coverage = if u == first { start } else if u == end - 1 && stop > 0 { stop } else { 64 };
            self.pair(u, v, coverage, steep);
            v += slope;
        }
    }
}

/// Draw `segs` as lines of 1 px in the mask of `w` by `h`.
pub fn draw(segs: &[Seg], mask: &mut [u8], w: usize, h: usize) {
    let mut mask = Mask { px: mask, w: w as i32, h: h as i32 };
    let dot6 = |p: Pt| ((p.0 * 64.0) as i32, (p.1 * 64.0) as i32);
    for s in segs {
        let (n, at): (u32, &dyn Fn(f32) -> Pt) = match s {
            Seg::Line(..) => (1, &|_| s.end()),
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
        let mut from = dot6(s.start());
        for i in 1..=n {
            let to = dot6(if i == n { s.end() } else { at(i as f32 / n as f32) });
            mask.line(from, to);
            from = to;
        }
    }
}
