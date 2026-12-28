//! The pixel buffer. `decisions.md` ("Platforms") says paint draws into a plain `Vec<u32>`, so a window port only has to
//! show the buffer. One pixel is `0xAARRGGBB`: the order that Wayland shared memory (`ARGB8888`) and Win32 expect on a
//! little-endian machine. Every pixel of a canvas is opaque: the page starts on a solid color.
//!
//! No part here allocates for each pixel, each rectangle or each glyph. A rectangle is a `fill` of whole rows of the
//! buffer, and a glyph is a loop over its mask.

use crate::analytic::{self, Dot, MAX_SIDE, Pt, Seg, Whole, is_small};
use crate::gradient::Nest;
use crate::resize;
use crate::round::{Onto, Round, reach};
use crate::svg::How;

/// A rectangle of whole pixels. `x1` and `y1` are the first pixel past the edge, so the width is `x1 - x0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl IRect {
    pub fn intersect(self, o: IRect) -> IRect {
        IRect { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }

    /// The number of pixels. The box is not empty.
    pub fn area(self) -> usize {
        (self.x1 - self.x0) as usize * (self.y1 - self.y0) as usize
    }

    pub fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

/// A rectangle with round corners: the box `r` and the radius of each corner, `[tl.x, tl.y, tr.x, tr.y, br.x, br.y, bl.x,
/// bl.y]`. A corner is a quarter of an ellipse. The radii must fit: no two on one side add up to more than the side
/// (`Shape::new` does that, as CSS Backgrounds 3, 5.5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub r: IRect,
    pub rad: [f32; 8],
    /// How far the edges are inside of `r`: the top, the right, the bottom, the left. Only a background under an opaque border has some, and the
    /// border hides its straight edges.
    pub under: [f32; 4],
}

impl Shape {
    /// A shape with the radii cut so that they fit in `r`.
    pub fn new(r: IRect, mut rad: [f32; 8]) -> Shape {
        let (w, h) = ((r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32);
        // The side of each pair: (the two radii on the top, along x), the right (along y), the bottom, the left.
        let sums = [(0, 2, w), (3, 5, h), (6, 4, w), (1, 7, h)];
        // In f64, with an infinite radius cut to f32::MAX: two radii of f32::MAX (`rounded-full`) add up to a finite sum.
        let big = rad.map(|v| v.min(f32::MAX) as f64);
        let mut f = 1.0f64;
        for (a, b, side) in sums {
            let sum = big[a] + big[b];
            if sum > side as f64 {
                f = f.min(side as f64 / sum);
            }
        }
        if f < 1.0 {
            rad = big.map(|v| (v * f) as f32);
        }
        Shape { r, rad, under: [0.0; 4] }
    }

    pub fn is_square(&self) -> bool {
        self.rad.iter().all(|&v| v <= 0.0)
    }

    /// The shape inside the borders `t`, `r`, `b`, `l`: the box shrinks, and a radius loses the width of the border next to it.
    pub fn inset(&self, t: i32, r: i32, b: i32, l: i32) -> Shape {
        let q = &self.rad;
        let (lw, rw, tw, bw) = (l as f32, r as f32, t as f32, b as f32);
        let rad = [(q[0] - lw).max(0.0), (q[1] - tw).max(0.0), (q[2] - rw).max(0.0), (q[3] - tw).max(0.0), (q[4] - rw).max(0.0), (q[5] - bw).max(0.0), (q[6] - lw).max(0.0), (q[7] - bw).max(0.0)];
        Shape { r: IRect { x0: self.r.x0 + l, y0: self.r.y0 + t, x1: self.r.x1 - r, y1: self.r.y1 - b }, rad, under: [0.0; 4] }
    }

    /// A box with no round corners.
    pub fn square(r: IRect) -> Shape {
        Shape { r, rad: [0.0; 8], under: [0.0; 4] }
    }

    /// The parts of `r` where the coverage can be less than 1: a box at each corner. They have no pixel in common.
    pub fn corners(&self, r: IRect) -> impl Iterator<Item = IRect> + use<> {
        let q = &self.rad;
        let up = |a: f32, b: f32| a.max(b).ceil() as i32;
        let (x0, y0) = (self.r.x0 + up(q[0], q[6]), self.r.y0 + up(q[1], q[3]));
        let (x1, y1) = ((self.r.x1 - up(q[2], q[4])).max(x0), (self.r.y1 - up(q[5], q[7])).max(y0));
        let b = self.r;
        [IRect { x1: x0, y1: y0, ..b }, IRect { x0: x1, y1: y0, ..b }, IRect { x1: x0, y0: y1, ..b }, IRect { x0: x1, y0: y1, ..b }].into_iter().map(move |c| c.intersect(r)).filter(|c| !c.is_empty())
    }

    /// How much of the pixel `(x, y)` is inside, 0 to 1. The edge of a corner is anti-aliased with the distance of the
    /// pixel center to the curve (exact for a circle, close for an ellipse).
    pub(crate) fn cov(&self, x: i32, y: i32) -> f32 {
        let r = self.r;
        if x < r.x0 || x >= r.x1 || y < r.y0 || y >= r.y1 {
            return 0.0;
        }
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        // (rx, ry, corner x, corner y, direction x, direction y)
        let q = &self.rad;
        let corners = [
            (q[0], q[1], r.x0 as f32 + q[0], r.y0 as f32 + q[1], -1.0, -1.0),
            (q[2], q[3], r.x1 as f32 - q[2], r.y0 as f32 + q[3], 1.0, -1.0),
            (q[4], q[5], r.x1 as f32 - q[4], r.y1 as f32 - q[5], 1.0, 1.0),
            (q[6], q[7], r.x0 as f32 + q[6], r.y1 as f32 - q[7], -1.0, 1.0),
        ];
        for (rx, ry, cx, cy, sx, sy) in corners {
            let (dx, dy) = ((px - cx) * sx, (py - cy) * sy);
            if rx > 0.0 && ry > 0.0 && dx > 0.0 && dy > 0.0 {
                let n = (dx / rx).hypot(dy / ry);
                return ((1.0 - n) * rx.min(ry) + 0.5).clamp(0.0, 1.0);
            }
        }
        1.0
    }

    /// The pixels left and right of row `y` where the coverage may be less than 1: the corner boxes that the row is in.
    pub(crate) fn zone(&self, y: i32) -> (i32, i32) {
        let (r, q) = (self.r, &self.rad);
        let (top, bottom) = ((y - r.y0) as f32 + 0.5, (r.y1 - y) as f32 - 0.5);
        let l = if top < q[1] { q[0] } else if bottom < q[7] { q[6] } else { 0.0 };
        let rr = if top < q[3] { q[2] } else if bottom < q[5] { q[4] } else { 0.0 };
        (l.ceil() as i32, rr.ceil() as i32)
    }
}

pub struct Canvas<'a> {
    pub width: u32,
    pub height: u32,
    /// `width * height` pixels, row by row from the top.
    pub pixels: Pixels<'a>,
    /// The part of a pixel that a transform moves the shapes by (`Item::PushSlide`).
    pub by: (f32, f32),
    /// Where the items on the canvas now start on the page: not 0 only for the items of a picture (`crate::shapes`). The raster tiles are those of the page.
    pub(crate) nest: Nest,
    /// Where the edges of the clips that are open cut a pixel in part. Skia has another way to fill a small shape in a raster tile with such an edge.
    pub(crate) soft: Vec<IRect>,
    /// How much of each pixel in a box the open clips keep. Only for shapes in a clip: Skia takes it times the coverage of each shape.
    pub(crate) cut: Option<Box<Cut>>,
    /// The clip of the picture whose items are drawn now, also where it goes on past the canvas.
    pub(crate) far: IRect,
}

/// The clips of `Canvas::cut`.
#[derive(Clone, Default)]
pub(crate) struct Cut {
    /// The coverage of a path in a box. Nothing shows out of the box.
    pub path: Option<(IRect, Vec<u8>)>,
    /// The coverage of the round clips in the boxes of their corners.
    pub corners: Vec<(IRect, Vec<u8>)>,
    /// The color of the letters when it is out of sRGB (`wide.rs`).
    pub wide: Option<crate::wide::Pen>,
}

/// The memory of a canvas: its own buffer (a capture, a headless page), or a buffer of the window that paint draws into directly.
pub enum Pixels<'a> {
    Own(Vec<u32>),
    Lent(&'a mut [u32]),
}

impl Pixels<'_> {
    /// The pixels as a buffer of their own (a copy if they are lent).
    pub fn into_vec(self) -> Vec<u32> {
        match self {
            Pixels::Own(v) => v,
            Pixels::Lent(s) => s.to_vec(),
        }
    }
}

impl std::fmt::Debug for Pixels<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl PartialEq for Pixels<'_> {
    fn eq(&self, o: &Self) -> bool {
        **self == **o
    }
}

impl<'b> IntoIterator for &'b Pixels<'_> {
    type Item = &'b u32;
    type IntoIter = std::slice::Iter<'b, u32>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl std::ops::Deref for Pixels<'_> {
    type Target = [u32];
    #[inline]
    fn deref(&self) -> &[u32] {
        match self {
            Pixels::Own(v) => v,
            Pixels::Lent(s) => s,
        }
    }
}

impl std::ops::DerefMut for Pixels<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u32] {
        match self {
            Pixels::Own(v) => v,
            Pixels::Lent(s) => s,
        }
    }
}

/// `x / 255`, rounded, for `x` up to 255 * 255. It is exact: a test checks all the values.
#[inline]
pub(crate) fn div255(x: u32) -> u32 {
    ((x + 128) * 257) >> 16
}

/// `src` over `dst` for one channel, with `a` as the alpha of `src` (1 to 254).
#[inline]
fn mix(src: u32, dst: u32, a: u32) -> u32 {
    div255(src * a + dst * (255 - a))
}

/// `a / 255` of the pixel `color` and the rest of the pixel `d`.
#[inline]
pub fn blend(color: u32, d: u32, a: u32) -> u32 {
    let r = mix(color >> 16 & 255, d >> 16 & 255, a);
    let g = mix(color >> 8 & 255, d >> 8 & 255, a);
    let b = mix(color & 255, d & 255, a);
    mix(color >> 24, d >> 24, a) << 24 | r << 16 | g << 8 | b
}

/// Each channel of `c` times `a / 255`, as Skia rounds it for the pixels of a letter: `(c * a + c) / 256`, cut.
#[inline]
pub(crate) fn part(c: u32, a: u32) -> u32 {
    let a = a + 1;
    ((c & 0xff_00ff) * a >> 8 & 0xff_00ff) | ((c >> 8 & 0xff_00ff) * a & 0xff00_ff00)
}

/// `color` times its alpha, as Skia rounds it.
#[inline]
pub(crate) fn premul(color: u32) -> u32 {
    let a = color >> 24;
    [0, 8, 16].iter().fold(a << 24, |c, &i| c | div255((color >> i & 255) * a) << i)
}

/// `s` (times its alpha) over the pixel `d`, as Skia rounds it.
#[inline(always)]
pub(crate) fn tint_one(s: u32, d: u32) -> u32 {
    s + part(d, 255 - (s >> 24))
}

/// The pixels `src` (each times its alpha) over a row of pixels.
#[inline(always)]
pub(crate) fn lay(row: &mut [u32], src: impl Iterator<Item = u32>) {
    for (d, s) in row.iter_mut().zip(src) {
        *d = tint_one(s, *d);
    }
}

/// `cov` (1 to 255) of `color` (times its alpha) over the pixel `d`.
#[inline(always)]
pub(crate) fn cover(color: u32, d: u32, cov: u32) -> u32 {
    tint_one(part(color, cov), d)
}

/// The color of a `Dot` (`color` times its alpha) over the pixel `d`. Skia has formulas of its own for a pair, but not in black: they round
/// once, for the sum (`SkFastFourByteInterp`, and `SkBlendARGB32` for a color with alpha).
#[inline]
fn dot(color: u32, d: u32, cov: u8, pair: bool) -> u32 {
    let cov = u32::from(cov);
    if !pair || color == 0xff00_0000 {
        return cover(color, d, cov);
    }
    if color >> 24 != 255 {
        return fade(color, d, cov);
    }
    let a = cov + (cov >> 7);
    let b = 256 - a;
    let two = |s: u32, d: u32| (s & 0xff_00ff) * a + (d & 0xff_00ff) * b;
    (two(color, d) >> 8 & 0xff_00ff) | (two(color >> 8, d >> 8) & 0xff00_ff00)
}

/// `k` (0 to 255) of `color` (times its alpha) over the pixel `d`, rounded once for the sum: `SkBlendARGB32`.
#[inline(always)]
fn fade(color: u32, d: u32, k: u32) -> u32 {
    let rest = 0xffff - (color >> 24) * (k + 1);
    let (a, b) = (k + 1, (rest + (rest >> 8)) >> 8);
    let two = |s: u32, d: u32| (s & 0xff_00ff) * a + (d & 0xff_00ff) * b;
    (two(color, d) >> 8 & 0xff_00ff) | (two(color >> 8, d >> 8) & 0xff00_ff00)
}

/// What a round clip cuts, for the rounding of the pixels on its curve.
#[derive(Clone, Copy)]
pub(crate) enum Rim {
    /// Each thing by itself.
    Each,
    /// A layer: its corners start clear. It has the raster tiles of what it is in.
    Layer(Nest),
    /// A picture or a gradient that a transform moved by a part of a pixel.
    Slid,
    /// An `<img>` at this place comes first. A corner that it covers starts clear (`open`): the picture, the curve and the page mix once. The
    /// others are as `Each`.
    Picture(IRect),
}

impl Rim {
    pub fn is_clear(self, corner: IRect) -> bool {
        matches!(self, Rim::Layer(_)) || matches!(self, Rim::Picture(p) if p.intersect(corner) == corner)
    }
}

/// The color `s` of a picture over the pixel `d`, with `cov` (0 to 254) of it, as the raster pipeline of Skia rounds it.
fn slid(s: u32, d: u32, cov: u32) -> u32 {
    if cov == 0 {
        return d;
    }
    let two = |s: u32, d: u32| (s & 0xff_00ff) * (cov + 1) + (d & 0xff_00ff) * (254 - cov) + 0xff_00ff;
    (two(s, d) >> 8 & 0xff_00ff) | (two(s >> 8, d >> 8) & 0xff00_ff00)
}

/// `s` (times its alpha) over a row of pixels.
#[inline]
pub(crate) fn tint(row: &mut [u32], s: u32) {
    if s >> 24 == 255 {
        return row.fill(s);
    }
    for p in row {
        *p = tint_one(s, *p);
    }
}

/// What a gradient covers of each pixel of `r`. `again` is empty, or has a second layer: Skia draws a pixel that two parts of a shape touch twice.
pub struct Cover {
    pub r: IRect,
    pub mask: Vec<u8>,
    pub again: Vec<u8>,
}

impl Cover {
    /// Both layers in one.
    pub(crate) fn all(mut self) -> Vec<u8> {
        self.mask.iter_mut().zip(&self.again).for_each(|(m, &a)| *m = analytic::layered(*m, a));
        self.mask
    }
}

/// The place, the size and the coverage of a part of a shape, its second layers, and the pixels that it may touch.
type Put<'a> = &'a mut dyn FnMut((i32, i32), (usize, usize), &[u8], &[Dot], IRect);

/// The outline of a line that is `half` px wide on each side of the thin line `segs`.
pub(crate) fn along(segs: &[Seg], how: How, half: f32) -> Vec<Seg> {
    let (x, y) = how.start(segs);
    let by = (x as f32, y as f32);
    let mut own = segs[usize::from(how.headed())..].to_vec();
    own.iter_mut().for_each(|g| g.each(|p| *p = (p.0 + by.0, p.1 + by.1)));
    crate::stroke::along(&own, half)
}

/// The coverage of a box or a frame in the box `r`, whose corner is `corner` in the numbers of `segs`.
fn upright(segs: &[Seg], how: How, corner: (f32, f32), wide: (f32, f32), r: IRect) -> Vec<u8> {
    let (w, h) = ((r.x1 - r.x0) as usize, (r.y1 - r.y0) as usize);
    let mut own = segs.to_vec();
    own.iter_mut().for_each(|g| g.each(|p| *p = (p.0 - corner.0, p.1 - corner.1)));
    let mut mask = vec![0; w * h];
    let (a, b) = (own[0].start(), own[0].end());
    let r = [a.0, a.1, b.0, b.1];
    if how == How::Box { crate::edges::fill(r, &mut mask, w) } else { crate::edges::frame(r, wide, &mut mask, w) }
    mask
}

/// `pts` moved by `by`.
fn started(mut pts: Vec<Pt>, by: (f64, f64)) -> Vec<Pt> {
    let by = (by.0 as f32, by.1 as f32);
    pts.iter_mut().for_each(|p| *p = (p.0 + by.0, p.1 + by.1));
    pts
}

/// The coverage of the convex outline `p` in a box of `w` by `h` pixels. `hard`: a pixel is in it or not.
fn half(p: &[Pt], all: [f32; 4], w: usize, h: usize, hard: bool, convex: bool) -> Vec<u8> {
    let mut mask = vec![0; w * h];
    let segs: Vec<Seg> = (0..p.len()).filter(|&k| p[k] != p[(k + 1) % p.len()]).map(|k| Seg::Line(p[k], p[(k + 1) % p.len()])).collect();
    if hard {
        for (y, row) in mask.chunks_mut(w).enumerate() {
            let y = y as f32 + 0.5;
            let mut ends = (f32::MAX, f32::MIN);
            for s in &segs {
                let (a, b) = (s.start(), s.end());
                if (a.1 <= y) != (b.1 <= y) {
                    let x = a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0);
                    ends = (ends.0.min(x), ends.1.max(x));
                }
            }
            // A pixel with its middle on the edge is out at both ends.
            let at = |v: f32| v.clamp(0.0, w as f32) as usize;
            let (a, b) = (at((ends.0 + 0.5).floor()), at((ends.1 - 0.5).ceil()));
            row[a..b.max(a)].fill(255);
        }
        return mask;
    }
    let own = crate::clipper::cut(&segs, all, !convex);
    // Skia does not know that a path it only clips with is convex (`isKnownToBeConvex`).
    analytic::fill_as(&own, &mut mask, w, h, Whole { h, small: false, convex, evenodd: false, points: segs.len(), ends: (true, true), soft: true, at: (0.0, 0.0), gap: (0, 0) });
    mask
}

/// `clip`, which goes on to `far` where the canvas `all` ends.
pub(crate) fn opened(clip: IRect, all: IRect, far: IRect) -> IRect {
    let open = |at: i32, end: i32, far: i32| if at == end { far } else { at };
    IRect { x0: open(clip.x0, all.x0, far.x0), y0: open(clip.y0, all.y0, far.y0), x1: open(clip.x1, all.x1, far.x1), y1: open(clip.y1, all.y1, far.y1) }
}

/// The outline `segs` (`start` is its `How::start`) moved by whole pixels, for `curves`.
fn moved((segs, start): (&[Seg], (f64, f64))) -> impl Fn(&mut Vec<Seg>, (i32, i32)) -> usize {
    move |out, (x, y)| {
        let by = ((start.0 + f64::from(x)) as f32, (start.1 + f64::from(y)) as f32);
        for s in segs {
            let mut s = *s;
            s.each(|p| *p = (p.0 + by.0, p.1 + by.1));
            s.quads(|s| out.push(s));
        }
        analytic::points(segs)
    }
}

/// The coverage of an outline, a fill or a thin line, for each raster tile, for `Canvas::fill_curves`. `outline` gives it, moved by whole pixels, and its `analytic::points`. `all`: the pixels of the canvas.
/// `seen`: only the tiles with a pixel of this box are drawn. A box that is smaller than `clip` changes no pixel in it.
#[allow(clippy::too_many_arguments)]
fn curves(outline: &dyn Fn(&mut Vec<Seg>, (i32, i32)) -> usize, r: IRect, ((tx, ty), nest): ((i32, i32), Nest), how: How, clip: IRect, (seen, all, far, into): (IRect, IRect, IRect, Onto), put: Put<'_>) {
    let (evenodd, convex) = if let How::Fill { evenodd, convex, .. } = how { (evenodd, convex) } else { (false, false) };
    let thin = matches!(how, How::Thin { .. });
    // Where the page starts.
    let (px, py) = (tx - nest.x, ty - nest.y);
    let (w, h) = ((r.x1 - r.x0) as usize, (r.y1 - r.y0) as usize);
    let (soft, edge) = (into != Onto::Page, into == Onto::Clip);
    let small = !soft && is_small(w, h);
    // Is the shape small, and how many rows of the clip `y` does it have? `zero` is where `own` starts. A curve can end a bit out of the box `r`, and
    // Skia takes the box of the points.
    let room = |own: &[Seg], zero: (i32, i32), y: (i32, i32)| match analytic::bounds(own.iter().copied()).filter(|_| !convex && !thin) {
        Some(b) => {
            let (x0, y0) = ((b[0] as i32).min(r.x0 - zero.0), (b[1] as i32).min(r.y0 - zero.1));
            let (x1, y1) = ((b[2] as i32).max(r.x1 - zero.0), (b[3] as i32).max(r.y1 - zero.1));
            (small && is_small((x1 - x0) as usize, (y1 - y0) as usize), (y1.min(y.1) - y0.max(y.0)).max(0) as usize)
        }
        None => (small, (r.y1 - zero.1).min(y.1).saturating_sub((r.y0 - zero.1).max(y.0)).max(0) as usize),
    };
    let vis = r.intersect(clip).intersect(all).intersect(seen);
    let clip = opened(clip, all, far);
    let mut whole = None;
    let mut own: Vec<Seg> = Vec::new();
    let mut row = nest.tile(vis.y0 - py);
    while row + py < vis.y1 {
        let mut col = nest.tile(vis.x0 - px);
        while col + px < vis.x1 {
            let at = |x: i32, y: i32, n: i32| IRect { x0: x + px, y0: y + py, x1: x + n + px, y1: y + n + py };
            // The page starts at 0, but what a script moved can be left of it or above it.
            let (tile, shown) = (at(col, row, nest.step + 2), at(col + 1, row + 1, nest.step));
            let tile = IRect { x0: if vis.x0 < px { i32::MIN } else { tile.x0 }, y0: if vis.y0 < py { i32::MIN } else { tile.y0 }, ..tile }.intersect(clip);
            let shown = IRect { x0: if col == 0 { i32::MIN } else { shown.x0 }, y0: if row == 0 { i32::MIN } else { shown.y0 }, ..shown }.intersect(clip);
            let q = r.intersect(tile);
            // The numbers of the tile, which round as those of Chrome.
            let zero = (col + px, row + py);
            let set = |own: &mut Vec<Seg>| {
                own.clear();
                outline(own, (tx - zero.0, ty - zero.1))
            };
            let start = |q: IRect| ((q.x0 - zero.0) as f32, (q.y0 - zero.1) as f32);
            col += nest.step;
            if q.is_empty() || q.intersect(shown).is_empty() {
                continue;
            }
            if q == r {
                let whole = whole.get_or_insert_with(|| {
                    let points = set(&mut own);
                    let (small, rows) = room(&own, zero, (i32::MIN, i32::MAX));
                    let mut mask = vec![0; w * h];
                    let mut again = Vec::new();
                    if thin {
                        crate::hair::draw(&own, None, &mut again, None, (r.x0 - zero.0, r.y0 - zero.1), (w, h));
                        return (mask, again);
                    }
                    analytic::fill_layers(&own, &mut mask, w, h, Whole { h: rows, small, convex, evenodd, points, ends: (edge || r.x0 == tile.x0, edge || r.x1 == tile.x1), soft, at: start(r), gap: (0, 0) }, Some(&mut again));
                    again.iter_mut().for_each(|d| d.pair &= !soft);
                    (mask, again)
                });
                put((r.x0, r.y0), (w, h), &whole.0, &whole.1, shown);
                continue;
            }
            let side = |v: i32, t: i32| if v == i32::MIN || v == i32::MAX { v as f32 } else { (v - t) as f32 };
            let points = set(&mut own);
            let (qw, qh) = ((q.x1 - q.x0) as usize, (q.y1 - q.y0) as usize);
            let mut mask = vec![0; qw * qh];
            let mut again = Vec::new();
            if thin {
                let cut = |v: i32, t: i32| if v == i32::MIN || v == i32::MAX { v } else { v - t };
                let clip = IRect { x0: cut(tile.x0, zero.0), y0: cut(tile.y0, zero.1), x1: cut(tile.x1, zero.0), y1: cut(tile.y1, zero.1) };
                crate::hair::draw(&own, None, &mut again, Some(clip), (q.x0 - zero.0, q.y0 - zero.1), (qw, qh));
                put((q.x0, q.y0), (qw, qh), &mask, &again, shown);
                continue;
            }
            let sides = [side(tile.x0, zero.0), side(tile.y0, zero.1), side(tile.x1, zero.0), side(tile.y1, zero.1)];
            let (small, rows) = room(&own, zero, (tile.y0.saturating_sub(zero.1), tile.y1.saturating_sub(zero.1)));
            // A small upright rectangle is still one when it is cut (`try_blit_fat_anti_rect`).
            let own = match analytic::as_rect(&own).filter(|_| qw >= 3 && small) {
                Some([x0, y0, x1, y1]) => {
                    let (a, b) = ((x0.max(sides[0]), y0.max(sides[1])), (x1.min(sides[2]), y1.min(sides[3])));
                    let p = [a, (b.0, a.1), b, (a.0, b.1)];
                    (0..4).map(|k| Seg::Line(p[k], p[(k + 1) % 4])).collect()
                }
                None => crate::clipper::cut(&own, sides, !convex),
            };
            analytic::fill_layers(&own, &mut mask, qw, qh, Whole { h: rows, small, convex, evenodd, points, ends: (edge || q.x0 == tile.x0, edge || q.x1 == tile.x1), soft, at: start(q), gap: (0, 0) }, Some(&mut again));
            // Skia draws a shape that is cut at the left or the right through a blitter that knows no pairs (`SkScanClipper`).
            if soft || q.x0 != r.x0 || q.x1 != r.x1 {
                again.iter_mut().for_each(|d| d.pair = false);
            }
            put((q.x0, q.y0), (qw, qh), &mask, &again, shown);
        }
        row += nest.step;
    }
}

impl Canvas<'static> {
    /// A white canvas, the color of a page with no background.
    pub fn new(width: u32, height: u32) -> Canvas<'static> {
        Canvas { width, height, pixels: Pixels::Own(vec![0xffff_ffff; width as usize * height as usize]), by: (0.0, 0.0), nest: Nest::PAGE, soft: Vec::new(), cut: None, far: crate::hair::ALL }
    }

    /// A canvas that owns `pixels` (`width * height` of them).
    pub fn from_vec(width: u32, height: u32, pixels: Vec<u32>) -> Canvas<'static> {
        assert_eq!(pixels.len(), width as usize * height as usize, "a canvas of {width}x{height}");
        Canvas { width, height, pixels: Pixels::Own(pixels), by: (0.0, 0.0), nest: Nest::PAGE, soft: Vec::new(), cut: None, far: crate::hair::ALL }
    }
}

impl<'a> Canvas<'a> {
    /// The pixels `r`, all on the canvas.
    pub(crate) fn copy(&self, r: IRect) -> Vec<u32> {
        let mut out = Vec::with_capacity((r.x1 - r.x0) as usize * (r.y1 - r.y0) as usize);
        self.rows(r).for_each(|row| out.extend_from_slice(row));
        out
    }

    /// `copy`, or the color if there is only one.
    pub(crate) fn under(&self, r: IRect) -> crate::layer::Under {
        let one = crate::layer::Under::Flat(self.pixels[r.y0 as usize * self.width as usize + r.x0 as usize]);
        if self.has(r, &one) { one } else { crate::layer::Under::Pixels(self.copy(r)) }
    }

    /// Are the pixels `r` these ones?
    pub(crate) fn has(&self, r: IRect, under: &crate::layer::Under) -> bool {
        match under {
            crate::layer::Under::Flat(c) => self.rows(r).all(|row| row.iter().fold(0, |d, p| d | p ^ c) == 0),
            crate::layer::Under::Pixels(px) => self.rows(r).zip(px.chunks_exact((r.x1 - r.x0) as usize)).all(|(a, b)| a == b),
        }
    }

    /// The rows of the pixels `r`, all on the canvas.
    pub(crate) fn rows(&self, r: IRect) -> impl Iterator<Item = &[u32]> {
        let w = self.width as usize;
        self.pixels.chunks_exact(w.max(1)).take(r.y1 as usize).skip(r.y0 as usize).map(move |row| &row[r.x0 as usize..r.x1 as usize])
    }

    /// Put `px` on the pixels `r`, all on the canvas.
    pub(crate) fn put(&mut self, r: IRect, px: &[u32]) {
        let (w, n) = (self.width as usize, (r.x1 - r.x0) as usize);
        for (row, from) in self.pixels.chunks_exact_mut(w).skip(r.y0 as usize).zip(px.chunks_exact(n)) {
            row[r.x0 as usize..r.x1 as usize].copy_from_slice(from);
        }
    }

    /// A canvas that draws into `pixels` (`width * height` of them), the buffer of a window: no copy of the frame is made.
    pub fn over(width: u32, height: u32, pixels: &'a mut [u32]) -> Canvas<'a> {
        assert_eq!(pixels.len(), width as usize * height as usize, "a canvas of {width}x{height}");
        Canvas { width, height, pixels: Pixels::Lent(pixels), by: (0.0, 0.0), nest: Nest::PAGE, soft: Vec::new(), cut: None, far: crate::hair::ALL }
    }

    pub fn bounds(&self) -> IRect {
        IRect { x0: 0, y0: 0, x1: self.width as i32, y1: self.height as i32 }
    }

    /// Set the size and fill with `color`. The buffer is kept when the size does not change: no new allocation for a frame.
    pub fn reset(&mut self, width: u32, height: u32, color: u32) {
        match &mut self.pixels {
            Pixels::Own(v) => {
                v.clear();
                v.resize(width as usize * height as usize, color);
            }
            Pixels::Lent(s) => {
                assert_eq!(s.len(), width as usize * height as usize, "a lent canvas keeps its size");
                s.fill(color);
            }
        }
        self.width = width;
        self.height = height;
    }

    pub fn pixel(&self, x: u32, y: u32) -> u32 {
        self.pixels[y as usize * self.width as usize + x as usize]
    }

    /// Fill `r` (already inside the canvas) with `color`. A color with alpha below 255 mixes with what is there.
    pub fn fill(&mut self, r: IRect, color: u32) {
        let a = color >> 24;
        if r.is_empty() || a == 0 {
            return;
        }
        let w = self.width as usize;
        for y in r.y0..r.y1 {
            let row = &mut self.pixels[y as usize * w + r.x0 as usize..y as usize * w + r.x1 as usize];
            if a == 255 {
                row.fill(color);
            } else {
                tint(row, premul(color));
            }
        }
    }

    /// `cov / 255` of `color` over each pixel of `r`.
    pub(crate) fn fill_part(&mut self, r: IRect, color: u32, cov: u8) {
        if r.is_empty() {
            return;
        }
        let (s, w) = (part(premul(color), u32::from(cov)), self.width as usize);
        for y in r.y0..r.y1 {
            tint(&mut self.pixels[y as usize * w..][r.x0 as usize..r.x1 as usize], s);
        }
    }

    /// Mix `color` into one pixel with `cov` (0 to 1) of its alpha.
    #[inline]
    pub(crate) fn plot(&mut self, x: i32, y: i32, color: u32, cov: f32) {
        let k = u32::from(self.kept(x, y, (255.0 * cov + 0.5) as u8));
        if k != 0 {
            let p = &mut self.pixels[y as usize * self.width as usize + x as usize];
            *p = cover(premul(color), *p, k);
        }
    }

    /// Does the edge of a raster tile or of `clip` cut a curve of `s`? Skia knows only the edges that are inside: it cuts a curve at the clip, and what goes out at a side
    /// is straight there. So the mask is not the one of the whole shape.
    pub(crate) fn cuts(&self, s: &Shape, clip: IRect) -> bool {
        let (r, q) = (reach(s.r, self.by), s.rad.map(|v| v.ceil() as i32));
        let c = opened(clip, self.bounds(), self.far);
        let row = |y: i32| r.y0 < y && y < r.y0 + q[1].max(q[3]) || r.y1 - q[5].max(q[7]) < y && y < r.y1;
        !s.is_square() && (r.x0 < c.x0 || r.x1 > c.x1 || row(c.y0) || row(c.y1)) || crate::round::is_cut(s, self.by, self.nest)
    }

    /// Fill a shape with round corners with `color`, inside `clip`. The rows between the corners are plain `fill`s.
    pub fn fill_shape(&mut self, s: &Shape, color: u32, clip: IRect) {
        let vis = reach(s.r, self.by).intersect(clip).intersect(self.bounds());
        if vis.is_empty() || color >> 24 == 0 {
            return;
        }
        if s.is_square() && self.by == (0.0, 0.0) {
            return self.fill(vis, color);
        }
        if self.cuts(s, clip) {
            let at = self.by;
            let outline = |out: &mut Vec<Seg>, by: (i32, i32)| crate::round::placed_outline(out, s, (at.0 + by.0 as f32, at.1 + by.1 as f32));
            return self.fill_curves(&outline, reach(s.r, at), (0, 0), How::Fill { evenodd: false, convex: true, hull: false }, color, clip);
        }
        self.fill_round(s, None, vis, color);
    }

    /// Fill what is in `outer` and not in `inner`: a border with round corners. Only the pixels that can be partly
    /// covered are looked at: the strips of the border and the corners. The rest is a plain fill, or nothing.
    pub fn fill_ring(&mut self, outer: &Shape, inner: &Shape, color: u32, clip: IRect) {
        let vis = reach(outer.r, self.by).intersect(clip).intersect(self.bounds());
        if vis.is_empty() || color >> 24 == 0 {
            return;
        }
        let line = crate::round::line_width(outer, inner);
        if line.is_none_or(|w| w > 1.0) && !inner.r.is_empty() && self.cuts(outer, clip) {
            let (at, nest) = (self.by, self.nest);
            let outline = |out: &mut Vec<Seg>, by: (i32, i32)| crate::round::placed_ring(out, outer, inner, at, by, nest);
            return self.fill_curves(&outline, reach(outer.r, at), (0, 0), How::Fill { evenodd: line.is_none(), convex: false, hull: false }, color, clip);
        }
        self.fill_round(outer, Some(inner), vis, color);
    }

    /// Fill `outer`, with `inner` clipped out: a `box-shadow` with no blur. Chrome multiplies the two coverages here, and draws a border as a line.
    /// `inner` may go out of `outer` (`box-shadow: inset 0 -1px`). For an `inset` shadow Chrome does it the other way: `outer` is the clip, and a square
    /// with the hole `inner` is drawn in it.
    #[inline(never)]
    pub fn fill_beside(&mut self, outer: &Shape, inner: &Shape, color: u32, inset: bool, clip: IRect) {
        let vis = reach(outer.r, self.by).intersect(clip).intersect(self.bounds());
        if vis.is_empty() || color >> 24 == 0 {
            return;
        }
        // The part in both boxes.
        let hole = inner.r.intersect(outer.r);
        if hole.is_empty() {
            return self.fill_shape(outer, color, vis);
        }
        if outer.is_square() && inner.is_square() && self.by == (0.0, 0.0) {
            let (o, i) = (outer.r, hole);
            for r in [IRect { y1: i.y0, ..o }, IRect { y0: i.y1, ..o }, IRect { x1: i.x0, y0: i.y0, y1: i.y1, ..o }, IRect { x0: i.x1, y0: i.y0, y1: i.y1, ..o }] {
                self.fill(r.intersect(vis), color);
            }
            return;
        }
        // The clip has soft edges, so Skia fills the square through the buffer of a row.
        let square = inset;
        let onto = if inset { Onto::Clip } else { Onto::Soft };
        // The box around the hole goes on past the hole and `outer`.
        let around = IRect { x0: outer.r.x0.min(inner.r.x0) - 1, y0: outer.r.y0.min(inner.r.y0) - 1, x1: outer.r.x1.max(inner.r.x1) + 1, y1: outer.r.y1.max(inner.r.y1) + 1 };
        // `outer` is a clip, and it cuts the edges of a hole that goes out of it.
        let inside = if square { clip.intersect(outer.r) } else { clip };
        if self.cuts(outer, clip) || self.cuts(inner, inside) {
            let whole = self.cover_shape(outer, None, (vis, clip), onto);
            let hole = if square { self.cover_shape(&Shape::square(around), Some(inner), (vis, inside), Onto::Clip) } else { self.cover_shape(inner, None, (vis, clip), Onto::Clip).iter().map(|a| 255 - a).collect() };
            let (color, w) = (premul(color), (vis.x1 - vis.x0) as usize);
            for (y, (whole, hole)) in (vis.y0..).zip(whole.chunks(w).zip(hole.chunks(w))) {
                let row = &mut self.pixels[y as usize * self.width as usize..][vis.x0 as usize..vis.x1 as usize];
                for (p, (&a, &b)) in row.iter_mut().zip(whole.iter().zip(hole)).filter(|(_, (a, b))| **a != 0 && **b != 0) {
                    *p = cover(color, *p, div255(u32::from(a) * u32::from(b)));
                }
            }
            return;
        }
        let i = if square { Round::placed(&Shape::square(around), Some(inner), self.by, self.nest, Onto::Clip) } else { Round::placed(inner, None, self.by, self.nest, Onto::Clip) };
        let (Some(o), Some(i)) = (Round::placed(outer, None, self.by, self.nest, onto), i) else { return self.fill_round(outer, Some(inner), vis, color) };
        let (color, w) = (premul(color), self.width as usize);
        let (ml, mr) = i.middle();
        let (ml, mr) = (ml.clamp(vis.x0, vis.x1), mr.clamp(vis.x0, vis.x1));
        for y in vis.y0..vis.y1 {
            let (whole, cut) = (o.row(y), (i.r.y0..i.r.y1).contains(&y).then(|| i.row(y)));
            // The middle of the hole has nothing to fill.
            let skip = ml < mr && cut.is_some_and(|c| c[i.col(ml)] == if square { 0 } else { 255 });
            let (a, b) = if skip { (ml, mr) } else { (vis.x1, vis.x1) };
            for x in (vis.x0..a).chain(b..vis.x1) {
                let out = cut.filter(|_| (i.r.x0..i.r.x1).contains(&x)).map_or(255, |c| u32::from(if square { c[i.col(x)] } else { 255 - c[i.col(x)] }));
                let cov = (u32::from(whole[o.col(x)]) * out + 127) / 255;
                if cov != 0 {
                    let p = &mut self.pixels[y as usize * w + x as usize];
                    *p = cover(color, *p, cov);
                }
            }
        }
    }

    /// Draw a side of a round border (`Item::Side`, `p` has its points): each edge is a clip with soft edges, and the box is filled through all of them.
    #[inline(never)]
    pub fn fill_side(&mut self, outer: &Shape, inner: &Shape, p: &[Pt; 13], color: u32, clip: IRect) {
        let (o, n, q) = (outer.r, inner.r, &inner.rad);
        let far = |a: usize, b: usize| q[a].max(q[b]).ceil() as i32;
        // Four points: the side is a flat one (`straight`), drawn through the clip.
        let flat = p[12].1 == 4.0;
        let r = match p[12].0 as i32 % 4 {
            _ if flat => IRect { x0: p[0].0.min(p[1].0) as i32, y0: p[0].1.min(p[3].1) as i32, x1: p[2].0.max(p[3].0) as i32, y1: p[1].1.max(p[2].1) as i32 },
            0 => IRect { y1: n.y0 + far(1, 3), ..o },
            1 => IRect { x0: n.x1 - far(2, 4), ..o },
            2 => IRect { y0: n.y1 - far(5, 7), ..o },
            _ => IRect { x1: n.x0 + far(0, 6), ..o },
        };
        let mut r = r;
        // The top side has the corners of the sides in one color, then the bottom side.
        if !flat && p[12].0 >= 4.0 {
            let i = p[12].0 as i32 - 4;
            if i != 0 && n.y0 > o.y0 {
                r.y0 = r.y0.max(n.y0 + far(1, 3));
            }
            if i % 2 == 1 && n.y1 < o.y1 {
                r.y1 = r.y1.min(n.y1 - far(5, 7));
            }
        }
        let vis = reach(r.intersect(o), self.by).intersect(clip).intersect(self.bounds());
        if vis.is_empty() || color >> 24 == 0 {
            return;
        }
        let (whole, hole) = (self.cover_shape(outer, None, (vis, clip), Onto::Clip), self.cover_shape(inner, None, (vis, clip), Onto::Clip));
        let (w, h) = ((vis.x1 - vis.x0) as usize, (vis.y1 - vis.y0) as usize);
        let cuts = [0, 1].map(|k| {
            let own: Vec<Pt> = p[k * 6..][..if flat { 4 } else { 6 }].iter().map(|p| (p.0 - vis.x0 as f32, p.1 - vis.y0 as f32)).collect();
            let all = [outer.r.x0 - vis.x0, outer.r.y0 - vis.y0, outer.r.x1 - vis.x0, outer.r.y1 - vis.y0].map(|v| v as f32);
            half(&own, all, w, h, p[12].1 as usize >> k & 1 == 1, flat)
        });
        let color = premul(color);
        let times = |a: u32, b: u8| div255(a * u32::from(255 - b));
        for (row, y) in (0..h).zip(vis.y0..) {
            let pixels = &mut self.pixels[y as usize * self.width as usize..][vis.x0 as usize..vis.x1 as usize];
            for (at, p) in (row * w..).zip(pixels) {
                let cov = if flat { div255(times(u32::from(whole[at]), hole[at]) * u32::from(cuts[0][at])) } else { [&hole, &cuts[0], &cuts[1]].iter().fold(u32::from(whole[at]), |c, m| times(c, m[at])) };
                if cov != 0 {
                    *p = cover(color, *p, cov);
                }
            }
        }
    }

    /// The coverage of `s` with the hole `hole`, drawn `into` a clip or through one, for the pixels `vis`. `clip`: the clip around it.
    pub(crate) fn cover_shape(&self, s: &Shape, hole: Option<&Shape>, (vis, clip): (IRect, IRect), into: Onto) -> Vec<u8> {
        let (w, r) = ((vis.x1 - vis.x0) as usize, reach(s.r, self.by));
        let mut out = vec![0; w * (vis.y1 - vis.y0) as usize];
        let mut row = |y: i32, x: std::ops::Range<i32>, from: &[u8]| {
            let at = (y - vis.y0) as usize * w;
            out[at + (x.start - vis.x0) as usize..at + (x.end - vis.x0) as usize].copy_from_slice(from);
        };
        if hole.is_some() || self.cuts(s, clip) {
            let at = self.by;
            let outline = |out: &mut Vec<Seg>, by: (i32, i32)| {
                let by = (at.0 + by.0 as f32, at.1 + by.1 as f32);
                crate::round::placed_outline(out, s, by) + hole.map_or(0, |s| crate::round::placed_outline(out, s, by))
            };
            curves(&outline, r, ((0, 0), self.nest), How::Fill { evenodd: hole.is_some(), convex: hole.is_none(), hull: false }, clip, (vis, self.bounds(), self.far, into), &mut |at, size, mask, again, shown| {
                let mut mask = mask.to_vec();
                again.iter().for_each(|d| mask[d.at] = analytic::layered(mask[d.at], d.cov));
                let r = IRect { x0: at.0, y0: at.1, x1: at.0 + size.0 as i32, y1: at.1 + size.1 as i32 }.intersect(shown).intersect(vis);
                for y in r.y0..r.y1 {
                    let from = (y - at.1) as usize * size.0;
                    row(y, r.x0..r.x1, &mask[from + (r.x0 - at.0) as usize..from + (r.x1 - at.0) as usize]);
                }
            });
        } else if let Some(round) = Round::placed(s, None, self.by, self.nest, into) {
            let r = r.intersect(vis);
            let line = &mut Vec::new();
            for y in r.y0..r.y1 {
                let mask = round.row(y);
                line.clear();
                line.extend((r.x0..r.x1).map(|x| mask[round.col(x)]));
                row(y, r.x0..r.x1, line);
            }
        }
        out
    }

    /// Does a clip with a soft edge cut a raster tile that `r` is in?
    fn is_soft(&self, r: IRect) -> bool {
        if self.soft.is_empty() {
            return false;
        }
        let Nest { x: tx, y: ty, step, .. } = self.nest;
        let tile = |v: i32, by: i32| self.nest.tile(v + by) - by;
        let all = IRect { x0: tile(r.x0, tx), y0: tile(r.y0, ty), x1: tile(r.x1 - 1, tx) + step + 2, y1: tile(r.y1 - 1, ty) + step + 2 };
        self.soft.iter().any(|s| !s.intersect(all).is_empty())
    }

    fn through(&self, r: IRect) -> Onto {
        if self.is_soft(r) { Onto::Soft } else { Onto::Page }
    }

    fn fill_round(&mut self, s: &Shape, hole: Option<&Shape>, vis: IRect, color: u32) {
        let onto = self.through(s.r);
        let Some(mut round) = Round::placed(s, hole, self.by, self.nest, onto) else {
            // Corners of thousands of pixels: ask each pixel.
            for y in vis.y0..vis.y1 {
                for x in vis.x0..vis.x1 {
                    self.plot(x, y, color, (s.cov(x, y) - hole.map_or(0.0, |i| i.cov(x, y))).max(0.0));
                }
            }
            return;
        };
        let (corners, own) = (round.alone(), round.r);
        let color = premul(color);
        let w = self.width as usize;
        let (ml, mr) = round.middle();
        let (ml, mr) = (ml.clamp(vis.x0, vis.x1), mr.clamp(vis.x0, vis.x1));
        let cut = self.cut.is_some();
        for y in vis.y0..vis.y1 {
            let mask = round.row(y);
            if cut {
                for x in vis.x0..vis.x1 {
                    let (cov, p) = (self.kept(x, y, mask[round.col(x)]), y as usize * w + x as usize);
                    if cov != 0 {
                        self.pixels[p] = cover(color, self.pixels[p], u32::from(cov));
                    }
                }
                continue;
            }
            let row = &mut self.pixels[y as usize * w..][..w];
            for (a, b) in [(vis.x0, ml), (mr, vis.x1)] {
                if a < b {
                    let from = round.col(a);
                    for (p, &cov) in row[a as usize..b as usize].iter_mut().zip(&mask[from..]) {
                        if cov != 0 {
                            *p = cover(color, *p, cov as u32);
                        }
                    }
                }
            }
            if ml < mr {
                let cov = mask[round.col(ml)];
                if cov != 0 {
                    tint(&mut row[ml as usize..mr as usize], part(color, cov as u32));
                }
            }
        }
        let Some(corners) = corners else { return };
        // Skia draws a shape that leaves its clip or its raster tile at the left or the right through a blitter that knows no pairs (`SkScanClipper`).
        // A line of 1 px asks that for each of its parts (`hair.rs`): only the parts at the cut differ.
        let q = s.r;
        let thin = hole.is_some_and(|i| i.r == IRect { x0: q.x0 + 1, y0: q.y0 + 1, x1: q.x1 - 1, y1: q.y1 - 1 });
        let in_clip = onto == Onto::Page && vis.x0 <= own.x0 && own.x1 <= vis.x1;
        let in_tile = |x: i32| {
            let tile = self.nest.tile(x + self.nest.x) - self.nest.x;
            tile <= own.x0 && own.x1 <= tile + self.nest.step + 2
        };
        for c in corners.iter() {
            let (x, y) = (i32::from(c.x) + if c.x < 0 { own.x1 } else { own.x0 }, i32::from(c.y) + if c.y < 0 { own.y1 } else { own.y0 });
            if (vis.x0..vis.x1).contains(&x) && (vis.y0..vis.y1).contains(&y) {
                let cov = self.kept(x, y, c.cov);
                let p = &mut self.pixels[y as usize * w + x as usize];
                *p = dot(color, *p, cov, c.pair && onto == Onto::Page && (thin || in_clip && in_tile(x)));
            }
        }
    }

    /// A line of 1 px on the circle that fits in `r`.
    #[inline(never)]
    pub fn stroke_circle(&mut self, r: IRect, color: u32, clip: IRect) {
        let (mask, side) = crate::round::circle(r.x1 - r.x0);
        self.mask((r.x0 - 1, r.y0 - 1), (side, side), &mask, color, clip);
    }

    /// A line of `width` pixels through the points, with round joins and caps, anti-aliased: the check mark and the arrow
    /// of a control. Only the pixels near the line are looked at.
    pub fn stroke(&mut self, points: &[(f32, f32)], width: f32, color: u32, clip: IRect) {
        let Some(&(fx, fy)) = points.first() else { return };
        let (mut x0, mut y0, mut x1, mut y1) = (fx, fy, fx, fy);
        for &(x, y) in points {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let pad = width / 2.0 + 1.0;
        let r = IRect { x0: (x0 - pad).floor() as i32, y0: (y0 - pad).floor() as i32, x1: (x1 + pad).ceil() as i32, y1: (y1 + pad).ceil() as i32 };
        let vis = r.intersect(clip).intersect(self.bounds());
        for y in vis.y0..vis.y1 {
            for x in vis.x0..vis.x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                // One point is a disc.
                let mut d = if points.len() == 1 { (px - fx).hypot(py - fy) } else { f32::MAX };
                for w in points.windows(2) {
                    let ((ax, ay), (bx, by)) = (w[0], w[1]);
                    let (vx, vy) = (bx - ax, by - ay);
                    let t = (((px - ax) * vx + (py - ay) * vy) / (vx * vx + vy * vy).max(1e-6)).clamp(0.0, 1.0);
                    d = d.min((px - (ax + t * vx)).hypot(py - (ay + t * vy)));
                }
                self.plot(x, y, color, (width / 2.0 + 0.5 - d).clamp(0.0, 1.0));
            }
        }
    }

    /// Draw the picture scaled to fill `r`, inside `clip`. `sharp`: the nearest pixel of the picture for each pixel of the canvas, else as `resize`.
    /// Not inline: the loop that draws a display list is hot, and a page with no picture never gets here.
    /// A picture drawn smaller than its source is drawn from a copy of the whole box that `scaled` keeps (`Scaled::kept`, `Scaled::nearest`), and
    /// the source pixels are not kept: the pixel of the box that a pixel of the canvas shows does not depend on the clip. A picture that is not
    /// drawn from a copy (it is not smaller than its source by half, or the cache has no room) reads its source.
    #[inline(never)]
    pub(crate) fn draw_image(&mut self, r: IRect, clip: IRect, (bitmap, sharp, room): &crate::display::Picture, scaled: &mut crate::layer::Scaled) {
        let (sw, sh, px) = bitmap;
        let vis = r.intersect(clip).intersect(self.bounds());
        let (dw, dh) = ((r.x1 - r.x0) as u32, (r.y1 - r.y0) as u32);
        // Shapes keep the size that their room gives. Other pictures stretch.
        let room = if px.is_vector() { *room } else { (dw as f32, dh as f32) };
        let own = (dw, dh) == (*sw, *sh) && room == (dw as f32, dh as f32);
        let shapes = !own && px.is_vector() && u64::from(dw) * u64::from(dh) <= crate::layer::MAX_TILE;
        if vis.is_empty() {
            return;
        }
        let (x0, y0) = ((vis.x0 - r.x0) as u32, (vis.y0 - r.y0) as u32);
        let (x1, y1) = (x0 + (vis.x1 - vis.x0) as u32, y0 + (vis.y1 - vis.y0) as u32);
        let w = self.width as usize;
        let rows = self.pixels[vis.y0 as usize * w..vis.y1 as usize * w].chunks_exact_mut(w).map(|row| &mut row[vis.x0 as usize..vis.x1 as usize]);
        // A copy of the box that `scaled` keeps: the rows of the box from `x0`, `x1 - x0` pixels, premultiplied.
        let copy_rows = |copy: &[u32], rows: &mut dyn Iterator<Item = &mut [u32]>| {
            for (y, row) in (y0..y1).zip(rows) {
                lay(row, copy[y as usize * dw as usize + x0 as usize..].iter().copied());
            }
        };
        let (big, whole) = (u64::from(dw) * u64::from(dh) < u64::from(*sw) * u64::from(*sh), u64::from(dw) * u64::from(dh) <= crate::layer::MAX_TILE);
        let mut rows = rows;
        if *sharp && !shapes {
            if big && whole {
                if let Some(copy) = scaled.nearest(bitmap, dw, dh) {
                    // Empty when the source is not the size of the picture: nothing to draw.
                    if copy.len() == dw as usize * dh as usize {
                        copy_rows(&copy, &mut rows);
                    }
                    return;
                }
            }
            let px = px.shared();
            if px.len() != *sw as usize * *sh as usize {
                return;
            }
            let at = |i: u32, d: u32, s: u32| ((u64::from(i) * 2 + 1) * u64::from(s) / (u64::from(d) * 2)) as usize;
            let cols: Vec<usize> = (x0..x1).map(|x| at(x, dw, *sw)).collect();
            for (y, row) in (y0..y1).zip(rows) {
                let src = &px[at(y, dh, *sh) * *sw as usize..][..*sw as usize];
                lay(row, cols.iter().map(|&c| resize::pre(src[c])));
            }
        } else if shapes {
            // Shapes at this size are kept, for the next frame.
            let small = scaled.get_in(bitmap, dw, dh, room);
            if small.len() == dw as usize * dh as usize {
                copy_rows(&small, &mut rows);
            }
        } else {
            // The picture as it is, or halved until one more step makes it smaller than the box: that one is kept, for the next frame. The weights of
            // `Axis::drawn` depend on the place of the box on the canvas (its tiles and runs), so a copy of the box is right for one place only.
            let level = if own { (*sw, *sh) } else { resize::level_size((*sw, *sh), (dw, dh)) };
            let halved = level != (*sw, *sh);
            let px = if halved { scaled.get(bitmap, level.0, level.1) } else { px.shared() };
            if px.len() != level.0 as usize * level.1 as usize {
                return;
            }
            if halved && level == (dw, dh) {
                return copy_rows(&px, &mut rows);
            }
            if own {
                for (y, row) in (y0..y1).zip(rows) {
                    let from = y as usize * dw as usize + x0 as usize;
                    lay(row, px[from..].iter().map(|&p| resize::pre(p)));
                }
            } else {
                let (ax, ay) = (
                    resize::Axis::drawn(level.0, (0.0, f64::from(level.0)), (r.x0 as f32, r.x1 as f32), (vis.x0, vis.x1), true),
                    resize::Axis::drawn(level.1, (0.0, f64::from(level.1)), (r.y0 as f32, r.y1 as f32), (vis.y0, vis.y1), false),
                );
                let pre = |p| if halved { p } else { resize::pre(p) };
                let mut line = Vec::new();
                for (two, row) in ay.rows(&px, level.0 as usize).zip(rows) {
                    let (solid, px) = ax.row(two, &mut line, pre);
                    if solid { row.iter_mut().zip(px).for_each(|(d, p)| *d = p) } else { lay(row, px) }
                }
            }
        }
    }

    /// Draw the curves of a shape, moved by `(tx, ty)` and `s` times as big, with the coverage that Chrome gets (`analytic.rs`, `hair.rs`).
    /// Not inline, as `fill_poly_at`.
    #[inline(never)]
    pub fn draw_path(&mut self, segs: &[Seg], how: How, color: u32, (tx, ty): (i32, i32), s: f32, clip: IRect) {
        let mut made;
        let mut segs = segs;
        if s != 1.0 {
            made = segs.to_vec();
            made.iter_mut().for_each(|g| g.each(|p| *p = (p.0 * s, p.1 * s)));
            segs = &made;
        }
        let (mut how, mut color) = (how, color);
        if let How::Thin { width } = how {
            let width = width * s;
            if width > 1.0 {
                // The ends are longer already (`hair::caps`).
                made = along(segs, how, width / 2.0);
                segs = &made;
                how = How::Fill { evenodd: false, convex: analytic::is_convex(segs), hull: false };
            } else if width < 1.0 {
                color = color & 0xff_ffff | ((color >> 24) * (width * 256.0) as u32 >> 8) << 24;
            }
        }
        let wide = how.wide(segs);
        let shown = how.shown(segs);
        let Some(b) = how.bounds(segs) else { return };
        let limit = 1.0e6;
        if !b.iter().all(|v| v.abs() < limit) || color >> 24 == 0 {
            return;
        }
        let r = IRect { x0: b[0] as i32 + tx, y0: b[1] as i32 + ty, x1: b[2] as i32 + tx, y1: b[3] as i32 + ty };
        if r.intersect(clip).intersect(self.bounds()).is_empty() {
            return;
        }
        let start = how.start(segs);
        if how.headed() {
            segs = &segs[1..];
        }
        let (w, h) = ((r.x1 - r.x0) as usize, (r.y1 - r.y0) as usize);
        if w > MAX_SIDE || h > MAX_SIDE || w * h > 1 << 22 {
            // Too big for a mask.
            let pts = started(crate::stroke::flat(segs, how, wide), start);
            return self.fill_poly_at(&pts, (tx, ty), matches!(how, How::Fill { evenodd: true, .. }), color, clip);
        }
        if matches!(how, How::Fill { .. } | How::Thin { .. }) {
            return self.fill_curves(&moved((segs, start)), r, (tx, ty), how, color, clip);
        }
        let mask = upright(shown, how, (b[0], b[1]), wide, r);
        self.mask((r.x0, r.y0), (w, h), &mask, color, clip);
    }

    /// Fill the outline (as in `curves`), moved by `by`, whose box is `r`. Chrome draws the page in raster tiles. When the box reaches out of the clip
    /// or out of a tile, Skia cuts the outline there, and the curves then have other line segments (`clipper.rs`).
    fn fill_curves(&mut self, outline: &dyn Fn(&mut Vec<Seg>, (i32, i32)) -> usize, r: IRect, by: (i32, i32), how: How, color: u32, clip: IRect) {
        curves(outline, r, (by, self.nest), how, clip, (clip, self.bounds(), self.far, self.through(r)), &mut |at, size, mask, again, shown| {
            self.mask(at, size, mask, color, shown);
            self.dots(at, size.0, again, color, shown);
        });
    }

    /// The coverage of the outline `segs` on this canvas, for a gradient (`draw_path` is for a color), or for a clip: `rle`.
    pub(crate) fn cover_path(&self, segs: &[Seg], how: How, (tx, ty): (i32, i32), s: f32, clip: IRect, rle: bool) -> Option<Cover> {
        let mut segs = segs.to_vec();
        segs.iter_mut().for_each(|g| g.each(|p| *p = (p.0 * s, p.1 * s)));
        let mut how = how;
        if let How::Thin { width } = how
            && width * s > 1.0
        {
            segs = along(&segs, how, width * s / 2.0);
            how = How::Fill { evenodd: false, convex: analytic::is_convex(&segs), hull: false };
        }
        let b = how.bounds(&segs).filter(|b| b.iter().all(|v| v.abs() < 1.0e6))?;
        let r = IRect { x0: b[0] as i32 + tx, y0: b[1] as i32 + ty, x1: b[2] as i32 + tx, y1: b[3] as i32 + ty };
        let vis = r.intersect(clip).intersect(self.bounds());
        if vis.is_empty() {
            return None;
        }
        let evenodd = matches!(how, How::Fill { evenodd: true, .. });
        let start = how.start(&segs);
        let segs = &segs[usize::from(how.headed())..];
        let w = (vis.x1 - vis.x0) as usize;
        let n = w * (vis.y1 - vis.y0) as usize;
        let (rw, rh) = ((r.x1 - r.x0) as usize, (r.y1 - r.y0) as usize);
        if rw > MAX_SIDE || rh > MAX_SIDE || rw * rh > 1 << 22 {
            // Too big for a mask.
            let mut c = Canvas { width: w as u32, height: (vis.y1 - vis.y0) as u32, pixels: Pixels::Own(vec![0xff00_0000; n]), by: (0.0, 0.0), nest: Nest::PAGE, soft: Vec::new(), cut: None, far: crate::hair::ALL };
            let all = c.bounds();
            c.fill_poly_at(&started(crate::stroke::flat(segs, how, how.wide(segs)), start), (tx - vis.x0, ty - vis.y0), evenodd, 0xffff_ffff, all);
            return Some(Cover { r: vis, mask: c.pixels.into_vec().into_iter().map(|p| p as u8).collect(), again: Vec::new() });
        }
        let mut out = Cover { r: vis, mask: vec![0; n], again: Vec::new() };
        let mut put = |(x, y): (i32, i32), (mw, mh): (usize, usize), mask: &[u8], again: &[Dot], shown: IRect| {
            let q = IRect { x0: x, y0: y, x1: x + mw as i32, y1: y + mh as i32 }.intersect(shown).intersect(vis);
            if q.is_empty() {
                return;
            }
            let at = |x: i32, y: i32| (y - vis.y0) as usize * w + (x - vis.x0) as usize;
            for row in q.y0..q.y1 {
                let from = (row - y) as usize * mw + (q.x0 - x) as usize;
                out.mask[at(q.x0, row)..][..(q.x1 - q.x0) as usize].copy_from_slice(&mask[from..][..(q.x1 - q.x0) as usize]);
            }
            for d in again {
                let (x, y) = (x + (d.at % mw) as i32, y + (d.at / mw) as i32);
                if !(q.x0..q.x1).contains(&x) || !(q.y0..q.y1).contains(&y) {
                    continue;
                }
                let k = at(x, y);
                if out.mask[k] == 0 {
                    out.mask[k] = d.cov;
                    continue;
                }
                out.again.resize(n, 0);
                let old = u32::from(out.again[k]);
                out.again[k] = (old + (255 - old) * u32::from(d.cov) / 255) as u8;
            }
        };
        if matches!(how, How::Fill { .. } | How::Thin { .. }) {
            curves(&moved((segs, start)), r, ((tx, ty), self.nest), how, clip, (clip, self.bounds(), self.far, if rle { Onto::Clip } else { self.through(r) }), &mut put);
        } else {
            put((r.x0, r.y0), (rw, rh), &upright(how.shown(segs), how, (b[0], b[1]), how.wide(segs), r), &[], clip);
        }
        if self.cut.is_some() {
            let at = |i: usize| (vis.x0 + (i % w) as i32, vis.y0 + (i / w) as i32);
            for list in [&mut out.mask, &mut out.again] {
                list.iter_mut().enumerate().for_each(|(i, c)| *c = self.kept(at(i).0, at(i).1, *c));
            }
        }
        Some(out)
    }

    /// `fill_poly` of the points moved by `(tx, ty)`. Not inline: the loop that draws a display list is hot, and a page with no `<svg>` never gets here.
    #[inline(never)]
    pub fn fill_poly_at(&mut self, pts: &[(f32, f32)], (tx, ty): (i32, i32), evenodd: bool, color: u32, clip: IRect) {
        let pts: Vec<(f32, f32)> = pts.iter().map(|&(x, y)| (x + tx as f32, y + ty as f32)).collect();
        self.fill_poly_rule(&pts, evenodd, color, clip);
    }

    /// Fill polygons, anti-aliased, with the non-zero rule. `pts` has the contours apart by a NaN point; each is closed.
    pub fn fill_poly(&mut self, pts: &[(f32, f32)], color: u32, clip: IRect) {
        self.fill_poly_rule(pts, false, color, clip);
    }

    /// `fill_poly` with the even-odd rule when `evenodd`. Each row is looked at on `SUB` lines: a line gives exact horizontal coverage, so
    /// the coverage of a pixel is exact to 1/`SUB` high.
    pub fn fill_poly_rule(&mut self, pts: &[(f32, f32)], evenodd: bool, color: u32, clip: IRect) {
        const SUB: usize = 8;
        // The edges (top to bottom) with their direction, and the box of the polygons.
        let mut edges: Vec<(f32, f32, f32, f32, i32)> = Vec::new();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in pts.split(|p| p.0.is_nan()) {
            for (i, &(ax, ay)) in c.iter().enumerate() {
                let (bx, by) = c[(i + 1) % c.len()];
                (x0, y0, x1, y1) = (x0.min(ax), y0.min(ay), x1.max(ax), y1.max(ay));
                if ay != by {
                    edges.push(if ay < by { (ax, ay, bx, by, 1) } else { (bx, by, ax, ay, -1) });
                }
            }
        }
        let vis = IRect { x0: x0.floor() as i32, y0: y0.floor() as i32, x1: x1.ceil() as i32, y1: y1.ceil() as i32 }.intersect(clip).intersect(self.bounds());
        if vis.is_empty() || color >> 24 == 0 {
            return;
        }
        let mut cov = vec![0.0f32; (vis.x1 - vis.x0) as usize];
        let mut cross: Vec<(f32, i32)> = Vec::new();
        let mut near: Vec<&(f32, f32, f32, f32, i32)> = Vec::new();
        for y in vis.y0..vis.y1 {
            near.clear();
            near.extend(edges.iter().filter(|e| e.1 < (y + 1) as f32 && e.3 > y as f32));
            if near.is_empty() {
                continue;
            }
            cov.fill(0.0);
            for k in 0..SUB {
                let sy = y as f32 + (k as f32 + 0.5) / SUB as f32;
                cross.clear();
                cross.extend(near.iter().filter(|e| e.1 <= sy && sy < e.3).map(|e| (e.0 + (sy - e.1) * (e.2 - e.0) / (e.3 - e.1), e.4)));
                cross.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut wind = 0;
                for w in 0..cross.len() {
                    wind += cross[w].1;
                    if (if evenodd { wind & 1 == 0 } else { wind == 0 }) || w + 1 == cross.len() {
                        continue;
                    }
                    // The span from this crossing to the next is inside.
                    let (a, b) = ((cross[w].0 - vis.x0 as f32).clamp(0.0, cov.len() as f32), (cross[w + 1].0 - vis.x0 as f32).clamp(0.0, cov.len() as f32));
                    let (ia, ib) = (a as usize, b as usize);
                    if ia == ib {
                        let last = cov.len() - 1;
                        cov[ia.min(last)] += (b - a) / SUB as f32;
                    } else {
                        cov[ia] += ((ia + 1) as f32 - a) / SUB as f32;
                        for c in &mut cov[ia + 1..ib] {
                            *c += 1.0 / SUB as f32;
                        }
                        if ib < cov.len() {
                            cov[ib] += (b - ib as f32) / SUB as f32;
                        }
                    }
                }
            }
            for (i, &c) in cov.iter().enumerate() {
                if c > 0.0 {
                    self.plot(vis.x0 + i as i32, y, color, c.min(1.0));
                }
            }
        }
    }

    /// Add the pixels of `r` (already inside the canvas) to `into`, row by row: the backdrop of a layer.
    pub fn save(&self, r: IRect, into: &mut Vec<u32>) {
        let w = self.width as usize;
        for y in r.y0..r.y1 {
            into.extend_from_slice(&self.pixels[y as usize * w + r.x0 as usize..y as usize * w + r.x1 as usize]);
        }
    }

    /// `save`, then make the pixels clear: the start of a layer.
    pub fn open(&mut self, r: IRect, into: &mut Vec<u32>) {
        let w = self.width as usize;
        for y in r.y0..r.y1 {
            let row = &mut self.pixels[y as usize * w + r.x0 as usize..y as usize * w + r.x1 as usize];
            into.extend_from_slice(row);
            row.fill(0);
        }
    }

    /// `save` into the start of `into`, over what is there.
    pub fn save_over(&self, r: IRect, into: &mut [u32]) {
        let (w, n) = (self.width as usize, (r.x1 - r.x0) as usize);
        for (k, y) in (r.y0..r.y1).enumerate() {
            into[k * n..][..n].copy_from_slice(&self.pixels[y as usize * w + r.x0 as usize..][..n]);
        }
    }

    /// The end of a layer: each pixel of `r` is the pixel now, with `alpha` of its strength, over the pixel that `open` kept.
    pub fn restore(&mut self, r: IRect, saved: &[u32], alpha: u8) {
        let w = self.width as usize;
        let n = (r.x1 - r.x0) as usize;
        for (k, y) in (r.y0..r.y1).enumerate() {
            let row = &mut self.pixels[y as usize * w + r.x0 as usize..][..n];
            for (p, &s) in row.iter_mut().zip(&saved[k * n..][..n]) {
                *p = if *p == 0 { s } else { fade(*p, s, u32::from(alpha)) };
            }
        }
    }

    /// The end of a round clip: each pixel of `r` outside the shape `s` gets back the pixel that `save` kept, and a pixel on the curve
    /// gets back the part of it that is outside. `clip`: the part of `s` in the clip around it. Only the corner boxes of each row are looked at.
    pub(crate) fn restore_outside(&mut self, (r, clip): (IRect, IRect), saved: &[u32], s: &Shape, rim: Rim) {
        // The corners that the edge of a raster tile or of the clip cuts have a mask of their own.
        let tiled = self.cuts(s, clip).then(|| self.cover_shape(s, None, (r, clip), Onto::Clip));
        let Some(round) = Round::placed(s, None, self.by, self.nest, Onto::Clip) else { return };
        let own = round.r;
        let (w, n) = (self.width as usize, (r.x1 - r.x0) as usize);
        let ((l, m), clear) = (round.middle(), rim.is_clear(r));
        for (k, y) in (r.y0..r.y1).enumerate() {
            let (inside, row) = (y >= own.y0 && y < own.y1, &mut self.pixels[y as usize * w + r.x0 as usize..][..n]);
            let mask = if inside { round.row(y) } else { &[] };
            let ends = if !clear && inside && tiled.is_none() && l < m && mask[round.col(l)] == 255 { (l, m) } else { (r.x1, r.x1) };
            for x in (r.x0..ends.0.min(r.x1)).chain(ends.1.max(r.x0)..r.x1) {
                let a = match &tiled {
                    Some(t) => u32::from(t[k * n + (x - r.x0) as usize]),
                    None if inside && x >= own.x0 && x < own.x1 => u32::from(mask[round.col(x)]),
                    None => 0,
                };
                let (p, old) = (&mut row[(x - r.x0) as usize], saved[k * n + (x - r.x0) as usize]);
                if clear || a < 255 && *p != old {
                    *p = match rim {
                        Rim::Slid => slid(*p, old, a),
                        _ if !clear => cover(*p, old, a),
                        _ if a == 0 => old,
                        _ => fade(*p, old, a),
                    };
                }
            }
        }
    }

    /// Blur the pixels of `r` with a Gaussian of standard deviation `sigma`: `backdrop-filter`.
    pub fn blur(&mut self, r: IRect, sigma: f32) {
        let r = r.intersect(self.bounds());
        if r.is_empty() {
            return;
        }
        let (w, stride) = ((r.x1 - r.x0) as usize, self.width as usize);
        let mut map = Vec::new();
        self.save(r, &mut map);
        crate::blur::blur(&mut map, w, sigma, crate::blur::Edge::Mirror);
        for (row, y) in map.chunks_exact(w).zip(r.y0..) {
            self.pixels[y as usize * stride + r.x0 as usize..][..w].copy_from_slice(row);
        }
    }

    /// Draw a mask of `w` by `h` coverage bytes with its top-left corner at `(x, y)`, in `color`, inside `clip`.
    pub fn mask(&mut self, (x, y): (i32, i32), (w, h): (usize, usize), mask: &[u8], color: u32, clip: IRect) {
        let r = IRect { x0: x, y0: y, x1: x + w as i32, y1: y + h as i32 }.intersect(clip).intersect(self.bounds());
        if r.is_empty() {
            return;
        }
        let color = premul(color);
        let stride = self.width as usize;
        let skip = (r.x0 - x) as usize;
        let (x0, y0) = (x, y);
        if self.cut.is_some() {
            std::hint::cold_path();
            let wide = self.cut.as_ref().and_then(|c| c.wide);
            for (row, y) in (r.y0..r.y1).map(|y| ((y - y0) as usize * w, y)) {
                for x in r.x0..r.x1 {
                    let cov = self.kept(x, y, mask[row + (x - x0) as usize]);
                    if cov > 0 {
                        let p = &mut self.pixels[y as usize * stride + x as usize];
                        *p = wide.map_or_else(|| cover(color, *p, u32::from(cov)), |w| w.mix(*p, u32::from(cov)));
                    }
                }
            }
            return;
        }
        let n = (r.x1 - r.x0) as usize;
        for row in r.y0..r.y1 {
            let m = &mask[(row - y) as usize * w + skip..][..n];
            let dst = &mut self.pixels[row as usize * stride + r.x0 as usize..][..n];
            for (p, &cov) in dst.iter_mut().zip(m) {
                if cov == 0 {
                    continue;
                }
                *p = cover(color, *p, cov as u32);
            }
        }
    }

    /// `cov` times what the open clips keep of the pixel.
    fn kept(&self, x: i32, y: i32, cov: u8) -> u8 {
        let Some(cut) = self.cut.as_deref() else { return cov };
        let has = |r: IRect| (r.x0..r.x1).contains(&x) && (r.y0..r.y1).contains(&y);
        if cut.path.as_ref().is_some_and(|c| !has(c.0)) {
            return 0;
        }
        let clips = cut.path.iter().chain(&cut.corners).filter(|c| has(c.0));
        clips.fold(cov, |cov, (r, mask)| div255(u32::from(cov) * u32::from(mask[(y - r.y0) as usize * (r.x1 - r.x0) as usize + (x - r.x0) as usize])) as u8)
    }

    /// Draw single pixels of a mask `w` wide with its top-left corner at `(x, y)`.
    fn dots(&mut self, (x, y): (i32, i32), w: usize, dots: &[Dot], color: u32, clip: IRect) {
        let (r, color) = (clip.intersect(self.bounds()), premul(color));
        for &Dot { at, cov, pair } in dots {
            let (x, y) = (x + (at % w) as i32, y + (at / w) as i32);
            if (r.x0..r.x1).contains(&x) && (r.y0..r.y1).contains(&y) {
                let cov = self.kept(x, y, cov);
                let p = &mut self.pixels[y as usize * self.width as usize + x as usize];
                *p = dot(color, *p, cov, pair && self.cut.is_none());
            }
        }
    }

    /// Draw a color glyph with its pen at `(x, y)`, with the alpha of the text.
    #[cold]
    pub(crate) fn color_glyph(&mut self, (x, y): (i32, i32), p: &crate::emoji::Picture, alpha: u32, clip: IRect) {
        let (x, y) = (x + p.left, y + p.top);
        let r = IRect { x0: x, y0: y, x1: x + p.w as i32, y1: y + (p.px.len() / p.w) as i32 }.intersect(clip).intersect(self.bounds());
        if r.is_empty() {
            return;
        }
        for row in r.y0..r.y1 {
            let from = (row - y) as usize * p.w;
            let src = &p.px[from + (r.x0 - x) as usize..from + (r.x1 - x) as usize];
            lay(&mut self.pixels[row as usize * self.width as usize + r.x0 as usize..][..src.len()], src.iter().map(|&s| part(s, alpha)));
        }
    }

    /// FNV-1a over the pixels: a short name for a picture, for tests.
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &p in &self.pixels {
            h = (h ^ p as u64).wrapping_mul(0x100_0000_01b3);
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn div255_is_exact() {
        for x in 0..=255 * 255u32 {
            assert_eq!(div255(x), (x as f64 / 255.0).round() as u32, "{x}");
        }
    }

    #[test]
    fn fill_opaque_and_translucent() {
        let mut c = Canvas::new(4, 2);
        c.fill(IRect { x0: 1, y0: 0, x1: 3, y1: 1 }, 0xff00_00ff);
        assert_eq!(c.pixel(0, 0), 0xffff_ffff);
        assert_eq!(c.pixel(1, 0), 0xff00_00ff);
        assert_eq!(c.pixel(2, 0), 0xff00_00ff);
        assert_eq!(c.pixel(3, 0), 0xffff_ffff);
        assert_eq!(c.pixel(1, 1), 0xffff_ffff);
        // Alpha 128 of black over white: 255 * 127 / 255 = 127.
        c.fill(IRect { x0: 0, y0: 1, x1: 1, y1: 2 }, 0x8000_0000);
        assert_eq!(c.pixel(0, 1), 0xff7f_7f7f);
    }

    #[test]
    fn mask_clips_and_blends() {
        let mut c = Canvas::new(3, 3);
        let m = [255, 128, 0, 255];
        // A 2 by 2 mask at (-1, 1): only its right column is inside the canvas on x, and both rows on y.
        c.mask((-1, 1), (2, 2), &m, 0xff00_0000, c.bounds());
        assert_eq!(c.pixel(0, 1), 0xff7f_7f7f);
        assert_eq!(c.pixel(0, 2), 0xff00_0000);
        assert_eq!(c.pixel(1, 1), 0xffff_ffff);
        // A clip rectangle limits the mask too.
        let mut c = Canvas::new(3, 3);
        c.mask((0, 0), (2, 2), &[255; 4], 0xff00_0000, IRect { x0: 1, y0: 0, x1: 3, y1: 1 });
        assert_eq!(c.pixel(0, 0), 0xffff_ffff);
        assert_eq!(c.pixel(1, 0), 0xff00_0000);
        assert_eq!(c.pixel(1, 1), 0xffff_ffff);
    }

    #[test]
    fn a_square_shape_is_a_fill_and_a_round_one_is_symmetric() {
        let r = IRect { x0: 1, y0: 1, x1: 11, y1: 9 };
        let (mut a, mut b) = (Canvas::new(12, 10), Canvas::new(12, 10));
        a.fill(r, 0xff12_3456);
        b.fill_shape(&Shape::new(r, [0.0; 8]), 0xff12_3456, b.bounds());
        assert_eq!(a.pixels, b.pixels);
        // A round shape: the four corners are the same, the middle is solid, and the corner pixel is not.
        let mut c = Canvas::new(12, 10);
        c.fill_shape(&Shape::new(r, [4.0; 8]), 0xff00_0000, c.bounds());
        assert_eq!(c.pixel(1, 1), 0xffff_ffff);
        assert_eq!(c.pixel(10, 1), 0xffff_ffff);
        assert_eq!(c.pixel(1, 8), 0xffff_ffff);
        assert_eq!(c.pixel(10, 8), 0xffff_ffff);
        assert_eq!(c.pixel(5, 1), 0xff00_0000);
        assert!(c.pixel(1, 4) & 255 < 0x20, "the edge of the arc is almost solid");
        for (x, y) in [(2, 1), (3, 2), (1, 3)] {
            assert_eq!(c.pixel(x, y), c.pixel(11 - x, y), "left and right");
            assert_eq!(c.pixel(x, y), c.pixel(x, 9 - y), "top and bottom");
        }
    }

    #[test]
    fn radii_are_cut_to_fit_the_box() {
        // Two radii of 100 on a side of 40: both go down to 20 (CSS Backgrounds 3, 5.5).
        let s = Shape::new(IRect { x0: 0, y0: 0, x1: 40, y1: 20 }, [100.0; 8]);
        assert!(s.rad.iter().all(|&v| v == 10.0), "{:?}", s.rad);
        assert!(Shape::new(IRect { x0: 0, y0: 0, x1: 5, y1: 5 }, [0.0; 8]).is_square());
        // The border takes from the radius: an inner shape of a 4 px border has a radius 4 less, and not below 0.
        let inner = Shape::new(IRect { x0: 0, y0: 0, x1: 40, y1: 40 }, [6.0; 8]).inset(4, 4, 4, 4);
        assert_eq!((inner.rad[0], inner.r.x0, inner.r.x1), (2.0, 4, 36));
        assert_eq!(Shape::new(IRect { x0: 0, y0: 0, x1: 40, y1: 40 }, [3.0; 8]).inset(4, 4, 4, 4).rad[0], 0.0);
    }

    #[test]
    fn a_ring_is_the_outer_shape_without_the_inner() {
        let outer = Shape::new(IRect { x0: 0, y0: 0, x1: 20, y1: 20 }, [8.0; 8]);
        let mut c = Canvas::new(20, 20);
        c.fill_ring(&outer, &outer.inset(2, 2, 2, 2), 0xff00_0000, c.bounds());
        assert_eq!(c.pixel(10, 0), 0xff00_0000);
        assert_eq!(c.pixel(10, 1), 0xff00_0000);
        assert_eq!(c.pixel(10, 2), 0xffff_ffff, "the inside is not touched");
        assert_eq!(c.pixel(0, 10), 0xff00_0000);
        assert_eq!(c.pixel(10, 10), 0xffff_ffff);
        assert_eq!(c.pixel(0, 0), 0xffff_ffff);
        // Near the difference of two fills, for every pixel: a pixel on both edges keeps a part of the first fill there.
        let (mut a, mut b) = (Canvas::new(20, 20), Canvas::new(20, 20));
        a.fill_shape(&outer, 0xff00_0000, a.bounds());
        a.fill_shape(&outer.inset(2, 2, 2, 2), 0xffff_ffff, a.bounds());
        b.fill_ring(&outer, &outer.inset(2, 2, 2, 2), 0xff00_0000, b.bounds());
        let worst = a.pixels.iter().zip(&b.pixels).map(|(&p, &q)| ((p & 255) as i32 - (q & 255) as i32).abs()).max().unwrap();
        assert!(worst <= 64, "{worst}");
    }

    #[test]
    fn a_stroke_covers_the_line_and_a_point_is_a_dot() {
        let mut c = Canvas::new(20, 10);
        c.stroke(&[(2.0, 5.0), (18.0, 5.0)], 2.0, 0xff00_0000, c.bounds());
        assert_eq!(c.pixel(10, 4), 0xff00_0000);
        assert_eq!(c.pixel(10, 5), 0xff00_0000);
        assert_eq!(c.pixel(10, 2), 0xffff_ffff);
        let mut d = Canvas::new(10, 10);
        d.stroke(&[(5.0, 5.0)], 6.0, 0xff00_0000, d.bounds());
        assert_eq!(d.pixel(5, 5), 0xff00_0000);
        assert_eq!(d.pixel(0, 0), 0xffff_ffff);
    }

    #[test]
    fn a_layer_mixes_what_was_drawn_with_what_was_behind() {
        let mut c = Canvas::new(4, 2);
        let r = c.bounds();
        let mut kept = Vec::new();
        c.open(r, &mut kept);
        c.fill(r, 0xff00_0000);
        c.restore(r, &kept, 128);
        // Half of black over white, as Chrome mixes a layer.
        assert!(c.pixels.iter().all(|&p| p == 0xff7e_7e7e));
        // A pixel that nothing was drawn on stays as it is, with no rounding.
        let mut d = Canvas::new(2, 1);
        d.pixels[0] = 0xff12_3456;
        let mut kept = Vec::new();
        d.open(d.bounds(), &mut kept);
        d.restore(d.bounds(), &kept, 77);
        assert_eq!(d.pixels[0], 0xff12_3456);
    }
}
