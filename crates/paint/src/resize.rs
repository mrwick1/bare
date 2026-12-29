//! Pictures at another size, with the same numbers as Chrome (Skia).
//!
//! A picture that gets smaller is first halved (`halve`) until one more step makes it smaller than its place: a mip level. Chrome keeps the
//! level at `ceil(size / 2^n)`, but Skia halves with `floor`, so an odd size takes one more step from the nearest level that Skia has.
//! Then each pixel of the place takes the four pixels of that level around its middle, in steps of 1/16 (`Axis`). The colors are premultiplied.

use crate::canvas::premul;

const LANES: u64 = 0x00ff_00ff_00ff_00ff;

/// The four channels, 16 bits apart: a sum of 256 parts of a channel fits.
fn wide(p: u32) -> u64 {
    let p = u64::from(p);
    (p | p << 24) & LANES
}

fn narrow(w: u64) -> u32 {
    (w | w >> 24) as u32
}

/// A pixel of a picture, premultiplied.
pub(crate) fn pre(p: u32) -> u32 {
    match p >> 24 {
        255 => p,
        0 => 0,
        _ => premul(p),
    }
}

/// How many times a picture of `s` is halved for a place of `d` pixels.
pub(crate) fn level(s: (u32, u32), d: (u32, u32)) -> u32 {
    let mut n = 0;
    while (s.0 >> n > 1 || s.1 >> n > 1) && up(s.0, n + 1) >= d.0 && up(s.1, n + 1) >= d.1 {
        n += 1;
    }
    n
}

/// A side after `n` steps, rounded up.
fn up(side: u32, n: u32) -> u32 {
    side.div_ceil(1 << n).max(1)
}

/// The size of the halved picture that a place of `d` pixels takes its colors from: `s` itself when the picture is not halved.
pub(crate) fn level_size(s: (u32, u32), d: (u32, u32)) -> (u32, u32) {
    let n = level(s, d);
    (up(s.0, n), up(s.1, n))
}

/// Half the size, rounded down. An even side takes 2 pixels for one, an odd side 3 (the middle one twice).
fn halve(src: &[u32], (w, h): (usize, usize), pre: impl Fn(u32) -> u32) -> Vec<u32> {
    let taps = |side: usize| match side {
        1 => (1, 1, 0),
        s if s % 2 == 0 => (2, 1, 1),
        _ => (3, 2, 2),
    };
    let ((nx, mx, bx), (ny, my, by)) = (taps(w), taps(h));
    let (dw, dh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        let rows = &src[2 * y * w..(2 * y + ny) * w];
        for x in 0..dw {
            let mut sum = 0;
            for (j, row) in rows.chunks_exact(w).enumerate() {
                let part: u64 = row[2 * x..2 * x + nx].iter().enumerate().map(|(i, &p)| wide(pre(p)) * if i == 1 { mx } else { 1 }).sum();
                sum += part * if j == 1 { my } else { 1 };
            }
            out.push(narrow(sum >> (bx + by) & LANES));
        }
    }
    out
}

/// Where the pixels of one axis of the place come from: the two pixels of the picture, and how many 1/16 parts the second one gives.
pub(crate) struct Axis(Vec<(u32, u32, u64)>);

impl Axis {
    /// The pixels `from..to` of a place of `d` pixels, in a picture of `s`.
    pub fn new(s: u32, d: u32, from: u32, to: u32) -> Axis {
        let k = f64::from(s) / f64::from(d);
        let max = i64::from(s) - 1;
        Axis((from..to).map(|i| {
            let f = (((f64::from(i) + 0.5) * k * 65536.0) as i64) - 0x8000;
            ((f >> 16).clamp(0, max) as u32, ((f >> 16) + 1).clamp(0, max) as u32, (f >> 12 & 15) as u64)
        }).collect())
    }

    /// The `n` pixels of a place that starts `from` pixels after its first pixel, in a picture of `s`: `k` pixels of the picture for one. The
    /// rounding is the one of Skia: a start in 32 bits and equal steps.
    pub fn placed(s: u32, k: f32, from: f32, n: usize) -> Axis {
        let max = i64::from(s) - 1;
        let fixed = |v: f32| (f64::from(v) * 4_294_967_296.0) as i64;
        let (start, step) = (fixed(0.5 * k - from * k) - (1 << 31), fixed(k));
        Axis((0..n as i64).map(|i| {
            let f = (start + step * i) >> 16;
            ((f >> 16).clamp(0, max) as u32, ((f >> 16) + 1).clamp(0, max) as u32, (f >> 12 & 15) as u64)
        }).collect())
    }

    /// The pixels `vis` of the canvas, where the part `from..to` of a picture of `s` fills the pixels `place`. The rounding is the one of Skia
    /// in the tiles of Chrome: 32 bits, a tile for each 254 pixels, and a new start for each 127 pixels of a row (`run`). It decides the
    /// places in the middle of two steps. No color comes from a pixel outside the part.
    pub fn drawn(s: u32, (from, to): (f64, f64), place: (f32, f32), vis: (i32, i32), run: bool) -> Axis {
        let (lo, hi) = (from.floor() as i64, (to - 1e-3).ceil() as i64 - 1);
        let hi = hi.clamp(0, i64::from(s) - 1);
        let lo = lo.clamp(0, hi);
        let scale = (place.1 - place.0) / (to - from) as f32;
        let start = place.0 - from as f32 * scale;
        let back = 1.0 / scale;
        let step = (f64::from(back) * 4_294_967_296.0) as i64;
        Axis((vis.0..vis.1).map(|x| {
            let tile = (x - 1).max(0) / 254 * 254;
            let first = (place.0.floor() as i32).max(tile);
            let head = if run { first + (x - first) / 127 * 127 } else { x };
            let at = ((head - tile) as f32 + 0.5) * back + -(start - tile as f32) * back;
            let f = ((f64::from(at) * 4_294_967_296.0) as i64 - (1 << 31) + step * i64::from(x - head)) >> 16;
            ((f >> 16).clamp(lo, hi) as u32, ((f >> 16) + 1).clamp(lo, hi) as u32, (f >> 12 & 15) as u64)
        }).collect())
    }

    /// Each row of the place: the two rows of the picture `src`, `w` wide, and the parts of the second.
    pub fn rows<'a>(&'a self, src: &'a [u32], w: usize) -> impl Iterator<Item = (&'a [u32], &'a [u32], u64)> {
        self.0.iter().map(move |&(a, b, t)| (&src[a as usize * w..][..w], &src[b as usize * w..][..w], t))
    }

    /// The pixels of one row, from the two rows of the picture. `line` is room for the two rows as one: each pixel of the picture is mixed there once,
    /// and not once for each pixel of the place that shows it. Also: has no pixel alpha?
    pub fn row<'a>(&'a self, (a, b, ty): (&[u32], &[u32], u64), line: &'a mut Vec<u64>, pre: impl Fn(u32) -> u32) -> (bool, impl Iterator<Item = u32> + 'a) {
        let (from, to) = (self.0.first().map_or(0, |p| p.0), self.0.last().map_or(0, |p| p.1 + 1));
        let (a, b) = (&a[from as usize..to as usize], &b[from as usize..to as usize]);
        let mix = |p, q| wide(p) * (16 - ty) + wide(q) * ty;
        line.clear();
        let solid = a.iter().chain(b).fold(!0, |all, p| all & p) >> 24 == 255;
        if solid {
            line.extend(a.iter().zip(b).map(|(&p, &q)| mix(p, q)));
        } else {
            line.extend(a.iter().zip(b).map(|(&p, &q)| mix(pre(p), pre(q))));
        }
        let line = &line[..];
        let px = self.0.iter().map(move |&(l, r, tx)| {
            let (l, r) = (line[(l - from) as usize], line[(r - from) as usize]);
            narrow((l * (16 - tx) + r * tx) >> 8 & LANES)
        });
        (solid, px)
    }
}

fn stretch(src: &[u32], s: (u32, u32), d: (u32, u32), pre: impl Fn(u32) -> u32 + Copy) -> Vec<u32> {
    let (ax, ay) = (Axis::new(s.0, d.0, 0, d.0), Axis::new(s.1, d.1, 0, d.1));
    let mut out = Vec::with_capacity(d.0 as usize * d.1 as usize);
    let mut line = Vec::new();
    for r in ay.rows(src, s.0 as usize) {
        out.extend(ax.row(r, &mut line, pre).1);
    }
    out
}

/// `stretch` as `bilerp_clamp_8888` of Skia counts it: with 16 bits for the place between two pixels. `src` is premultiplied.
fn stretch_clear(src: &[u32], s: (u32, u32), d: (u32, u32)) -> Vec<u32> {
    // The two pixels of the picture, and how far the place is from the middle between them (-1 to 1, in 15 bits).
    let axis = |s: u32, d: u32| {
        let (k, max) = (s as f32 / d as f32, s as i32 - 1);
        (0..d).map(move |i| {
            let q = (65536.0 * ((i as f32 + 0.5) * k) + 0.5).floor() as i32 - 0x8000;
            ((q >> 16).clamp(0, max) as usize, ((q >> 16) + 1).clamp(0, max) as usize, (q & 0xffff) - 0x8000)
        })
    };
    let columns: Vec<_> = axis(s.0, d.0).collect();
    // `mulhrs`.
    let part = |t: i32, by: i32| (t * by + 0x4000) >> 15;
    let mut out = Vec::with_capacity(d.0 as usize * d.1 as usize);
    for (y0, y1, ty) in axis(s.1, d.1) {
        let (a, b) = (&src[y0 * s.0 as usize..][..s.0 as usize], &src[y1 * s.0 as usize..][..s.0 as usize]);
        out.extend(columns.iter().map(|&(x0, x1, tx)| {
            let (p, q, s, t) = (a[x0], a[x1], b[x0], b[x1]);
            if p == q && p == s && p == t {
                return p;
            }
            [0, 8, 16, 24].into_iter().fold(0, |out, at| {
                let of = |p: u32| (p >> at & 255) as i32;
                let along = |l: i32, r: i32| (part(tx, (r - l) << 7) + ((r + l) << 7) + 1) >> 1;
                let (top, bottom) = (along(of(p), of(q)), along(of(s), of(t)));
                out | ((part(ty, bottom - top) + top + bottom + 0x80) as u32 >> 8 & 255) << at
            })
        }));
    }
    out
}

/// The picture `src` of `s` pixels, halved `n` times and premultiplied, and its size.
pub(crate) fn halved(src: &[u32], s: (u32, u32), n: u32) -> (Vec<u32>, (u32, u32)) {
    let (mut px, mut size) = (src.iter().map(|&p| pre(p)).collect::<Vec<_>>(), s);
    for _ in 0..n {
        px = halve(&px, (size.0 as usize, size.1 as usize), |p| p);
        size = ((size.0 / 2).max(1), (size.1 / 2).max(1));
    }
    (px, size)
}

/// The picture `src` of `s` pixels at `d` pixels, premultiplied.
pub(crate) fn resize(src: &[u32], s: (u32, u32), d: (u32, u32)) -> Vec<u32> {
    let n = level(s, d);
    if n == 0 {
        return stretch(src, s, d, pre);
    }
    let want = (up(s.0, n), up(s.1, n));
    // The level of Skia for that size.
    let k = (f64::from(want.0) / f64::from(s.0) * f64::from(want.1) / f64::from(s.1)).sqrt();
    let steps = (-k.log2()).max(0.5).floor() as u32;
    let mut size = s;
    let mut px: Option<Vec<u32>> = None;
    for _ in 0..steps {
        let from = (size.0 as usize, size.1 as usize);
        px = Some(match &px {
            None => halve(src, from, pre),
            Some(p) => halve(p, from, |p| p),
        });
        size = ((size.0 / 2).max(1), (size.1 / 2).max(1));
    }
    let px = match px {
        // Skia draws a picture into its new size through another path (`SkPixmap::scalePixels` with `kSrc`).
        None => stretch_clear(&src.iter().map(|&p| pre(p)).collect::<Vec<_>>(), size, want),
        Some(p) if size == want => p,
        Some(p) => stretch_clear(&p, size, want),
    };
    if want == d { px } else { stretch(&px, want, d, |p| p) }
}
