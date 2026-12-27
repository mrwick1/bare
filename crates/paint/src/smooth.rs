//! A box under any matrix (a turn by any angle, a scale, a skew). `turned` in `lib.rs` does the exact case.
//!
//! The canvas has no alpha, so the body of the box is drawn twice into bitmaps of its own: over white, then over black. A pixel that the body
//! covers in part shows the same in both with a difference of `255 * (1 - alpha)`. That gives the alpha, and the color times alpha is the pixel
//! over black. Then each pixel of the canvas inside the box takes its color from the four pixels around the point that the inverse matrix gives
//! (a bilinear sample), and is put over what the canvas has. The edge of the box is smooth: a ring of clear pixels is around the bitmap.
//! Windows draws the same pixels: no platform code.

use crate::canvas::{self, Canvas, IRect};
use crate::display::{out_box, Item};
use crate::{items, State};

const LANES: u32 = 0x00ff_00ff;

/// `p` and `q` mixed: `t` of 256 parts of `q`. Each of the four channels goes the same way, so a color that is not above its alpha stays so.
fn lerp(p: u32, q: u32, t: u32) -> u32 {
    let rb = (((p & LANES) * (256 - t) + (q & LANES) * t) >> 8) & LANES;
    let ag = (((p >> 8) & LANES) * (256 - t) + ((q >> 8) & LANES) * t) & !LANES;
    rb | ag
}

/// `p` times `k` of 255 (each channel, rounded).
pub(crate) fn scale(p: u32, k: u32) -> u32 {
    let rb = (p & LANES) * k + 0x0080_0080;
    let ag = ((p >> 8) & LANES) * k + 0x0080_0080;
    let rb = ((rb + ((rb >> 8) & LANES)) >> 8) & LANES;
    let ag = (ag + ((ag >> 8) & LANES)) & !LANES;
    rb | ag
}

pub(crate) fn take(st: &mut State, n: usize, fill: u32) -> Vec<u32> {
    let mut v = st.spare.pop().unwrap_or_default();
    v.clear();
    v.resize(n, fill);
    v
}

/// `map` is a box drawn over white, and `black` the same box over black. Make `map` its premultiplied pixels with their alpha: the alpha comes from the
/// difference, and the color over black is right as it is. A color is never over its alpha.
pub(crate) fn alpha(map: &mut [u32], black: &[u32]) {
    for (p, &k) in map.iter_mut().zip(black) {
        let o = *p;
        if o == k {
            continue;
        }
        let d = |s: u32| ((o >> s) & 255).saturating_sub((k >> s) & 255);
        let a = 255 - ((d(16) + d(8) + d(0)) / 3).min(255);
        let c = |s: u32| ((k >> s) & 255).min(a) << s;
        *p = a << 24 | c(16) | c(8) | c(0);
    }
}

/// Draw `body`, the items of the box `r` (page pixels), on `canvas` under the matrix `m`. `clip` and `bounds` are as for `turned`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn smooth(st: &mut State, canvas: &mut Canvas, body: &[Item], r: IRect, m: bare_css::transform::Mat, off: (i32, i32), clip: IRect, bounds: IRect) {
    let Some(inv) = bare_css::transform::invert(m) else { return };
    // The bitmap has one clear pixel all around.
    let (w, h) = ((r.x1 - r.x0) as usize + 2, (r.y1 - r.y0) as usize + 2);
    let inner = IRect { x0: 1, y0: 1, x1: w as i32 - 1, y1: h as i32 - 1 };
    let mut both = [(0xffff_ffff, Vec::new()), (0xff00_0000, Vec::new())];
    for (fill, px) in both.iter_mut() {
        let mut sub = Canvas { width: w as u32, height: h as u32, pixels: canvas::Pixels::Own(take(st, w * h, *fill)), by: (0.0, 0.0), nest: (0, 0) };
        st.clips.push(inner);
        items(st, &mut sub, body, (1 - r.x0, 1 - r.y0));
        st.clips.pop();
        *px = sub.pixels.into_vec();
    }
    let [(_, mut map), (_, black)] = both;
    alpha(&mut map, &black);
    st.spare.push(black);
    map[..w].fill(0);
    map[(h - 1) * w..].fill(0);
    for row in map.chunks_mut(w) {
        row[0] = 0;
        row[w - 1] = 0;
    }
    // The pixels of the canvas that the box can reach.
    let bx = out_box(bare_css::transform::bounds(m, [r.x0 as f32, r.y0 as f32, r.x1 as f32, r.y1 as f32]));
    let reach = IRect { x0: bx.x0 + off.0, y0: bx.y0 + off.1, x1: bx.x1 + off.0, y1: bx.y1 + off.1 }.intersect(clip).intersect(bounds);
    let cw = canvas.width as usize;
    // The place in the bitmap of a point of the canvas: the middle of a pixel is a half off its corner.
    let (px, py) = (off.0 as f32, off.1 as f32);
    let at = |x: f32, y: f32| {
        let (x, y) = (x + 0.5 - px, y + 0.5 - py);
        (inv[0] * x + inv[2] * y + inv[4] - r.x0 as f32 + 0.5, inv[1] * x + inv[3] * y + inv[5] - r.y0 as f32 + 0.5)
    };
    let flat = bare_css::transform::is_flat(&m);
    // A point is `1 + u` pixels in from the left edge of the padded bitmap (`u` from -1). Only a point that is in the bitmap is drawn.
    let (wf, hf) = (w as f32 - 1.0, h as f32 - 1.0);
    for y in reach.y0..reach.y1 {
        let (mut u, mut v) = at(reach.x0 as f32, y as f32);
        let row = &mut canvas.pixels[y as usize * cw..(y as usize + 1) * cw];
        if !flat {
            // Far things are small: a division for each pixel.
            for x in reach.x0..reach.x1 {
                let (sx, sy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                let k = inv[6] * sx + inv[7] * sy + inv[8];
                if k <= 0.0 {
                    continue;
                }
                let u = (inv[0] * sx + inv[2] * sy + inv[4]) / k - r.x0 as f32 + 0.5;
                let v = (inv[1] * sx + inv[3] * sy + inv[5]) / k - r.y0 as f32 + 0.5;
                if u >= 0.0 && u < wf && v >= 0.0 && v < hf {
                    let (iu, iv) = (u as usize, v as usize);
                    let i = iv * w + iu;
                    let tu = ((u - iu as f32) * 256.0) as u32;
                    let s = lerp(lerp(map[i], map[i + 1], tu), lerp(map[i + w], map[i + w + 1], tu), ((v - iv as f32) * 256.0) as u32);
                    let d = &mut row[x as usize];
                    *d = s + scale(*d, 255 - (s >> 24));
                }
            }
            continue;
        }
        for d in &mut row[reach.x0 as usize..reach.x1 as usize] {
            // `u` and `v` are 0 or more for a point that is inside, and the whole part is the pixel (no `floor`: it is a call).
            if u >= 0.0 && u < wf && v >= 0.0 && v < hf {
                let (iu, iv) = (u as usize, v as usize);
                let i = iv * w + iu;
                let (p, q, r, t) = (map[i], map[i + 1], map[i + w], map[i + w + 1]);
                let s = if p == q && q == r && r == t {
                    p
                } else {
                    let tu = ((u - iu as f32) * 256.0) as u32;
                    lerp(lerp(p, q, tu), lerp(r, t, tu), ((v - iv as f32) * 256.0) as u32)
                };
                let a = s >> 24;
                if a == 255 {
                    *d = s;
                } else if a != 0 {
                    *d = s + scale(*d, 255 - a);
                }
            }
            u += inv[0];
            v += inv[1];
        }
    }
    st.spare.push(map);
}
