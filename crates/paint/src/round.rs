//! The coverage of a box with round corners, with the numbers that Chrome gets.
//!
//! Chrome makes a path of the box: each corner is a conic, cut in a power of two of parabolas (`SkConic` in Skia), and fills the path
//! with the walk of `analytic.rs`. The same corners at the same whole pixel give the same numbers, so the mask here is of the smallest
//! box that has the corners: the middle row and the middle column stand for all the ones between. The last few masks are kept: a
//! page draws the same button and the same card many times.

use crate::analytic::{self, Pt, Seg, Whole};
use crate::canvas::{IRect, Shape};
use std::cell::RefCell;
use std::rc::Rc;

/// How many masks are kept, and the largest one in bytes.
const KEPT: usize = 8;
const KEPT_BYTES: usize = 4096;
/// The largest mask that is made: a corner of about 2,000 px.
const MAX: usize = 1 << 22;

#[derive(PartialEq, Clone, Copy)]
struct Key {
    outer: [f32; 8],
    /// The hole of a ring: its box and its corners.
    inner: Option<(IRect, [f32; 8])>,
    w: i32,
    h: i32,
    small: bool,
    /// The rows of a ring, 64 at most when its mask has fewer: more change nothing (`Whole::h`).
    rows: i32,
}

/// The coverage of one shape, or of a ring.
pub struct Round {
    mask: Rc<Vec<u8>>,
    r: IRect,
    w: i32,
    h: i32,
    /// The columns at the left and the rows at the top before the middle ones.
    left: i32,
    top: i32,
}

thread_local! {
    static MASKS: RefCell<Vec<(Key, Rc<Vec<u8>>)>> = const { RefCell::new(Vec::new()) };
}

impl Round {
    /// The mask of `s`, or of what is in `s` and not in `hole`. `None`: the corners are too big for a mask.
    pub fn new(s: &Shape, hole: Option<&Shape>) -> Option<Round> {
        let r = s.r;
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        let hole = hole.filter(|i| !i.r.is_empty());
        // Half of the side, exactly: a radius that was made smaller to fit is a bit off, and that would leave a line between two curves.
        let mut rad = s.rad;
        for (i, v) in rad.iter_mut().enumerate() {
            let half = if i % 2 == 0 { w } else { h } as f32 / 2.0;
            if (*v - half).abs() < 0.01 {
                *v = half;
            }
        }
        let q = &rad;
        let up = |a: f32, b: f32| a.max(b).ceil() as i32;
        let mut ends = [up(q[0], q[6]), up(q[1], q[3]), up(q[2], q[4]), up(q[5], q[7])];
        if let Some(i) = hole {
            let q = &i.rad;
            let inner = [i.r.x0 - r.x0 + up(q[0], q[6]), i.r.y0 - r.y0 + up(q[1], q[3]), r.x1 - i.r.x1 + up(q[2], q[4]), r.y1 - i.r.y1 + up(q[5], q[7])];
            for (a, b) in ends.iter_mut().zip(inner) {
                *a = (*a).max(b);
            }
        }
        let [left, top, right, bottom] = ends;
        let (mw, mh) = (w.min(left + right + 1), h.min(top + bottom + 1));
        let (cut_x, cut_y) = (w - mw, h - mh);
        if mw <= 0 || mh <= 0 || mw as usize > analytic::MAX_SIDE || mh as usize > analytic::MAX_SIDE || mw as usize * mh as usize > MAX {
            return None;
        }
        let small = analytic::is_small(w as usize, h as usize);
        let hole = hole.map(|i| (IRect { x0: i.r.x0 - r.x0, y0: i.r.y0 - r.y0, x1: i.r.x1 - r.x0 - cut_x, y1: i.r.y1 - r.y0 - cut_y }, i.rad));
        let key = Key { outer: rad, inner: hole, w: mw, h: mh, small, rows: if hole.is_some() { h.min(mh.max(64)) } else { 0 } };
        let mask = MASKS.with_borrow_mut(|m| {
            if let Some(k) = m.iter().position(|e| e.0 == key) {
                m[..=k].rotate_right(1);
                return m[0].1.clone();
            }
            let mut segs = Vec::with_capacity(40);
            let stroke = hole.is_some_and(|(r, rad)| is_stroke(&rad, r, &rad, (mw, mh)));
            outline(&mut segs, [0.0, 0.0, mw as f32, mh as f32], &rad, stroke, false);
            if let Some((r, rad)) = &hole {
                outline(&mut segs, [r.x0, r.y0, r.x1, r.y1].map(|v| v as f32), rad, stroke, true);
            }
            let mut mask = vec![0u8; mw as usize * mh as usize];
            analytic::fill_as(&segs, &mut mask, mw as usize, mh as usize, Whole { h: h as usize, small, convex: hole.is_none() });
            let mask = Rc::new(mask);
            if mask.len() <= KEPT_BYTES {
                m.truncate(KEPT - 1);
                m.insert(0, (key, mask.clone()));
            }
            mask
        });
        Some(Round { mask, r, w: mw, h: mh, left, top })
    }

    /// The row of the mask for the row `y` of the canvas, which is in the box.
    #[inline]
    pub fn row(&self, y: i32) -> &[u8] {
        let k = place(y, self.r.y0, self.r.y1, self.top, self.h);
        &self.mask[(k * self.w) as usize..][..self.w as usize]
    }

    /// Where the column `x` of the canvas is in a row of the mask.
    #[inline]
    pub fn col(&self, x: i32) -> usize {
        place(x, self.r.x0, self.r.x1, self.left, self.w) as usize
    }

    /// The columns of the canvas before `.0` and from `.1` on have a column of their own in the mask. The ones between are all the middle one.
    pub fn middle(&self) -> (i32, i32) {
        let l = self.r.x0 + self.left.min(self.w);
        (l, (self.r.x1 - (self.w - self.left - 1).max(0)).max(l))
    }
}

/// The mask of a line of 1 px on a circle that is `d` wide, and its side: 1 px more than the circle on each side.
pub fn circle(d: i32) -> (Vec<u8>, usize) {
    let side = d.clamp(1, 1000) + 2;
    let mut segs = Vec::with_capacity(32);
    let r = d as f32 / 2.0;
    outline(&mut segs, [0.5, 0.5, side as f32 - 0.5, side as f32 - 0.5], &[r + 0.5; 8], true, false);
    if d > 1 {
        outline(&mut segs, [1.5, 1.5, side as f32 - 1.5, side as f32 - 1.5], &[r - 0.5; 8], true, true);
    }
    let side = side as usize;
    let mut mask = vec![0u8; side * side];
    analytic::fill(&segs, &mut mask, side, side);
    (mask, side)
}

/// The place in a mask of `n` for `v` between `a` and `b`, with the middle one at `mid`.
#[inline]
fn place(v: i32, a: i32, b: i32, mid: i32, n: i32) -> i32 {
    let k = v - a;
    if k <= mid { k } else { (n - (b - v)).max(mid) }
}

/// Does Chrome draw the ring between the box of `w` by `h` with the radii `o` and the box `r` with the radii `i` as a line of one width
/// (`IsSimpleDRRect` in Blink)? All sides are as wide, and each corner is a part of a circle.
fn is_stroke(o: &[f32; 8], r: IRect, i: &[f32; 8], (w, h): (i32, i32)) -> bool {
    let side = r.x0;
    [r.y0, w - r.x1, h - r.y1] == [side; 3]
        && o.chunks_exact(2).zip(i.chunks_exact(2)).all(|(o, i)| (o == [0.0; 2] && i == [0.0; 2]) || (o[0] == o[1] && i[0] == i[1] && (o[0] - i[0] - side as f32).abs() < 1e-3))
}

/// The outline of the box `r` with the radii `q` (as in `Shape`), clockwise from its bottom left. `stroke`: with the curves of an edge of a line,
/// not of a box. `back`: the other way round.
fn outline(out: &mut Vec<Seg>, [x0, y0, x1, y1]: [f32; 4], q: &[f32; 8], stroke: bool, back: bool) {
    let from = out.len();
    let corners = [
        [(x0, y0 + q[1]), (x0, y0), (x0 + q[0], y0)],
        [(x1 - q[2], y0), (x1, y0), (x1, y0 + q[3])],
        [(x1, y1 - q[5]), (x1, y1), (x1 - q[4], y1)],
        [(x0 + q[6], y1), (x0, y1), (x0, y1 - q[7])],
    ];
    let mut at = corners[3][2];
    for c in corners {
        if at != c[0] {
            out.push(Seg::Line(at, c[0]));
        }
        if stroke {
            arc(out, c);
        } else {
            conic(out, c, std::f32::consts::FRAC_1_SQRT_2);
        }
        at = c[2];
    }
    if back {
        out[from..].reverse();
        for s in &mut out[from..] {
            match s {
                Seg::Line(a, b) | Seg::Quad(a, _, b) => std::mem::swap(a, b),
                Seg::Cubic(..) => {}
            }
        }
    }
}

/// A quarter of a circle as `SkPathStroker::conicStroke` makes it: parabolas that touch the circle at their ends, twice as many until the
/// middle of each is within a quarter of a pixel of the circle.
fn arc(out: &mut Vec<Seg>, [from, corner, to]: [Pt; 3]) {
    if from == to {
        return;
    }
    let (cx, cy) = (from.0 + to.0 - corner.0, from.1 + to.1 - corner.1);
    let (u, v) = ((from.0 - cx, from.1 - cy), (to.0 - cx, to.1 - cy));
    let radius = (u.0 + u.1).abs();
    let mut n = 1;
    let mut half = std::f32::consts::FRAC_PI_4;
    while n < 64 && radius * ((half.cos().recip() + half.cos()) / 2.0 - 1.0) > 0.25 {
        n *= 2;
        half /= 2.0;
    }
    let at = |angle: f32, k: f32| {
        let (s, c) = (angle.sin() * k, angle.cos() * k);
        (cx + u.0 * c + v.0 * s, cy + u.1 * c + v.1 * s)
    };
    let mut a = from;
    for i in 0..n {
        let b = if i + 1 == n { to } else { at((2 * i + 2) as f32 * half, 1.0) };
        out.push(Seg::Quad(a, at((2 * i + 1) as f32 * half, half.cos().recip()), b));
        a = b;
    }
}

/// `SkConic::computeQuadPOW2` with the tolerance of the edge builder, and `chopIntoQuadsPOW2`.
fn conic(out: &mut Vec<Seg>, p: [Pt; 3], w: f32) {
    if p[0] == p[2] {
        return;
    }
    let a = w - 1.0;
    let k = a / (4.0 * (2.0 + a));
    let (x, y) = (k * (p[0].0 - 2.0 * p[1].0 + p[2].0), k * (p[0].1 - 2.0 * p[1].1 + p[2].1));
    let mut error = (x * x + y * y).sqrt();
    let mut level = 0;
    while level < 5 && error > 0.25 {
        error *= 0.25;
        level += 1;
    }
    chop(out, p, w, level);
}

fn chop(out: &mut Vec<Seg>, p: [Pt; 3], w: f32, level: u32) {
    if level == 0 {
        return out.push(Seg::Quad(p[0], p[1], p[2]));
    }
    // `SkConic::chop`, with `SK_SUPPORT_LEGACY_CONIC_CHOP` as Chrome builds it.
    let scale = 1.0 / (1.0 + w);
    let half = |a: f32, b: f32, c: f32| {
        let b = w * b;
        ((a + b) * scale, (a + (b + b) + c) * scale * 0.5, (b + c) * scale)
    };
    let (x1, x2, x3) = half(p[0].0, p[1].0, p[2].0);
    let (y1, y2, y3) = half(p[0].1, p[1].1, p[2].1);
    let w = (0.5 + w * 0.5).sqrt();
    chop(out, [p[0], (x1, y1), (x2, y2)], w, level - 1);
    chop(out, [(x2, y2), (x3, y3), p[2]], w, level - 1);
}
