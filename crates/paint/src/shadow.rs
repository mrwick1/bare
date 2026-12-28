//! A soft `box-shadow`, with the numbers of Chrome (Skia on the CPU).
//!
//! The shadow of a box with square corners is a product: one number for its column times one for its row (`SkBlurMask::BlurRect`). Any other
//! shadow is a mask of 8 bits, blurred with three running sums across and three down (`SkMaskBlurFilter`). The mask is of the smallest box that
//! has the same corners: the middle row and the middle column stand for all the ones between, so its size does not depend on the box.

use crate::analytic::{self, Seg, Whole};
use crate::canvas::{Canvas, Shape, cover, div255, premul, tint, part};
use crate::round::{self, Round};
use crate::IRect;

/// The shadow is drawn up to this many deviations from its box.
pub const REACH: f32 = 3.0;

/// One shadow. The numbers are not rounded: a shadow can be moved by a part of a pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cast {
    /// The box: nothing goes inside it, or for an `inset` shadow outside it.
    pub edge: Shape,
    /// The box that has the shadow, or for an `inset` shadow the hole in it: x0, y0, x1, y1.
    pub soft: [f32; 4],
    pub rad: [f32; 8],
    /// `inset`: the outer edge of the frame around the hole.
    pub frame: [f32; 4],
    pub sigma: f32,
    pub inset: bool,
    pub color: u32,
}

impl Cast {
    /// The same shadow at `s` device pixels for each CSS pixel, moved by `off`.
    pub fn at(&self, edge: Shape, s: f32, off: (i32, i32)) -> Cast {
        let place = |r: [f32; 4]| [r[0] * s + off.0 as f32, r[1] * s + off.1 as f32, r[2] * s + off.0 as f32, r[3] * s + off.1 as f32];
        Cast { edge, soft: place(self.soft), rad: self.rad.map(|v| v * s), frame: place(self.frame), sigma: self.sigma * s, ..*self }
    }
}

/// `gaussianIntegral` of Skia: a curve of three pieces in place of the real one.
fn integral(x: f32) -> f32 {
    if x > 1.5 {
        return 0.0;
    }
    if x < -1.5 {
        return 1.0;
    }
    let (x2, x3) = (x * x, x * x * x);
    if x > 0.5 {
        0.5625 - (x3 / 6.0 - 3.0 * x2 * 0.25 + 1.125 * x)
    } else if x > -0.5 {
        0.5 - (0.75 * x - x3 / 3.0)
    } else {
        0.4375 + (-x3 / 6.0 - 3.0 * x2 * 0.25 - 1.125 * x)
    }
}

/// The rows and columns of a mask along one side: the first ones, one for all in the middle, and the last ones.
struct Axis {
    /// The first pixel, and the one after the last.
    from: i32,
    to: i32,
    /// How many pixels there are before the middle one, and in all, in the mask.
    left: i32,
    n: i32,
}

impl Axis {
    /// The place in the mask of the pixel `v`.
    fn at(&self, v: i32) -> usize {
        let k = v - self.from;
        (if k <= self.left { k } else { (self.n - (self.to - v)).max(self.left) }) as usize
    }

    /// The pixels that the middle one stands for.
    fn middle(&self) -> (i32, i32) {
        (self.from + self.left, self.to - (self.n - self.left - 1))
    }
}

/// `SkBlurMask::ComputeBlurredScanline` for the side `a..b`, which is longer than the blur is wide.
fn line(a: f32, b: f32, sigma: f32) -> (Axis, Vec<u8>) {
    let size = (6.0 * sigma).ceil() as i32;
    let (pad, per) = (size / 2, 1.0 / (2.0 * sigma));
    let round = |v: f32| (v + 0.5).floor() as i32;
    let (from, to) = (round(a - pad as f32), round(b + pad as f32));
    // Skia blurs a small box and stretches its middle. A box that is not on whole pixels is one pixel smaller, and an odd blur is wider than
    // that: then both sides are in each pixel.
    let whole = (b.ceil() - a.floor()) - (b - a) < 1e-3;
    let curve = |v: f32| (255.0 * v) as u8;
    let (left, v): (i32, Vec<u8>) = if whole || size % 2 == 0 {
        let n = size - size % 2;
        let side = |k: i32| if k == 0 { 255 } else { 255 - curve(integral((pad as f32 - k as f32 - 0.5) * per)) };
        (n, (0..n).rev().chain([0]).chain(0..n).map(side).collect())
    } else {
        let at = |x: i32| 1.5 - (x as f32 + 0.5) * per;
        (2 * pad + 1, (0..4 * pad + 1).map(|x| curve(integral(at(x)) - integral(at(x) + (2 * pad) as f32 * per))).collect())
    };
    (Axis { from, to, left, n: v.len() as i32 }, v)
}

/// What a soft shape covers.
enum Soft {
    /// A box: the numbers of the columns and of the rows.
    Lines(Vec<u8>, Vec<u8>),
    Mask(Vec<u8>),
}

/// A blurred shape.
fn soft(c: &Cast) -> Option<(Axis, Axis, Soft)> {
    let [x0, y0, x1, y1] = c.soft;
    let sharp = REACH * c.sigma <= 1.0;
    let hole = c.inset;
    let empty = x0 >= x1 || y0 >= y1;
    if !hole && c.rad.iter().all(|&v| v <= 0.0) && !sharp {
        let room = ((6.0 * c.sigma).ceil() as i32 / 2 * 2 + 2) as f32;
        if x1 - x0 > room && y1 - y0 > room {
            let ((ax, h), (ay, v)) = (line(x0, x1, c.sigma), line(y0, y1, c.sigma));
            return Some((ax, ay, Soft::Lines(h, v)));
        }
    }
    let blur = Blur::new(if sharp { 0.0 } else { c.sigma });
    let reach = blur.reach();
    let q = &c.rad;
    // Skia blurs a small box with the same corners and stretches it to whole pixels, when there is room for that.
    let room = |a: usize, b: usize| (q[a] + q[b]) + (2 * reach + 3) as f32;
    let stretched = !hole && reach > 0 && q.iter().any(|&v| v > 0.0) && x1.ceil() - x0.floor() >= room(0, 2).max(room(6, 4)) && y1.ceil() - y0.floor() >= room(1, 7).max(room(3, 5));
    let c = if stretched { &Cast { soft: [x0.floor(), y0.floor(), x1.ceil(), y1.ceil()], ..*c } } else { c };
    let [x0, y0, x1, y1] = c.soft;
    let out = if hole { c.frame } else { c.soft };
    // The pixels before the middle, in the mask with no blur. Around the middle `reach` more are like it.
    let axis = |a: f32, b: f32, from: f32, to: f32, ra: f32, rb: f32| {
        let (lo, hi) = (a.floor() as i32, b.ceil() as i32);
        let (left, right) = if hole && empty { (1, 1) } else { ((from + ra).ceil() as i32 - lo, hi - (to - rb).floor() as i32) };
        let (left, right) = (left + 2 * reach, right + 2 * reach);
        let all = hi - lo + 2 * reach;
        let n = all.min(left + right + 1);
        (Axis { from: lo - reach, to: hi + reach, left: left.min(n - 1), n }, all - n)
    };
    let (ax, cut_x) = axis(out[0], out[2], x0, x1, q[0].max(q[6]), q[2].max(q[4]));
    let (ay, cut_y) = axis(out[1], out[3], y0, y1, q[1].max(q[3]), q[5].max(q[7]));
    let (w, h) = (ax.n - 2 * reach, ay.n - 2 * reach);
    if w <= 0 || h <= 0 || w as usize > analytic::MAX_SIDE || h as usize > analytic::MAX_SIDE || ax.n as usize * ay.n as usize > round::MAX {
        return None;
    }
    let (ox, oy) = ((ax.from + reach) as f32, (ay.from + reach) as f32);
    let own = |r: [f32; 4]| [r[0] - ox, r[1] - oy, r[2] - ox - cut_x as f32, r[3] - oy - cut_y as f32];
    let mut segs: Vec<Seg> = Vec::with_capacity(40);
    round::outline(&mut segs, own(out), if hole { &[0.0; 8] } else { q }, false);
    if hole && !empty {
        round::outline(&mut segs, own(c.soft), q, false);
    }
    let (w, h) = (w as usize, h as usize);
    let mut mask = vec![0u8; w * h];
    // The round box is a clip with soft edges for a sharp shadow in it (`Canvas::soft`).
    let soft = hole && sharp && !c.edge.is_square();
    analytic::fill_as(&segs, &mut mask, w, h, Whole { h, small: !soft && analytic::is_small(w, h), convex: !hole, evenodd: hole, points: 0, ends: (true, true), soft, at: (0.0, 0.0), gap: (0, 0) });
    Some((ax, ay, Soft::Mask(blur.run(mask, w, h))))
}

/// The blur of a mask.
enum Blur {
    None,
    /// `sigma` under 2: the curve, as parts of 65536 (the middle one first).
    Curve(Vec<u32>),
    /// Three running sums of `.0` pixels.
    Sums(usize),
}

impl Blur {
    fn new(sigma: f32) -> Blur {
        if sigma <= 0.0 {
            Blur::None
        } else if sigma < 2.0 {
            Blur::Curve(curve(f64::from(sigma)))
        } else {
            Blur::Sums(((sigma.min(135.0) * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor() as usize).max(1))
        }
    }

    fn reach(&self) -> i32 {
        (match self {
            Blur::None => 0,
            Blur::Curve(g) => g.len() - 1,
            Blur::Sums(w) if w % 2 == 1 => 3 * ((w - 1) / 2),
            Blur::Sums(w) => 3 * (w / 2) - 1,
        }) as i32
    }

    /// `mask` of `w` by `h`, with `reach` more on each side.
    fn run(&self, mask: Vec<u8>, w: usize, h: usize) -> Vec<u8> {
        if let Blur::None = self {
            return mask;
        }
        let (r, wide) = (self.reach() as usize, w + 2 * self.reach() as usize);
        if let Blur::Curve(g) = self {
            // Down the columns first, and to whole numbers after each pass (`small_blur`).
            let tall = h + 2 * r;
            let round = |v: &mut Vec<u32>| v.iter_mut().for_each(|v| *v = (*v + 128) >> 8 << 8);
            let from: Vec<u32> = mask.iter().map(|&v| u32::from(v) << 8).collect();
            let mut a = vec![0u32; w * tall];
            fir(g, w, |y| &from[y * w..][..w], h, &mut a);
            round(&mut a);
            let mut turned = vec![0u32; w * tall];
            turn(&a, w, &mut turned);
            let mut b = vec![0u32; wide * tall];
            fir(g, tall, |x| &turned[x * tall..][..tall], w, &mut b);
            let mut out = vec![0u32; wide * tall];
            turn(&b, tall, &mut out);
            return out.iter().map(|v| ((v + 128) >> 8).min(255) as u8).collect();
        }
        // Many rows are the same: each different one is blurred once.
        let mut rows: Vec<usize> = Vec::new();
        let mut of = Vec::with_capacity(h);
        for y in 0..h {
            let same = rows.last().is_some_and(|&k| mask[k * w..][..w] == mask[y * w..][..w]);
            if !same {
                rows.push(y);
            }
            of.push(rows.len() - 1);
        }
        let k = rows.len();
        // Both passes go down the columns, side by side. So the first one takes the columns as rows.
        match self {
            Blur::None | Blur::Curve(_) => mask,
            &Blur::Sums(window) => {
                let mut turned = vec![0u8; w * k];
                for (i, &y) in rows.iter().enumerate() {
                    (0..w).for_each(|x| turned[x * k + i] = mask[y * w + x]);
                }
                let mut a = vec![0u8; wide * k];
                sums(window, k, |x| &turned[x * k..][..k], w, &mut a);
                let mut b = vec![0u8; k * wide];
                turn(&a, k, &mut b);
                let mut out = vec![0u8; wide * (h + 2 * r)];
                sums(window, wide, |y| &b[of[y] * wide..][..wide], h, &mut out);
                out
            }
        }
    }
}

/// The rows of `from`, `w` long, as the columns of `to`.
fn turn<T: Copy>(from: &[T], w: usize, to: &mut [T]) {
    let h = from.len() / w;
    for (y, row) in from.chunks_exact(w).enumerate() {
        for (x, &v) in row.iter().enumerate() {
            to[x * h + y] = v;
        }
    }
}

/// The parts of the curve for a small `sigma` (Lindeberg, with Bessel functions, as in Skia), the middle one first.
fn curve(sigma: f64) -> Vec<u32> {
    let var = sigma * sigma;
    let bessel = |first: f64, step: f64| {
        let (q, mut sum, mut f, mut k) = (var * var / 4.0, first, first, 1.0);
        while f > 1e-6 {
            f *= q / (k * (k + step));
            sum += f;
            k += 1.0;
        }
        sum
    };
    let d = var.exp();
    let mut b = [0.0; 8];
    (b[0], b[1]) = (bessel(1.0, 0.0), bessel(var / 2.0, 1.0));
    let mut g = vec![b[0] / d, b[1] / d];
    let mut n = 1;
    while n < 7 && g[n] > 0.01 {
        b[n + 1] = -(2.0 * n as f64 / var) * b[n] + b[n - 1];
        g.push(b[n + 1] / d);
        n += 1;
    }
    g.truncate(n);
    let side = |g: &[f64]| 2.0 * g[1..].iter().rev().sum::<f64>();
    let all = side(&g) + g[0];
    g.iter_mut().for_each(|v| *v /= all);
    g[0] = 1.0 - side(&g);
    g.iter().map(|v| (v * 65536.0 + 0.5).floor() as u32).collect()
}

/// Blur `n` rows of `w` numbers down the columns, with the curve `g`.
fn fir<'a>(g: &[u32], w: usize, row: impl Fn(usize) -> &'a [u32], n: usize, out: &mut [u32]) {
    let r = g.len() - 1;
    for (y, to) in out.chunks_exact_mut(w).enumerate() {
        // `y` is `r` rows before the first one.
        for from in (y.saturating_sub(2 * r)..=y).take_while(|&k| k < n) {
            let part = g[(from + r).abs_diff(y)];
            for (t, &v) in to.iter_mut().zip(row(from)) {
                *t += (v * part) >> 16;
            }
        }
    }
}

/// Blur `n` rows of `w` numbers down the columns, with three running sums of `window` rows.
fn sums<'a>(window: usize, w: usize, row: impl Fn(usize) -> &'a [u8], n: usize, out: &mut [u8]) {
    let even = 1 - window % 2;
    let part = ((1u64 << 32) as f64 / (window * window * (window + even)) as f64).round() as u64;
    // The rows that the second and the third sum still hold.
    let last = window + even;
    let mut held = vec![0u32; w * (window + last)];
    let (held1, held2) = held.split_at_mut(w * window);
    let mut sum = vec![0u32; w * 3];
    let (s0, rest) = sum.split_at_mut(w);
    let (s1, s2) = rest.split_at_mut(w);
    let zero = vec![0u8; w];
    for (y, to) in out.chunks_exact_mut(w).enumerate() {
        let new = if y < n { row(y) } else { &zero };
        let old = if y >= window && y - window < n { row(y - window) } else { &zero };
        let h1 = &mut held1[y % window * w..][..w];
        let h2 = &mut held2[y % last * w..][..w];
        for x in 0..w {
            let a = s0[x] + u32::from(new[x]) - u32::from(old[x]);
            let b = s1[x] + a - h1[x];
            let c = s2[x] + b - h2[x];
            (s0[x], s1[x], s2[x], h1[x], h2[x]) = (a, b, c, a, b);
            to[x] = ((u64::from(c) * part + (1 << 31)) >> 32) as u8;
        }
    }
}

impl Canvas<'_> {
    /// Draw a shadow.
    #[inline(never)]
    pub fn fill_cast(&mut self, c: &Cast, clip: IRect) {
        let clip = clip.intersect(self.bounds());
        let e = c.edge.r;
        let far = (REACH * c.sigma).ceil() as i32 + 1;
        let [x0, y0, x1, y1] = c.soft;
        let seen = if c.inset { e } else { IRect { x0: x0.floor() as i32 - far, y0: y0.floor() as i32 - far, x1: x1.ceil() as i32 + far, y1: y1.ceil() as i32 + far } };
        if seen.intersect(clip).is_empty() || c.color >> 24 == 0 {
            return;
        }
        let Some((ax, ay, soft)) = soft(c) else { return };
        let vis = IRect { x0: ax.from, y0: ay.from, x1: ax.to, y1: ay.to }.intersect(seen).intersect(clip);
        if vis.is_empty() {
            return;
        }
        let round = if c.edge.is_square() { None } else { Round::placed(&c.edge, None, (0.0, 0.0), crate::gradient::Nest::PAGE, round::Onto::Clip) };
        // The corners that the edge of a raster tile cuts have other pixels.
        let near = e.intersect(vis);
        let own = (round.is_some() && !near.is_empty() && self.cuts(&c.edge, clip)).then(|| self.cover_shape(&c.edge, None, (near, clip), crate::round::Onto::Clip));
        let (color, w) = (premul(c.color), self.width as usize);
        let (ml, mr) = ax.middle();
        let mut held = Vec::new();
        for y in vis.y0..vis.y1 {
            // One row of the mask, before the box cuts it.
            let row: &[u8] = match &soft {
                Soft::Mask(m) => &m[ay.at(y) * ax.n as usize..][..ax.n as usize],
                Soft::Lines(h, v) => {
                    let v = u32::from(v[ay.at(y)]);
                    held.clear();
                    held.extend(h.iter().map(|&h| div255(u32::from(h) * v) as u8));
                    &held
                }
            };
            let inside = y >= e.y0 && y < e.y1;
            let cut = round.as_ref().filter(|_| inside).map(|r| (r, r.row(y)));
            // The columns where the box covers the pixels in full.
            let (hl, hr) = match cut {
                Some((r, c)) => {
                    let (a, b) = r.middle();
                    if a < b && c[r.col(a)] == 255 { (a, b) } else { (e.x0, e.x0) }
                }
                None if inside => (e.x0, e.x1),
                None => (e.x0, e.x0),
            };
            let pixels = &mut self.pixels[y as usize * w..][..w];
            let mut stops = [vis.x0, ml, mr, e.x0, hl, hr, e.x1, vis.x1].map(|x| x.clamp(vis.x0, vis.x1));
            stops.sort_unstable();
            for s in stops.windows(2) {
                let (a, b) = (s[0], s[1]);
                if a >= b {
                    continue;
                }
                let full = a >= hl && a < hr;
                let to = &mut pixels[a as usize..b as usize];
                let from = ax.at(a);
                let some = cut.filter(|_| !full && a >= e.x0 && a < e.x1);
                let flat = a >= ml && a < mr;
                match some {
                    // All of the shadow, or nothing of it.
                    None if full != c.inset => {}
                    None if flat => {
                        if row[from] != 0 {
                            tint(to, part(color, u32::from(row[from])));
                        }
                    }
                    None => {
                        for (p, &m) in to.iter_mut().zip(&row[from..]) {
                            if m != 0 {
                                *p = cover(color, *p, u32::from(m));
                            }
                        }
                    }
                    Some((r, cut)) => {
                        let own = own.as_ref().map(|o| &o[(y - near.y0) as usize * (near.x1 - near.x0) as usize..]);
                        for (x, p) in (a..b).zip(to) {
                            let m = u32::from(row[if flat { from } else { from + (x - a) as usize }]);
                            let k = u32::from(own.map_or_else(|| cut[r.col(x)], |o| o[(x - near.x0) as usize]));
                            let cov = div255(m * if c.inset { k } else { 255 - k });
                            if cov != 0 {
                                *p = cover(color, *p, cov);
                            }
                        }
                    }
                }
            }
        }
    }
}
