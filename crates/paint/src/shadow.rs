//! A soft `box-shadow`: the blur of a box with round corners, found directly for each pixel. No bitmap is blurred.
//!
//! The Gaussian blur of a box with square corners is `X(x) * Y(y)`: how much of the curve is between the two sides, along each axis. Each round corner
//! takes away a part near it. The corner is cut into a few slabs, each one a box, so its part is a sum of products too. All that depends on
//! `x` is found once. A pixel then costs one product, and one more for each slab of a corner near it.

use super::canvas::{Canvas, Shape};
use crate::IRect;

/// The curve is cut at this many deviations, as Chrome does.
pub const REACH: f32 = 3.0;

/// The part of the Gaussian curve left of `z` deviations.
fn phi(z: f32) -> f32 {
    // Abramowitz and Stegun 26.2.16: the error is less than 0.00001.
    let t = 1.0 / (1.0 + 0.33267 * z.abs());
    let tail = 0.398_942_3 * (-0.5 * z * z).exp() * t * (0.436_183_6 + t * (-0.120_167_6 + t * 0.937_298));
    if z < 0.0 { tail } else { 1.0 - tail }
}

/// One slab of a corner: the rows `y0..y1`, and how much it takes away in each column from `x0`.
struct Slab {
    y0: f32,
    y1: f32,
    x0: i32,
    part: Vec<f32>,
}

impl Canvas<'_> {
    /// Draw the shadow `s`, blurred with the deviation `sigma`: outside `edge`, or for an `inset` shadow what is inside `edge` and not in `s`.
    #[inline(never)]
    pub fn fill_shadow(&mut self, s: &Shape, edge: &Shape, sigma: f32, inset: bool, color: u32, clip: IRect) {
        let reach = (REACH * sigma).ceil() as i32;
        let r = s.r;
        let soft = IRect { x0: r.x0 - reach, y0: r.y0 - reach, x1: r.x1 + reach, y1: r.y1 + reach };
        let vis = if inset { edge.r } else { soft }.intersect(clip).intersect(self.bounds());
        if vis.is_empty() || color >> 24 == 0 {
            return;
        }
        let between = |p: i32, a: i32, b: i32| {
            let p = p as f32 + 0.5;
            if a >= b { 0.0 } else { phi((p - a as f32) / sigma) - phi((p - b as f32) / sigma) }
        };
        let across: Vec<f32> = (vis.x0..vis.x1).map(|x| between(x, r.x0, r.x1)).collect();
        let slabs = slabs(s, sigma, reach, vis);
        // From `ml` to `mr` no side and no corner changes the shadow: one color for each row.
        let q = &s.rad;
        let ml = (r.x0 + q[0].max(q[6]).ceil() as i32 + reach).clamp(vis.x0, vis.x1);
        let mr = (r.x1 - q[2].max(q[4]).ceil() as i32 - reach).clamp(ml, vis.x1);
        let mut row = vec![0.0f32; across.len()];
        for y in vis.y0..vis.y1 {
            let down = between(y, r.y0, r.y1);
            let ends = [(vis.x0, ml), (mr, vis.x1)];
            for (a, b) in ends {
                let at = (a - vis.x0) as usize..(b - vis.x0) as usize;
                for (v, x) in row[at.clone()].iter_mut().zip(&across[at]) {
                    *v = x * down;
                }
            }
            let mid = y as f32 + 0.5;
            for k in &slabs {
                let w = phi((mid - k.y0) / sigma) - phi((mid - k.y1) / sigma);
                if w > 0.0005 {
                    for (v, p) in row[(k.x0 - vis.x0) as usize..].iter_mut().zip(&k.part) {
                        *v -= w * p;
                    }
                }
            }
            // The columns that `edge` covers in full, where an outer shadow draws nothing.
            let (el, er) = edge.zone(y);
            let hidden = if !inset && y >= edge.r.y0 && y < edge.r.y1 { (edge.r.x0 + el, edge.r.x1 - er) } else { (0, 0) };
            let show = |v: f32, x: i32| if inset { (1.0 - v) * edge.cov(x, y) } else { v * (1.0 - edge.cov(x, y)) };
            for (a, b) in ends {
                let mut x = a;
                while x < b {
                    if x >= hidden.0 && x < hidden.1 {
                        x = hidden.1;
                        continue;
                    }
                    self.plot(x, y, color, show(row[(x - vis.x0) as usize], x).clamp(0.0, 1.0));
                    x += 1;
                }
            }
            // The middle: a corner of `edge` can reach into it when the shadow is moved far.
            let (pl, pr) = ((edge.r.x0 + el).clamp(ml, mr), (edge.r.x1 - er).clamp(ml, mr));
            let plain = if y >= edge.r.y0 && y < edge.r.y1 { (pl, pr.max(pl)) } else { (ml, ml) };
            if inset {
                self.run(plain.0, plain.1, y, color, 1.0 - down);
                for x in (ml..plain.0).chain(plain.1..mr) {
                    self.plot(x, y, color, show(down, x));
                }
            } else if plain.0 >= plain.1 {
                self.run(ml, mr, y, color, down);
            } else {
                for (a, b, corner) in [(ml, plain.0, (edge.r.x0, plain.0)), (plain.1, mr, (plain.1, edge.r.x1))] {
                    // Outside `edge` in full, then the columns of its corner.
                    let (ca, cb) = (corner.0.clamp(a, b), corner.1.clamp(a, b));
                    self.run(a, ca, y, color, down);
                    self.run(cb, b, y, color, down);
                    for x in ca..cb {
                        self.plot(x, y, color, show(down, x));
                    }
                }
            }
        }
    }

    /// The columns `a..b` of the row `y`, with `cov` of the strength of `color`.
    fn run(&mut self, a: i32, b: i32, y: i32, color: u32, cov: f32) {
        let alpha = ((color >> 24) as f32 * cov.clamp(0.0, 1.0) + 0.5) as u32;
        if a < b && alpha > 0 {
            self.fill(IRect { x0: a, y0: y, x1: b, y1: y + 1 }, color & 0x00ff_ffff | alpha << 24);
        }
    }
}

/// The slabs of the four corners of `s`, for the columns of `vis`.
fn slabs(s: &Shape, sigma: f32, reach: i32, vis: IRect) -> Vec<Slab> {
    let (r, q) = (s.r, &s.rad);
    let mut out = Vec::new();
    // (radius along x, along y, is on the right, is at the bottom)
    for (rx, ry, right, bottom) in [(q[0], q[1], false, false), (q[2], q[3], true, false), (q[4], q[5], true, true), (q[6], q[7], false, true)] {
        if rx <= 0.0 || ry <= 0.0 {
            continue;
        }
        let wide = rx.ceil() as i32 + reach;
        let (a, b) = if right { (r.x1 - wide, r.x1 + reach) } else { (r.x0 - reach, r.x0 + wide) };
        let (a, b) = (a.max(vis.x0), b.min(vis.x1));
        if a >= b {
            continue;
        }
        // A slab is at most half a deviation high: the curve is nearly flat over it.
        let n = (2.0 * ry / sigma).ceil().clamp(2.0, 24.0);
        for i in 0..n as i32 {
            let (from, to) = (ry * i as f32 / n, ry * (i + 1) as f32 / n);
            // The mean width that the corner takes away in these rows, from the side of the box to the curve.
            let gap = (0..4).map(|j| {
                let h = 1.0 - (from + (to - from) * (j as f32 + 0.5) / 4.0) / ry;
                rx * (1.0 - (1.0 - h * h).max(0.0).sqrt())
            }).sum::<f32>() / 4.0;
            let (g0, g1) = if right { (r.x1 as f32 - gap, r.x1 as f32) } else { (r.x0 as f32, r.x0 as f32 + gap) };
            let part = (a..b).map(|x| phi((x as f32 + 0.5 - g0) / sigma) - phi((x as f32 + 0.5 - g1) / sigma)).collect();
            let (y0, y1) = if bottom { (r.y1 as f32 - to, r.y1 as f32 - from) } else { (r.y0 as f32 + from, r.y0 as f32 + to) };
            out.push(Slab { y0, y1, x0: a, part });
        }
    }
    out
}
