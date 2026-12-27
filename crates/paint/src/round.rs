//! The coverage of a box with round corners, with the numbers that Chrome gets.
//!
//! Chrome makes a path of the box: each corner is a conic, cut in a power of two of parabolas (`SkConic` in Skia), and fills the path
//! with the walk of `analytic.rs`. The same corners at the same whole pixel give the same numbers, so the mask here is of the smallest
//! box that has the corners: the middle row and the middle column stand for all the ones between. The last few masks are kept: a
//! page draws the same button and the same card many times.

use crate::analytic::{self, Dot, Pt, Seg, Whole};
use crate::canvas::{IRect, Shape};
use crate::gradient::Nest;
use crate::hair;
use std::cell::RefCell;
use std::rc::Rc;

/// How many masks are kept, and the largest one in bytes.
const KEPT: usize = 8;
const KEPT_BYTES: usize = 4096;
/// The largest mask that is made: a corner of about 2,000 px.
pub(crate) const MAX: usize = 1 << 22;

/// Where a shape is drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum Onto {
    Page,
    /// The page, through a clip with soft edges (`Canvas::is_soft`).
    Soft,
    /// A clip. Skia makes one in the box of the shape.
    Clip,
}

#[derive(PartialEq, Clone)]
struct Key {
    outer: [f32; 8],
    under: [f32; 4],
    /// The hole of a ring: its box and its corners.
    inner: Option<(IRect, [f32; 8])>,
    w: i32,
    h: i32,
    small: bool,
    soft: bool,
    /// The rows of a ring, 64 at most when its mask has fewer: more change nothing (`Whole::h`).
    rows: usize,
    /// The part of a pixel that the shape is moved by.
    by: (f32, f32),
    /// A ring of 1 px: its lines (`thin`). The place on the page changes some of them by 1/64 px.
    lines: Vec<hair::Line>,
    /// The outline of a shape, and of a hole that does not make it a line of 1 px. The place on the page changes the last bits of its curves.
    segs: Vec<Seg>,
    /// `Whole::gap` of a ring. A line of an outline seldom goes over more columns than this in one row, and rings of other widths can use the mask.
    gap: (i32, i32),
    /// The corners at the left are in another raster tile than those at the right (`halves`): the first column that is.
    split: Option<usize>,
    /// `Whole::ends`: the shape starts where the page starts, or it is a clip.
    ends: (bool, bool),
}

/// The coverage of one shape, or of a ring.
pub struct Round {
    mask: Rc<Vec<u8>>,
    /// For one color: the mask with no pixel of `dots`, and those.
    alone: Alone,
    /// The pixels that the shape touches.
    pub r: IRect,
    w: i32,
    h: i32,
    /// The columns at the left and the rows at the top before the middle ones.
    left: i32,
    top: i32,
}

type Alone = Option<(Rc<Vec<u8>>, Rc<Vec<Corner>>)>;

/// A `Dot` of a corner: its place from the left and the top of the box, or, when it is less than 0, from the right and the bottom.
#[derive(Clone, Copy)]
pub struct Corner {
    pub x: i16,
    pub y: i16,
    pub cov: u8,
    pub pair: bool,
}

thread_local! {
    static MASKS: RefCell<Vec<(Key, Rc<Vec<u8>>, Alone)>> = const { RefCell::new(Vec::new()) };
}

impl Round {
    /// The mask of `s`, or of what is in `s` and not in `hole`. `None`: the corners are too big for a mask.
    #[cfg(test)]
    pub fn new(s: &Shape, hole: Option<&Shape>) -> Option<Round> {
        Round::slid(s, hole, (0.0, 0.0))
    }

    /// `new`, moved by `by` pixels.
    pub fn slid(s: &Shape, hole: Option<&Shape>, by: (f32, f32)) -> Option<Round> {
        Round::placed(s, hole, by, Nest::PAGE, Onto::Page)
    }

    /// `slid`, on a canvas that starts at `nest` on the page.
    pub fn placed(s: &Shape, hole: Option<&Shape>, by: (f32, f32), nest: Nest, into: Onto) -> Option<Round> {
        let soft = into != Onto::Page;
        let r = s.r;
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        if w <= 0 || h <= 0 {
            return None;
        }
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
        // The row and the column in the middle are whole.
        for (end, by) in ends.iter_mut().zip([s.under[3], s.under[0], s.under[1], s.under[2]]) {
            *end = (*end).max(by.ceil() as i32);
        }
        let [mut left, mut top, right, bottom] = ends;
        // A move by a part of a pixel cuts the edges: one more column and row, all of them with their own coverage.
        let part = (by.0 - by.0.floor(), by.1 - by.1.floor());
        let more = (i32::from(part.0 > 0.0), i32::from(part.1 > 0.0));
        let (w, h) = (w + more.0, h + more.1);
        (left, top) = (left + more.0, top + more.1);
        let (mw, mh) = (w.min(left + right + more.0 + 1), h.min(top + bottom + more.1 + 1));
        let (cut_x, cut_y) = (w - mw, h - mh);
        if mw <= 0 || mh <= 0 || mw as usize > analytic::MAX_SIDE || mh as usize > analytic::MAX_SIDE || mw as usize * mh as usize > MAX {
            return None;
        }
        let mut small = !soft && analytic::is_small(w as usize, h as usize);
        let hole = hole.map(|i| (IRect { x0: i.r.x0 - r.x0, y0: i.r.y0 - r.y0, x1: i.r.x1 - r.x0 - cut_x, y1: i.r.y1 - r.y0 - cut_y }, i.rad));
        let lines = match &hole {
            Some((i, q)) if i.x0 == 1 && s.under == [0.0; 4] && is_stroke(&rad, *i, q, (mw - more.0, mh - more.1)) => {
                let at = [r.x0 + nest.x, r.y0 + nest.y, r.x1 + nest.x, r.y1 + nest.y];
                thin(at, &rad, by, (cut_x, cut_y), nest)
            }
            _ => Vec::new(),
        };
        let (iw, ih) = (mw - more.0, mh - more.1);
        let (own, inside) = drawn(s.under, &rad, [part.0, part.1, iw as f32 + part.0, ih as f32 + part.1]);
        let (mut segs, mut points, mut rows) = (Vec::new(), 0, h as usize);
        let (x, y) = (r.x0 + by.0.floor() as i32 + nest.x, r.y0 + by.1.floor() as i32 + nest.y);
        // From the mask to the raster tile that the corner starts in, and does the shape go out of that tile?
        let to = |zero: i32, size: i32, cut: i32, side: f32| {
            let tile = nest.tile(zero + cut + side.floor() as i32);
            ((zero + cut - tile) as f32, zero < tile || zero + size > tile + nest.step + 2)
        };
        let place = |k: usize, c: &[Pt; 3]| {
            let (a, b) = (to(x, w, if k == 1 || k == 2 { cut_x } else { 0 }, c[0].0.min(c[2].0)), to(y, h, if k >= 2 { cut_y } else { 0 }, c[0].1.min(c[2].1)));
            ((a.0, b.0), a.1 || b.1)
        };
        match &hole {
            None if inside != [0.0; 8] || more == (0, 0) => {
                segs.reserve(20);
                outline_at(&mut segs, own, &inside, false, place);
            }
            Some((i, q)) if !is_stroke(&inside, *i, q, (iw, ih)) => {
                outline_at(&mut segs, own, &inside, false, place);
                outline_at(&mut segs, [i.x0 as f32 + part.0, i.y0 as f32 + part.1, i.x1 as f32 + part.0, i.y1 as f32 + part.1], q, false, place);
            }
            Some((i, _)) if i.x0 > 1 && inside != [0.0; 8] => {
                // Skia makes the outline of a line at its place on the page, and then moves it into the raster tile.
                let (px, py, half) = (x as f32 + part.0, y as f32 + part.1, i.x0 as f32 / 2.0);
                let (own, q) = drawn(s.under, &rad, [px, py, px + (w - more.0) as f32, py + (h - more.1) as f32]);
                let mut all = Vec::with_capacity(24);
                sides(&mut all, [own[0] + half, own[1] + half, own[2] - half, own[3] - half], &q.map(|v| (v - half).max(0.0)), half);
                points = analytic::points(&all);
                // A curve can end a bit out of the box, and Skia takes the box of the points.
                let zero = (nest.tile(x) as f32, nest.tile(y) as f32);
                let around = analytic::bounds(all.iter().map(|s| {
                    let mut s = *s;
                    s.each(|p| *p = (p.0 - zero.0, p.1 - zero.1));
                    s
                }));
                if let Some([x0, y0, x1, y1]) = around {
                    rows = (y1 - y0) as usize;
                    small &= analytic::is_small((x1 - x0) as usize, rows);
                }
                let (mid_x, mid_y) = ((x + left) as f32 + 0.5, (y + top) as f32 + 0.5);
                segs.reserve(all.len());
                for s in all {
                    let (a, b) = (s.start(), s.end());
                    let far = |p: Pt| (if p.0 > mid_x { cut_x } else { 0 }, if p.1 > mid_y { cut_y } else { 0 });
                    let near = (a.0.min(b.0), a.1.min(b.1));
                    let ((dx, across), (dy, down)) = (to(x, w, 0, near.0 - x as f32), to(y, h, 0, near.1 - y as f32));
                    // The tile, and what the mask leaves out before the point.
                    let tile = (x as f32 - dx, y as f32 - dy);
                    let local = |p: Pt| (p.0 - tile.0, p.1 - tile.1);
                    match s {
                        Seg::Quad(a, c, b) => {
                            let cut = far(near);
                            settle(&mut segs, [a, c, b].map(local), (dx + cut.0 as f32, dy + cut.1 as f32), across || down);
                        }
                        _ => {
                            let on = |p: Pt| (whole(local(p).0, dx + far(p).0 as f32), whole(local(p).1, dy + far(p).1 as f32));
                            segs.push(Seg::Line(on(a), on(b)));
                        }
                    }
                }
            }
            _ => {}
        }
        let last = nest.tile(x + w - 1);
        let split = (!segs.is_empty() && nest.tile(x) != last).then(|| {
            let first = last + 1 - x;
            if first <= left { first } else { (left + 1).max(first - cut_x) }.min(mw) as usize
        });
        let key = Key { split, outer: rad, under: s.under, inner: hole, w: mw, h: mh, small, soft, rows: if hole.is_some() { rows.min(mh.max(64) as usize) } else { 0 }, by: part, lines, segs, gap: if hole.is_some() { (left, cut_x.min(64)) } else { (0, 0) }, ends: (x == 0 || into == Onto::Clip, into == Onto::Clip) };
        let (mask, alone) = MASKS.with_borrow_mut(|m| {
            if let Some(k) = m.iter().position(|e| e.0 == key) {
                m[..=k].rotate_right(1);
                return (m[0].1.clone(), m[0].2.clone());
            }
            let mut mask = vec![0u8; mw as usize * mh as usize];
            let (mut segs, mut dots) = (Vec::new(), Vec::new());
            let rad = inside;
            match &hole {
                _ if !key.lines.is_empty() => hair::draw_lines(&key.lines, Some(&mut mask), &mut dots, (mw as usize, mh as usize)),
                // Square edges between two pixels.
                None if more != (0, 0) && rad == [0.0; 8] => crate::edges::fill(own, &mut mask, mw as usize),
                Some((i, q)) if more != (0, 0) && rad == [0.0; 8] && *q == [0.0; 8] && [i.y0, iw - i.x1, ih - i.y1] == [i.x0; 3] => {
                    let side = i.x0 as f32;
                    let half = side / 2.0;
                    crate::edges::frame([own[0] + half, own[1] + half, own[2] - half, own[3] - half], (side, side), &mut mask, mw as usize);
                }
                Some((i, q)) if i.x0 == 1 && is_stroke(&rad, *i, q, (iw, ih)) => stroke(&mut segs, own, &rad, (&mut mask, &mut dots), mw as usize),
                _ => {
                    let line = hole.as_ref().is_some_and(|(i, q)| is_stroke(&rad, *i, q, (iw, ih)));
                    let whole = Whole { h: rows, small, convex: hole.is_none(), evenodd: hole.is_some() && !line, points, ends: key.ends, soft, at: (0.0, 0.0), gap: key.gap };
                    if let Some(first) = split { halves(&key.segs, &mut mask, (mw as usize, mh as usize), (left as usize, first), whole, &mut dots) } else { analytic::fill_layers(&key.segs, &mut mask, mw as usize, mh as usize, whole, Some(&mut dots)) }
                }
            }
            let alone = (!dots.is_empty()).then(|| {
                let without = mask.clone();
                dots.iter().for_each(|d| mask[d.at] = analytic::layered(mask[d.at], d.cov));
                let place = |k: usize, first: i32, all: i32| if k as i32 > first { k as i32 - all } else { k as i32 } as i16;
                let corners = dots.iter().map(|d| Corner { x: place(d.at % mw as usize, left, mw), y: place(d.at / mw as usize, top, mh), cov: d.cov, pair: d.pair }).collect();
                (Rc::new(without), Rc::new(corners))
            });
            let mask = Rc::new(mask);
            if mask.len() <= KEPT_BYTES {
                m.truncate(KEPT - 1);
                m.insert(0, (key, mask.clone(), alone.clone()));
            }
            (mask, alone)
        });
        Some(Round { mask, alone, r: reach(r, by), w: mw, h: mh, left, top })
    }

    /// Leave out the pixels that Skia draws alone in one color, and give them.
    pub fn alone(&mut self) -> Option<Rc<Vec<Corner>>> {
        let (mask, corners) = self.alone.take()?;
        self.mask = mask;
        Some(corners)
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

/// The pixels that the box `r` touches after a move by `by` pixels.
pub(crate) fn reach(r: IRect, (x, y): (f32, f32)) -> IRect {
    IRect { x0: r.x0 + x.floor() as i32, y0: r.y0 + y.floor() as i32, x1: r.x1 + x.ceil() as i32, y1: r.y1 + y.ceil() as i32 }
}

/// The mask of a line of 1 px on a circle that is `d` wide, and its side: 1 px more than the circle on each side.
pub fn circle(d: i32) -> (Vec<u8>, usize) {
    let side = d.clamp(1, 1000) + 2;
    let r = d as f32 / 2.0;
    let mut segs = Vec::new();
    let mut mask = vec![0u8; (side * side) as usize];
    let side = side as usize;
    let mut dots = Vec::new();
    stroke(&mut segs, [0.5, 0.5, side as f32 - 0.5, side as f32 - 0.5], &[r + 0.5; 8], (&mut mask, &mut dots), side);
    dots.iter().for_each(|d| mask[d.at] = analytic::layered(mask[d.at], d.cov));
    (mask, side)
}

/// The place in a mask of `n` for `v` between `a` and `b`, with the middle one at `mid`.
#[inline]
fn place(v: i32, a: i32, b: i32, mid: i32, n: i32) -> i32 {
    let k = v - a;
    if k <= mid { k } else { (n - (b - v)).max(mid) }
}

/// Does Chrome draw the ring between the box of `w` by `h` with the radii `o` and the box `r` with the radii `i` as a line of one width
/// (`IsSimpleDRRect` in Blink)? All sides are as wide, and each corner is a part of a circle, or square. A ring with only square corners has whole
/// pixels both ways, and the outline is less work.
pub(crate) fn is_stroke(o: &[f32; 8], r: IRect, i: &[f32; 8], (w, h): (i32, i32)) -> bool {
    let side = r.x0;
    [r.y0, w - r.x1, h - r.y1] == [side; 3]
        && *o != [0.0; 8]
        && o.chunks_exact(2).zip(i.chunks_exact(2)).all(|(o, i)| (o == [0.0; 2] && i == [0.0; 2]) || (o[0] == o[1] && i[0] == i[1] && (o[0] - i[0] - side as f32).abs() < 1e-3))
}

/// The lines of a ring of 1 px, for a mask that leaves out `cut` columns and rows: the outer edge is `r` on the page, with the radii `q`, and it is
/// moved by `by`. Chrome works out each corner with the numbers of its raster tile, which changes some points by 1/64 px, and cuts it at the
/// edge of the tile.
fn thin(r: [i32; 4], q: &[f32; 8], by: (f32, f32), cut: (i32, i32), nest: Nest) -> Vec<hair::Line> {
    let own = [r[0] as f32 + 0.5, r[1] as f32 + 0.5, r[2] as f32 - 0.5, r[3] as f32 - 0.5];
    let (x0, y0) = (r[0] + by.0.floor() as i32, r[1] + by.1.floor() as i32);
    let mut out = Vec::with_capacity(40);
    let mut segs = Vec::new();
    // The ends of each corner in the mask, in 1/64 px.
    let mut ends = [[(0, 0); 2]; 4];
    // Where the lines of each corner start in `out`.
    let mut starts = [0; 4];
    for (k, c) in corners(own, &q.map(|v| (v - 0.5).max(0.0))).into_iter().enumerate() {
        starts[k] = out.len();
        // Where the mask starts, for this corner.
        let zero = (x0 + if k == 1 || k == 2 { cut.0 } else { 0 }, y0 + if k >= 2 { cut.1 } else { 0 });
        let side = |f: fn(Pt) -> f32, by: f32| {
            let (a, b) = (f(c[0]) + by, f(c[2]) + by);
            (a.min(b).floor() as i32 - 1, a.max(b).ceil() as i32 + 1)
        };
        let (xs, ys) = (side(|p| p.0, by.0), side(|p| p.1, by.1));
        let (tx, ty) = (nest.tile(xs.0), nest.tile(ys.0));
        let local = |p: Pt, t: (i32, i32)| (p.0 + (by.0 - t.0 as f32), p.1 + (by.1 - t.1 as f32));
        ends[k] = [c[0], c[2]].map(|p| {
            let p = local(p, (tx, ty));
            ((p.0 * 64.0) as i32 + (tx - zero.0) * 64, (p.1 * 64.0) as i32 + (ty - zero.1) * 64)
        });
        if c[0] == c[2] {
            continue;
        }
        for ty in (ty..ys.1).step_by(nest.step as usize).take_while(|t| *t + 1 < ys.1) {
            for tx in (tx..xs.1).step_by(nest.step as usize).take_while(|t| *t + 1 < xs.1) {
                segs.clear();
                conic(&mut segs, c.map(|p| local(p, (tx, ty))), std::f32::consts::FRAC_1_SQRT_2);
                // The page starts at 0, but what a script moved can be left of it or above it.
                let low = |t: i32, v: i32| if t == 0 && v < -1 { i32::MIN } else { 0 };
                let clip = IRect { x0: low(tx, xs.0), y0: low(ty, ys.0), x1: nest.step + 2, y1: nest.step + 2 };
                let first = |t: i32, zero: i32| if t == 0 { i32::MIN } else { t + 1 - zero };
                let shown = IRect { x0: first(tx, zero.0), y0: first(ty, zero.1), x1: tx + nest.step + 1 - zero.0, y1: ty + nest.step + 1 - zero.1 };
                hair::lines(&segs, Some(clip), (zero.0 - tx, zero.1 - ty), shown, &mut out);
            }
        }
    }
    // Skia draws each straight line before the corner that it goes to.
    for k in (0..4).rev() {
        let (a, b) = (ends[(k + 3) % 4][1], ends[k][0]);
        if a != b {
            out.insert(starts[k], hair::Line { a, b, clip: None, shown: hair::ALL });
        }
    }
    out
}

/// The box and the radii that are drawn of the box `r` with the radii `q`: `Shape::under`.
pub(crate) fn drawn([t, r, b, l]: [f32; 4], q: &[f32; 8], [x0, y0, x1, y1]: [f32; 4]) -> ([f32; 4], [f32; 8]) {
    let by = [l, t, r, t, r, b, l, b];
    ([x0 + l, y0 + t, x1 - r, y1 - b], std::array::from_fn(|k| (q[k] - by[k]).max(0.0)))
}

/// Does the edge of a raster tile cut a corner of `s`, moved by `by`? Its mask is then not the same at another place: `Canvas::fill_shape` draws each tile.
pub(crate) fn is_cut(s: &Shape, by: (f32, f32), nest: Nest) -> bool {
    let (r, q) = (reach(s.r, by), s.rad.map(|v| v.ceil() as i32));
    let cut = |a: i32, b: i32| a < b && nest.tile(a) != nest.tile(b - 1);
    cut(r.x0 + nest.x, r.x0 + nest.x + q[0].max(q[6])) || cut(r.x1 + nest.x - q[2].max(q[4]), r.x1 + nest.x) || cut(r.y0 + nest.y, r.y0 + nest.y + q[1].max(q[3])) || cut(r.y1 + nest.y - q[5].max(q[7]), r.y1 + nest.y)
}

/// The width of the line that Chrome draws for what is in `s` and not in `hole`. `None`: it fills it.
pub(crate) fn line_width(s: &Shape, hole: &Shape) -> Option<f32> {
    let (r, i) = (s.r, hole.r);
    let own = IRect { x0: i.x0 - r.x0, y0: i.y0 - r.y0, x1: i.x1 - r.x0, y1: i.y1 - r.y0 };
    is_stroke(&s.rad, own, &hole.rad, (r.x1 - r.x0, r.y1 - r.y0)).then_some(own.x0 as f32)
}

/// The outline of what is in `s` and not in `hole`, moved by `by`, for a canvas that starts at `nest` on the page. The answer is its
/// `analytic::points`. Skia makes the outline of a line at its place on the page, and then moves it.
pub(crate) fn placed_ring(out: &mut Vec<Seg>, s: &Shape, hole: &Shape, at: Pt, by: (i32, i32), nest: Nest) -> usize {
    let moved = (at.0 + by.0 as f32, at.1 + by.1 as f32);
    let Some(width) = line_width(s, hole) else {
        return placed_outline(out, s, moved) + placed_outline(out, hole, moved);
    };
    let (r, half) = (s.r, width / 2.0);
    let page = (at.0 + nest.x as f32, at.1 + nest.y as f32);
    let r = [r.x0 as f32 + page.0 + half, r.y0 as f32 + page.1 + half, r.x1 as f32 + page.0 - half, r.y1 as f32 + page.1 - half];
    let first = out.len();
    sides(out, r, &s.rad.map(|v| (v - half).max(0.0)), half);
    let points = analytic::points(&out[first..]);
    let back = ((nest.x - by.0) as f32, (nest.y - by.1) as f32);
    out[first..].iter_mut().for_each(|s| s.each(|p| *p = (p.0 - back.0, p.1 - back.1)));
    points
}

/// The outline of `s`, moved by `by`. The answer is its `analytic::points`: Skia has the four corners as conics, with the lines between them.
pub(crate) fn placed_outline(out: &mut Vec<Seg>, s: &Shape, by: (f32, f32)) -> usize {
    let r = s.r;
    let (r, q) = drawn(s.under, &s.rad, [r.x0 as f32 + by.0, r.y0 as f32 + by.1, r.x1 as f32 + by.0, r.y1 as f32 + by.1]);
    outline(out, r, &q, false);
    let round = q[0] + q[2] >= r[2] - r[0] && q[1] + q[7] >= r[3] - r[1];
    if round { 9 } else { 13 }
}

/// The corners of the box `r` with the radii `q` (as in `Shape`), clockwise from the top left: where the curve starts, the corner, where it ends.
fn corners([x0, y0, x1, y1]: [f32; 4], q: &[f32; 8]) -> [[Pt; 3]; 4] {
    [
        [(x0, y0 + q[1]), (x0, y0), (x0 + q[0], y0)],
        [(x1 - q[2], y0), (x1, y0), (x1, y0 + q[3])],
        [(x1, y1 - q[5]), (x1, y1), (x1 - q[4], y1)],
        [(x0 + q[6], y1), (x0, y1), (x0, y1 - q[7])],
    ]
}

/// The outline of a box, clockwise from its bottom left. `back`: the other way round.
pub(crate) fn outline(out: &mut Vec<Seg>, r: [f32; 4], q: &[f32; 8], back: bool) {
    outline_at(out, r, q, back, |_, _| ((0.0, 0.0), false));
}

/// `outline`, with each corner worked out `place.0` away: the size of the numbers decides their last bits. `place.1`: the shape goes out of its raster
/// tile, and Skia then also ends each curve where it turns around in x (`clipper.rs`).
fn outline_at(out: &mut Vec<Seg>, r: [f32; 4], q: &[f32; 8], back: bool, place: impl Fn(usize, &[Pt; 3]) -> (Pt, bool)) {
    let from = out.len();
    let corners = corners(r, q);
    let mut at = corners[3][2];
    for (k, c) in corners.into_iter().enumerate() {
        if at != c[0] {
            out.push(Seg::Line(at, c[0]));
        }
        let (first, (by, crosses)) = (out.len(), place(k, &c));
        conic(out, c.map(|p| (p.0 + by.0, p.1 + by.1)), std::f32::consts::FRAC_1_SQRT_2);
        if by != (0.0, 0.0) || crosses {
            for s in out.split_off(first) {
                let Seg::Quad(a, b, c) = s else { continue };
                settle(out, [a, b, c], by, crosses);
            }
        }
        at = c[2];
    }
    if back {
        turn(&mut out[from..]);
    }
}

/// A coordinate as `fill_layers` cuts it, moved back by `by`.
fn whole(v: f32, by: f32) -> f32 {
    analytic::dot8(v) as f32 / 256.0 - by
}

/// Do what `fill_layers` does first with a curve, and move it back by `by`: that depends on the size of the numbers too. `crosses`: see `outline_at`.
fn settle(out: &mut Vec<Seg>, p: [Pt; 3], by: Pt, crosses: bool) {
    let mut add = |p: [Pt; 3]| {
        let [a, b, c] = p.map(|p| (whole(p.0, by.0), whole(p.1, by.1)));
        out.push(Seg::Quad(a, b, c));
    };
    if !crosses {
        return analytic::monotonic(p, add);
    }
    let turn = |(x, y): Pt| (y, x);
    analytic::monotonic(p, |p| analytic::monotonic(p.map(turn), |p| add(p.map(turn))));
}

fn turn(segs: &mut [Seg]) {
    segs.reverse();
    for s in segs {
        match s {
            Seg::Line(a, b) | Seg::Quad(a, _, b) => std::mem::swap(a, b),
            Seg::Cubic(..) | Seg::Conic(..) => {}
        }
    }
}

/// Fill `mask` as the raster tiles at both ends of the shape do. Skia knows only the edges in its tile: the others are straight there, and do not cut
/// the rows of the ones that it draws. The corners at the left end at the column `mid`, and `from` is the first column of the right tile.
fn halves(segs: &[Seg], mask: &mut [u8], (w, h): (usize, usize), (mid, from): (usize, usize), whole: Whole, dots: &mut Vec<Dot>) {
    // The corners at both ends can meet at `mid`.
    let edge = mid as f32 + 1.0 / 64.0;
    let mut part = vec![0u8; mask.len()];
    for right in [false, true] {
        let x = if right { 0.0 } else { w as f32 };
        let mut out: Vec<Seg> = Vec::with_capacity(segs.len());
        for s in segs {
            let (a, b) = (s.start(), s.end());
            if (a.0.max(b.0) > edge) == right {
                out.push(*s);
            } else if a.1 != b.1 {
                match out.last_mut() {
                    Some(Seg::Line(c, d)) if (c.0, d.0) == (x, x) && d.1 == a.1 && (c.1 < d.1) == (a.1 < b.1) => d.1 = b.1,
                    _ => out.push(Seg::Line((x, a.1), (x, b.1))),
                }
            }
        }
        let first = dots.len();
        part.fill(0);
        analytic::fill_layers(&out, &mut part, w, h, Whole { ..whole }, Some(dots));
        let mine = |at: usize| (at % w >= from) == right;
        let mut k = 0;
        dots.retain(|d| {
            k += 1;
            k <= first || mine(d.at)
        });
        let cols = if right { from..w } else { 0..from };
        for (to, own) in mask.chunks_exact_mut(w).zip(part.chunks_exact(w)) {
            to[cols.clone()].copy_from_slice(&own[cols.clone()]);
        }
    }
}

/// Fill `mask` with a line that is 1 px wide, inside the box `r` with the radii `q`.
fn stroke(segs: &mut Vec<Seg>, [x0, y0, x1, y1]: [f32; 4], q: &[f32; 8], (mask, dots): (&mut [u8], &mut Vec<Dot>), w: usize) {
    outline(segs, [x0 + 0.5, y0 + 0.5, x1 - 0.5, y1 - 0.5], &q.map(|v| (v - 0.5).max(0.0)), false);
    let h = mask.len() / w;
    crate::hair::draw(segs, Some(mask), dots, None, (0, 0), (w, h));
}

/// The two outlines of a line along the box `r` with the radii `q`, `radius` on each side of it.
fn sides(segs: &mut Vec<Seg>, r: [f32; 4], q: &[f32; 8], radius: f32) {
    let corners = corners(r, q);
    for side in [radius, -radius] {
        let first = segs.len();
        // The point of the line beside `p`, where the middle of the line goes in the direction of `to`.
        let beside = |p: Pt, to: Pt| (p.0 + (to.1 - p.1).signum() * side * ((to.1 != p.1) as i32 as f32), p.1 - (to.0 - p.0).signum() * side * ((to.0 != p.0) as i32 as f32));
        let mut start = None;
        let mut at = corners[3][2];
        let mut pen = (0.0, 0.0);
        for c in corners {
            if at != c[0] {
                let (mut a, mut b) = (beside(at, c[0]), beside(c[0], (2.0 * c[0].0 - at.0, 2.0 * c[0].1 - at.1)));
                // A square corner has a miter: the two edges go on until they meet.
                let (dx, dy) = ((c[0].0 - at.0).signum() * side * ((at.0 != c[0].0) as i32 as f32), (c[0].1 - at.1).signum() * side * ((at.1 != c[0].1) as i32 as f32));
                if start.is_none() && corners[3][0] == corners[3][2] {
                    a = (a.0 - dx, a.1 - dy);
                }
                if c[0] == c[2] {
                    b = (b.0 + dx, b.1 + dy);
                }
                segs.push(Seg::Line(if start.is_some() { pen } else { a }, b));
                start.get_or_insert(a);
                pen = b;
            }
            if c[0] != c[2] {
                if start.is_none() {
                    pen = beside(c[0], c[1]);
                    start = Some(pen);
                }
                let arc = Arc { p: c, side };
                arc.cut(segs, &mut pen, arc.beside(0.0), arc.beside(1.0), 0);
            }
            at = c[2];
        }
        if let Some(s) = start.filter(|&s| s != pen) {
            segs.push(Seg::Line(pen, s));
        }
        if side < 0.0 {
            turn(&mut segs[first..]);
        }
    }
}

/// A quarter of a circle in the middle of a line, and one edge of that line, `side` beside it. The numbers are those of `SkPathStroker::conicStroke`:
/// a curve can get twice the lines in `analytic.rs` for a last bit, so the way to them is the same too.
struct Arc {
    p: [Pt; 3],
    side: f32,
}

/// A point of the edge, and the direction there, as long as `side`.
#[derive(Clone, Copy)]
struct End {
    t: f32,
    at: Pt,
    /// The point in the middle of the line.
    mid: Pt,
    dir: Pt,
}

impl Arc {
    /// `conicPerpRay`.
    fn beside(&self, t: f32) -> End {
        const W: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let one = |a: f32, b: f32, c: f32| {
            let bw = b * W;
            let (n2, n1) = (c - (bw + bw) + a, 2.0 * (bw - a));
            let d1 = 2.0 * (W - 1.0);
            let at = ((n2 * t + n1) * t + a) / ((-d1 * t + d1) * t + 1.0);
            let (ca, ba) = (c - a, b - a);
            let k = W * ba;
            let (a2, a1) = (W * ca - ca, ca - k - k);
            (at, (a2 * t + a1) * t + k)
        };
        let [a, b, c] = self.p;
        let ((x, dx), (y, dy)) = (one(a.0, b.0, c.0), one(a.1, b.1, c.1));
        let radius = self.side.abs();
        let k = radius as f64 / (dx as f64 * dx as f64 + dy as f64 * dy as f64).sqrt();
        let dir = ((dx as f64 * k) as f32, (dy as f64 * k) as f32);
        let flip = self.side.signum();
        End { t, at: (x + flip * dir.1, y - flip * dir.0), mid: (x, y), dir }
    }

    /// Where the line across the edge at `t` meets the parabola `q`, when it does so once: the place on the parabola, and the point.
    fn cross(End { at: on, mid: from, .. }: End, q: [Pt; 3]) -> Option<(f32, Pt)> {
        let v = (from.0 - on.0, from.1 - on.1);
        let [c, b, a] = q.map(|p| v.0 * (p.1 - on.1) - v.1 * (p.0 - on.0));
        let (a, b) = (a + (c - 2.0 * b), 2.0 * (b - c));
        let d = (b as f64 * b as f64 - 4.0 * a as f64 * c as f64).sqrt() as f32;
        let k = if b < 0.0 { -(b - d) / 2.0 } else { -(b + d) / 2.0 };
        let mut all = [(k, a), (c, k)].into_iter().map(|(n, d)| n / d).filter(|t| *t > 0.0 && *t < 1.0);
        let (at, more) = (all.next()?, all.next());
        let one = |a: f32, b: f32, c: f32| ((c - 2.0 * b + a) * at + 2.0 * (b - a)) * at + a;
        (more.is_none() || more == Some(at)).then(|| (at, (one(q[0].0, q[1].0, q[2].0), one(q[0].1, q[1].1, q[2].1))))
    }

    /// Add the parabolas between `a` and `b`: one when it is close enough to the edge, else those of the two halves.
    fn cut(&self, out: &mut Vec<Seg>, pen: &mut Pt, a: End, b: End, depth: u32) {
        let t = (a.t + b.t) * 0.5;
        let mid = self.beside(t);
        let cross = |a: Pt, b: Pt| a.0 * b.1 - a.1 * b.0;
        let ab = (a.at.0 - b.at.0, a.at.1 - b.at.1);
        let (denom, na, nb) = (cross(a.dir, b.dir), cross(b.dir, ab), cross(a.dir, ab));
        let k = na / denom;
        let c = (a.at.0 + a.dir.0 * k, a.at.1 + a.dir.1 * k);
        let one = |a: f32, b: f32, c: f32| ((c - 2.0 * b + a) * 0.5 + 2.0 * (b - a)) * 0.5 + a;
        let q = (one(a.at.0, c.0, b.at.0), one(a.at.1, c.1, b.at.1));
        let near = |q: Pt, limit: f32| (mid.at.0 - q.0).powi(2) + (mid.at.1 - q.1).powi(2) <= limit * limit;
        let near = near(q, 0.25) || Arc::cross(mid, [a.at, c, b.at]).is_some_and(|(at, q)| near(q, 0.25 * (1.0 - (at - 0.5).abs() * 2.0)));
        if depth < 8 && denom != 0.0 && ((na >= 0.0) == (nb >= 0.0) || !near || sharp([a.at, c, b.at])) {
            self.cut(out, pen, a, mid, depth + 1);
            return self.cut(out, pen, mid, b, depth + 1);
        }
        out.push(if depth < 8 && denom != 0.0 { Seg::Quad(*pen, c, b.at) } else { Seg::Line(*pen, b.at) });
        *pen = b.at;
    }
}

/// `sharp_angle`: is the angle at the middle point under 90 degrees?
fn sharp(p: [Pt; 3]) -> bool {
    let mut small = (p[1].0 - p[0].0, p[1].1 - p[0].1);
    let mut large = (p[1].0 - p[2].0, p[1].1 - p[2].1);
    let len = |v: Pt| v.0 * v.0 + v.1 * v.1;
    if len(small) > len(large) {
        std::mem::swap(&mut small, &mut large);
    }
    let k = len(large) as f64 / (small.0 as f64 * small.0 as f64 + small.1 as f64 * small.1 as f64).sqrt();
    (small.0 as f64 * k) as f32 * large.0 + (small.1 as f64 * k) as f32 * large.1 > 0.0
}

/// `SkConic::computeQuadPOW2` with the tolerance of the edge builder, and `chopIntoQuadsPOW2`.
pub fn conic(out: &mut Vec<Seg>, p: [Pt; 3], w: f32) {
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
    let (mut y1, mut y2, mut y3) = half(p[0].1, p[1].1, p[2].1);
    // `subdivide` keeps the order of the heights, not that of the columns.
    let (start, end) = (p[0].1, p[2].1);
    let between = |a: f32, b: f32, c: f32| (a - b) * (c - b) <= 0.0;
    if between(start, p[1].1, end) {
        if !between(start, y2, end) {
            y2 = if (y2 - start).abs() < (y2 - end).abs() { start } else { end };
        }
        if !between(start, y1, y2) {
            y1 = start;
        }
        if !between(y2, y3, end) {
            y3 = end;
        }
    }
    let w = (0.5 + w * 0.5).sqrt();
    chop(out, [p[0], (x1, y1), (x2, y2)], w, level - 1);
    chop(out, [(x2, y2), (x3, y3), p[2]], w, level - 1);
}
