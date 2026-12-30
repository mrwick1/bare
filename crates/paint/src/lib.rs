//! Paint: draw the fragments of layout into a pixel buffer, and write the buffer as a PNG.
//!
//! The way in is `Painter::paint` (or `capture` for one picture). It makes a display list from the fragments
//! (`display.rs`), then draws the list into a `Canvas` (`canvas.rs`): solid rectangles for backgrounds and borders, and
//! glyphs from Noto Sans Mono (`glyphs.rs`) for text, at the places and with the widths that layout used. The picture is
//! a plain `[u32]`: a `Vec<u32>` of its own, or the buffer of a window, which paint draws into directly. `png.rs` is the capture for tests and for
//! `bare --paint`.
//!
//! The design, the measurements behind the crates, and the gaps are in `docs/internal/resources.md`, "Paint and pixel capture".

mod analytic;
#[cfg(test)]
mod analytic_tests;
pub mod bars;
mod blur;
pub mod canvas;
mod clipper;
#[cfg(test)]
mod blur_lanes_tests;
#[cfg(test)]
mod canvas_radius_tests;
mod direct;
pub mod display;
pub mod effect;
mod emoji;
pub mod glyphs;
pub mod gradient;
#[cfg(test)]
mod gradient_surface_tests;
#[cfg(test)]
mod mask_color_tests;
pub mod hit;
#[cfg(test)]
mod hit_generated_tests;
#[cfg(test)]
mod hit_nested_fixed_tests;
#[cfg(test)]
mod image_cache_tests;
#[cfg(test)]
mod image_frames_tests;
pub mod layer;
pub mod jpeg;
pub mod png;
#[cfg(test)]
mod png_rows_tests;
pub mod raster2d;
mod resize;
#[cfg(test)]
mod resize_tests;
#[cfg(test)]
mod resize_rows_tests;
mod edges;
mod hair;
mod round;
#[cfg(test)]
mod round_place_tests;
#[cfg(test)]
mod round_tests;
mod shadow;
mod slide;
mod smooth;
mod stroke;
#[cfg(test)]
mod raster2d_tests;
pub mod svg;
mod oklab;
mod wide;

use bare_css::cascade::Styles;
use bare_html::dom::Document;
use bare_layout::font::{self, Face, Units};
use bare_layout::shape;
use bare_html::dom::NodeId;
use bare_layout::fragment::Layout;
use bare_layout::scroll::Areas;
use std::collections::HashMap;
use canvas::{Canvas, IRect, Rim};
use display::{DisplayList, Item};
use glyphs::{FaceId, Glyphs, SUBPIXELS, WEB};

/// How far the page and its scroll containers are scrolled, in CSS pixels (the offset of the top left corner of the content).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Scroll {
    pub x: f32,
    pub y: f32,
    pub nodes: HashMap<NodeId, (f32, f32)>,
}

impl Scroll {
    /// The offset of the scroll container `node`.
    pub fn of(&self, node: NodeId) -> (f32, f32) {
        self.nodes.get(&node).copied().unwrap_or((0.0, 0.0))
    }
}

/// What a scrolled frame needs besides the display list: the offsets, the scroll containers, and whether the page itself has
/// scrollbars (its content is narrower than the window by the vertical bar, and shorter by the horizontal one).
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub scroll: &'a Scroll,
    pub areas: &'a Areas,
    pub bars: (bool, bool),
    /// Draws the text of the field `NodeId` at its `Item::Field` into the canvas: with the glyphs, the clip and the offset in device pixels,
    /// and the device scale.
    pub fields: Option<&'a dyn Fn(NodeId, &mut Canvas, &mut Glyphs, IRect, (i32, i32), f32)>,
}

/// The pixels of the layer backdrop that a `Painter` keeps between two draws (64 KiB).
const KEPT_BACKDROP: usize = 16 << 10;
/// The pixels of the bitmap of a turned box that a `Painter` keeps between two draws (1 MiB).
const KEPT_TURN: usize = 256 << 10;

/// The colors of a gradient row and strip that a `Painter` keeps between two draws (64 KiB).
const KEPT_ROW: usize = 16 << 10;

/// Draws pages. Keep one for many frames: the buffers and the glyph cache stay, so the next paint allocates nothing.
#[derive(Default)]
pub struct Painter {
    pub glyphs: Glyphs,
    pub list: DisplayList,
    /// The clips that are open now: the last one is the one that counts, and it is inside all the others.
    clips: Vec<IRect>,
    /// The layers that are open: the box, the alpha, where the kept backdrop starts in `saved`, and `Canvas::nest` around it.
    layers: Vec<(IRect, u8, usize, gradient::Nest, Vec<IRect>)>,
    saved: Vec<u32>,
    /// The round clips that are open: the pixels they keep, the shape in device pixels, and where the kept pixels start in `saved`.
    /// The last one: a picture comes first in the clip.
    rounds: Vec<(IRect, canvas::Shape, usize, Rim)>,
    /// The bitmaps of turned boxes, to use again (`turned`).
    spare: Vec<Vec<u32>>,
    /// The translations that are open: what to go back to at `PopScroll` and `PopFixed`.
    offsets: Vec<(i32, i32)>,
    /// The pictures of `background-image` and `mask-image` at the size they are drawn (`layer.rs`).
    pub scaled: layer::Scaled,
    /// The colors of one row of a gradient (`gradient.rs`).
    row: Vec<u32>,
    /// Device pixels for each CSS pixel (`set_scale`).
    scale: Scale,
}

/// Device pixels for each CSS pixel: 1 by default, 2 or 1.5 on a HiDPI screen (`docs/internal/design-hidpi.md`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scale(f32);

impl Default for Scale {
    fn default() -> Scale {
        Scale(1.0)
    }
}

/// `v` CSS pixels in device pixels at the scale `s`.
#[inline]
fn px(v: i32, s: f32) -> i32 {
    if s == 1.0 { v } else { (v as f32 * s).round() as i32 }
}

/// `r` in device pixels. Two boxes that touch in CSS pixels touch in device pixels too: each edge goes through `px`.
#[inline]
fn dev(r: IRect, s: f32) -> IRect {
    if s == 1.0 { r } else { IRect { x0: px(r.x0, s), y0: px(r.y0, s), x1: px(r.x1, s), y1: px(r.y1, s) } }
}

/// Give the pixels of `r` outside of `sh` their old colors back. `saved`: those of the corners.
fn uncover(canvas: &mut Canvas, r: IRect, mut saved: &[u32], sh: &canvas::Shape, rim: Rim) {
    for c in sh.corners(r) {
        canvas.restore_outside((c, r), saved, sh, rim);
        saved = &saved[c.area()..];
    }
}

/// The place of the bitmap `<img>` that `items` draw first.
fn first_picture(list: &DisplayList, items: &[Item]) -> Option<IRect> {
    match items.iter().find(|i| !matches!(i, Item::PushClip(_) | Item::PopClip | Item::PushScroll(_))) {
        Some(&Item::Image { r, at }) if !list.images[at as usize].0.2.is_vector() => Some(r),
        _ => None,
    }
}

/// Where `item` draws, if it is a shape or a picture of nothing but shapes. `Canvas::cut` cuts these.
fn drawn_in(st: &mut State, item: Item, s: f32) -> Option<IRect> {
    let list = st.list;
    match item {
        Item::Fill { shape, .. } | Item::Ring { shape, .. } if !list.shapes[shape as usize].is_square() => Some(dev(list.shapes[shape as usize].r, s)),
        Item::Path { at, n, how, .. } => how.bounds(&list.segs[at as usize..(at + n) as usize]).map(|b| dev(display::out_box(b), s)),
        Item::Image { r, at } if list.images[at as usize].0.2.is_vector() => {
            let (bitmap, _, room) = &list.images[at as usize];
            let r = dev(r, s);
            let size = ((r.x1 - r.x0).max(0) as u32, (r.y1 - r.y0).max(0) as u32);
            let small = u64::from(size.0) * u64::from(size.1) <= layer::MAX_TILE;
            let flat = |i: &Item, l: &DisplayList| matches!(i, Item::Poly { .. } | Item::PushClip(_) | Item::PopClip) || effect::is_shape(l, i);
            (small && st.scaled.list(&bitmap.2, size, (room.0 * s, room.1 * s)).is_some_and(|l| l.items.iter().all(|i| flat(i, &l)))).then_some(r)
        }
        _ => None,
    }
}

/// Draw `item` when it is a shape at a corner of the round clips that are open since `base`. Skia multiplies the coverage of the shape and of the
/// clip, and mixes the color once. So the clips end before the shape, and start again after it. False: nothing is drawn.
#[inline(never)]
fn at_corner(st: &mut State, canvas: &mut Canvas, item: Item, off: (i32, i32), clip: IRect, base: usize) -> bool {
    let from = st.layers.last().map_or(0, |l| l.2);
    let open = base + st.rounds[base..].iter().take_while(|r| r.2 < from).count();
    if canvas.cut.is_some() || open == st.rounds.len() || st.rounds[open..].iter().any(|r| matches!(r.3, Rim::Layer(_))) {
        return false;
    }
    let Some(b) = drawn_in(st, item, st.scale) else { return false };
    let b = IRect { x0: b.x0 + off.0, y0: b.y0 + off.1, x1: b.x1 + off.0, y1: b.y1 + off.1 }.intersect(clip);
    if !st.rounds[open..].iter().any(|(r, sh, ..)| sh.corners(*r).any(|c| !c.intersect(b).is_empty())) {
        return false;
    }
    for (r, sh, from, rim) in st.rounds[open..].iter_mut().rev() {
        uncover(canvas, *r, &st.saved[*from..], sh, *rim);
        *rim = Rim::Each;
    }
    let corners = st.rounds[open..].iter().flat_map(|(r, sh, ..)| sh.corners(*r).map(move |c| ((c, *r), sh))).filter(|((c, _), _)| !c.is_empty());
    let corners = corners.map(|(c, sh)| (c.0, canvas.cover_shape(sh, None, c, round::Onto::Clip))).collect();
    canvas.cut = Some(Box::new(canvas::Cut { corners, ..Default::default() }));
    items(st, canvas, &[item], off);
    canvas.cut = None;
    for (r, sh, from, _) in &st.rounds[open..] {
        let mut from = *from;
        for c in sh.corners(*r) {
            canvas.save_over(c, &mut st.saved[from..]);
            from += c.area();
        }
    }
    true
}

/// `sh` in device pixels.
fn dev_shape(sh: &canvas::Shape, s: f32) -> canvas::Shape {
    canvas::Shape { r: dev(sh.r, s), rad: sh.rad.map(|v| v * s), under: sh.under.map(|v| v * s) }
}

impl Painter {
    pub fn new() -> Painter {
        Painter::default()
    }

    /// Draw `scale` device pixels for each CSS pixel. The canvas is in device pixels; the display list stays in CSS pixels.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = Scale(scale);
    }

    /// Paint a page into `canvas`. The whole canvas is drawn again: no part of the old picture stays.
    pub fn paint(&mut self, doc: &Document, styles: &Styles, layout: &Layout, canvas: &mut Canvas) {
        let _observe = bare_observe::process::span("paint", "paint");
        // A sticky box is moved even when the page is not scrolled (`top: 20px` pushes it down): that needs the scroll containers.
        if styles.each().any(|s| s.get(bare_css::values::Property::Position) == bare_css::values::Value::Keyword(bare_css::values::Keyword::Sticky)) {
            let areas = bare_layout::scroll::areas(doc, styles, layout);
            self.build(doc, styles, layout, &areas, (canvas.width, canvas.height));
            self.draw_view(canvas, Some(&View { scroll: &Scroll::default(), areas: &areas, bars: (false, false), fields: None }));
            return;
        }
        self.list.build(doc, styles, layout, (canvas.width, canvas.height));
        self.draw(canvas);
    }

    /// Build the display list of the whole page, for `draw_view`. Call it when the page, its style or its layout changed, not
    /// for a scroll: a scroll only calls `draw_view` again.
    pub fn build(&mut self, doc: &Document, styles: &Styles, layout: &Layout, areas: &Areas, window: (u32, u32)) {
        let view = (window.0.max(areas.page.0.ceil() as u32), window.1.max(areas.page.1.ceil() as u32));
        self.list.build_with(doc, styles, layout, view, Some(areas));
    }

    /// `build` for the part `band` of the page only (page pixels): see `DisplayList::build_band`. `extents` are those of `layout`.
    pub fn build_band(&mut self, doc: &Document, styles: &Styles, layout: &Layout, areas: &Areas, band: IRect, extents: &[[f32; 4]]) {
        self.list.build_band(doc, styles, layout, areas, band, extents);
    }

    /// Draw the display list that `paint` made.
    pub fn draw(&mut self, canvas: &mut Canvas) {
        self.draw_view(canvas, None);
    }

    /// Draw the display list with the scroll offsets of `view`, and the scrollbars of the page.
    pub fn draw_view(&mut self, canvas: &mut Canvas, view: Option<&View>) {
        let _observe = bare_observe::process::span("paint", "draw");
        let Painter { glyphs, list, clips, layers, saved, rounds, offsets, scaled, row, spare, scale } = self;
        let s = scale.0;
        scaled.next_frame();
        bare_html::dom::Pixels::next_frame();
        canvas.pixels.fill(list.background);
        clips.clear();
        layers.clear();
        rounds.clear();
        saved.clear();
        offsets.clear();
        clips.push(canvas.bounds());
        // The translation of what is drawn now: the scroll offsets of the page and of the containers around it.
        let off = view.map_or((0, 0), |v| (-((v.scroll.x * s).round() as i32), -((v.scroll.y * s).round() as i32)));
        let mut st = State { glyphs, list, clips, layers, saved, rounds, offsets, scaled, row, spare, view, scale: s, base: (0, 0), slide: (0.0, 0.0) };
        items(&mut st, canvas, &list.items, off);
        st.saved.shrink_to(KEPT_BACKDROP);
        st.row.clear();
        st.row.shrink_to(KEPT_ROW);
        // A bitmap of a turned box: keep one small one for the next frame.
        st.spare.truncate(1);
        for bitmap in st.spare.iter_mut() {
            bitmap.shrink_to(KEPT_TURN);
        }
        if let Some(v) = view {
            let (w, h) = (canvas.width as i32, canvas.height as i32);
            let all = canvas.bounds();
            let look = bars::Look::new(&v.areas.page_bar, s);
            let bar = look.width;
            if v.bars.0 && v.bars.1 {
                canvas.fill(IRect { x0: w - bar, y0: h - bar, x1: w, y1: h }.intersect(all), look.track);
            }
            if v.bars.0 {
                let strip = IRect { x0: w - bar, y0: 0, x1: w, y1: h - if v.bars.1 { bar } else { 0 } };
                look.draw(canvas, all, strip, true, (h - if v.bars.1 { bar } else { 0 }) as f32, v.areas.page.1.max((h - if v.bars.1 { bar } else { 0 }) as f32), v.scroll.y);
            }
            if v.bars.1 {
                let strip = IRect { x0: 0, y0: h - bar, x1: w - if v.bars.0 { bar } else { 0 }, y1: h };
                look.draw(canvas, all, strip, false, (w - if v.bars.0 { bar } else { 0 }) as f32, v.areas.page.0.max((w - if v.bars.0 { bar } else { 0 }) as f32), v.scroll.x);
            }
        }
    }
}

/// What `items` keeps between its calls: the buffers of the painter, and what it draws from.
struct State<'a, 'v> {
    glyphs: &'a mut Glyphs,
    list: &'a DisplayList,
    /// The clips that are open now: the last one is the one that counts, and it is inside all the others.
    clips: &'a mut Vec<IRect>,
    layers: &'a mut Vec<(IRect, u8, usize, gradient::Nest, Vec<IRect>)>,
    saved: &'a mut Vec<u32>,
    rounds: &'a mut Vec<(IRect, canvas::Shape, usize, Rim)>,
    offsets: &'a mut Vec<(i32, i32)>,
    scaled: &'a mut layer::Scaled,
    row: &'a mut Vec<u32>,
    spare: &'a mut Vec<Vec<u32>>,
    view: Option<&'a View<'v>>,
    /// Device pixels for each CSS pixel.
    scale: f32,
    /// Where the corner of the window is on the canvas: not (0, 0) in the bitmap of an effect.
    base: (i32, i32),
    /// The part of a pixel that a transform moves the items by, in device pixels (`Item::PushSlide`).
    slide: (f32, f32),
}

/// Draw `items` into `canvas`, moved by `off` device pixels. The items are in CSS pixels, and go to device pixels at `st.scale`. The
/// first clip of `st` is the one of `canvas`. A turned box calls it again for its own bitmap.
fn items(st: &mut State, canvas: &mut Canvas, list: &[Item], off: (i32, i32)) {
    if st.slide != (0.0, 0.0) {
        items_at::<true, true>(st, canvas, list, off)
    } else if st.scale == 1.0 {
        items_at::<false, false>(st, canvas, list, off)
    } else {
        items_at::<true, false>(st, canvas, list, off)
    }
}

/// Draw the picture of shapes `px` on the pixels `r`, as an inline `<svg>` is drawn. `off`: where the page starts. False: draw its bitmap.
#[cold]
#[inline(never)]
fn shapes(st: &mut State, canvas: &mut Canvas, px: &bare_html::dom::Pixels, r: IRect, off: (i32, i32), room: (f32, f32), clip: IRect) -> bool {
    let size = ((r.x1 - r.x0).max(0) as u32, (r.y1 - r.y0).max(0) as u32);
    if u64::from(size.0) * u64::from(size.1) > layer::MAX_TILE || st.slide != (0.0, 0.0) {
        return false;
    }
    let far = canvas::opened(clip, canvas.bounds(), canvas.far).intersect(r);
    let clip = clip.intersect(r);
    let vis = clip.intersect(canvas.bounds());
    if vis.is_empty() {
        return true;
    }
    let outer = canvas.nest;
    let nest = gradient::Nest { x: outer.x + r.x0 - off.0, y: outer.y + r.y0 - off.1, from: (outer.from.0 - r.x0 + off.0, outer.from.1 - r.y0 + off.1), ..outer };
    // The same pixels under it give the same pixels each time.
    let part = IRect { x0: vis.x0 - r.x0, y0: vis.y0 - r.y0, x1: vis.x1 - r.x0, y1: vis.y1 - r.y0 };
    if canvas.cut.is_none()
        && let Some(done) = st.scaled.drawn(px, size, room, nest, part)
        && canvas.has(vis, &done.before)
    {
        canvas.put(vis, &done.after);
        return true;
    }
    let before = canvas.cut.is_none().then(|| canvas.under(vis));
    let Some(list) = st.scaled.list(px, size, room) else { return false };
    let State { glyphs, layers, saved, rounds, offsets, scaled, row, spare, .. } = st;
    let mut own = State { glyphs, list: &list, clips: &mut vec![clip], layers, saved, rounds, offsets, scaled, row, spare, view: None, scale: 1.0, base: st.base, slide: (0.0, 0.0) };
    canvas.nest = nest;
    let around = std::mem::replace(&mut canvas.far, far);
    items(&mut own, canvas, &list.items, (r.x0, r.y0));
    (canvas.nest, canvas.far) = (outer, around);
    if let Some(before) = before {
        st.scaled.keep(px, size, room, nest, part, before, canvas.copy(vis));
    }
    true
}

/// `shapes` for a layer that shows one copy of its picture. Chrome makes a bitmap only for a copy that repeats.
#[cold]
#[inline(never)]
fn single(st: &mut State, canvas: &mut Canvas, l: &layer::Layer, r: IRect, off: (i32, i32), clip: IRect) -> bool {
    let (x, y) = (l.origin.0 + off.0, l.origin.1 + off.1);
    let tile = IRect { x0: x, y0: y, x1: x + l.tile.0 as i32, y1: y + l.tile.1 as i32 };
    let within = |a: i32, b: i32, c: i32, d: i32| a <= c && d <= b;
    let one = (!l.repeat.0 || within(tile.x0, tile.x1, r.x0, r.x1)) && (!l.repeat.1 || within(tile.y0, tile.y1, r.y0, r.y1));
    if st.scale != 1.0 || l.part.is_some() || !one {
        return false;
    }
    let (clip, room) = (clip.intersect(r), (l.tile.0 as f32, l.tile.1 as f32));
    if l.color == 0 {
        return shapes(st, canvas, &l.bitmap.2, tile, off, room, clip);
    }
    // A mask: the shapes on pixels of their own, at the same place of the page.
    let vis = clip.intersect(tile).intersect(canvas.bounds());
    if vis.is_empty() {
        return true;
    }
    let by = |r: IRect| IRect { x0: r.x0 - vis.x0, y0: r.y0 - vis.y0, x1: r.x1 - vis.x0, y1: r.y1 - vis.y0 };
    let (w, h) = ((vis.x1 - vis.x0) as usize, (vis.y1 - vis.y0) as usize);
    let mut own = Canvas { nest: canvas.nest, far: by(canvas::opened(clip, canvas.bounds(), canvas.far).intersect(tile)), ..Canvas::from_vec(w as u32, h as u32, vec![0; w * h]) };
    if !shapes(st, &mut own, &l.bitmap.2, by(tile), (off.0 - vis.x0, off.1 - vis.y0), room, by(clip)) {
        return false;
    }
    let (color, width) = (canvas::premul(l.color), canvas.width as usize);
    for (row, y) in own.pixels.chunks_exact(w).zip(vis.y0 as usize..) {
        canvas::lay(&mut canvas.pixels[y * width + vis.x0 as usize..][..w], row.iter().map(|p| smooth::scale(color, p >> 24)));
    }
    true
}

/// `items`. With `SCALED` false the scale is the constant 1, so each map to device pixels folds away. `SLID`: `st.slide` is not zero.
fn items_at<const SCALED: bool, const SLID: bool>(st: &mut State, canvas: &mut Canvas, items: &[Item], mut off: (i32, i32)) {
    let (list, view, s) = (st.list, st.view, if SCALED { st.scale } else { 1.0 });
    let (bounds, base) = (canvas.bounds(), st.rounds.len());
    let mut spacing = (0.0, 0.0);
    let mut each = items.iter();
    let wide = bare_css::wide::any();
    if SLID {
        canvas.by = st.slide;
    }
    while let Some(&item) = each.next() {
        let clip = *st.clips.last().expect("the first clip is the canvas");
        if !SLID && st.rounds.len() > base && at_corner(st, canvas, item, off, clip, base) {
            continue;
        }
        let item = if wide {
            let Some(item) = wide::draw(st, canvas, item, off, clip) else { continue };
            item
        } else {
            item
        };
        let item = if SLID {
            let Some(item) = slide::draw(st, canvas, item, each.as_slice().first(), off, clip) else { continue };
            item
        } else {
            item
        };
        let (tx, ty) = off;
        let at = |r: IRect| {
            let r = dev(r, s);
            IRect { x0: r.x0 + tx, y0: r.y0 + ty, x1: r.x1 + tx, y1: r.y1 + ty }
        };
        let shape = |k: u32| moved(&dev_shape(&list.shapes[k as usize], s), off);
        match item {
            Item::Rect { r, color } => canvas.fill(at(r).intersect(clip), color),
            Item::Edge { r, color, cov } => canvas.fill_part(at(r).intersect(clip), color, cov),
            Item::Fill { shape: k, color } => canvas.fill_shape(&shape(k), color, clip),
            Item::Cut { shape: k, color } => {
                let s = shape(k);
                canvas.soft.push(s.r);
                canvas.fill_shape(&s, color, clip);
                canvas.soft.pop();
            }
            Item::Circle { r, color } => canvas.stroke_circle(at(r), color, clip),
            Item::Side { shape: k, at: from, color } => {
                let mut p: [(f32, f32); 13] = std::array::from_fn(|k| list.points[from as usize + k]);
                p[..12].iter_mut().for_each(|p| *p = (p.0 * s + tx as f32 + canvas.by.0, p.1 * s + ty as f32 + canvas.by.1));
                canvas.fill_side(&shape(k), &shape(k + 1), &p, color, clip)
            }
            Item::Ring { shape: k, color } => canvas.fill_ring(&shape(k), &shape(k + 1), color, clip),
            Item::Shadow { shape: k, color, inset } => canvas.fill_beside(&shape(k), &shape(k + 1), color, inset, clip),
            Item::Cast(k) => {
                let c = &list.casts[k as usize];
                canvas.fill_cast(&c.at(moved(&dev_shape(&c.edge, s), off), s, off), clip);
            }
            Item::Stroke { at: from, n, width, color } => {
                if off == (0, 0) && s == 1.0 {
                    canvas.stroke(&list.points[from as usize..(from + n) as usize], width, color, clip);
                } else {
                    let pts: Vec<(f32, f32)> = list.points[from as usize..(from + n) as usize].iter().map(|&(x, y)| (x * s + tx as f32, y * s + ty as f32)).collect();
                    canvas.stroke(&pts, width * s, color, clip);
                }
            }
            Item::Poly { at: from, n, color, evenodd } if s == 1.0 => canvas.fill_poly_at(&list.points[from as usize..(from + n) as usize], off, evenodd, color, clip),
            Item::Poly { at: from, n, color, evenodd } => {
                let pts: Vec<(f32, f32)> = list.points[from as usize..(from + n) as usize].iter().map(|&(x, y)| (x * s + tx as f32, y * s + ty as f32)).collect();
                canvas.fill_poly_rule(&pts, evenodd, color, clip);
            }
            Item::Path { at: from, n, color, how } => canvas.draw_path(&list.segs[from as usize..(from + n) as usize], how, color, off, s, clip),
            Item::Image { r, at: k } => {
                let (bitmap, _, room) = &list.images[k as usize];
                if !(bitmap.2.is_vector() && shapes(st, canvas, &bitmap.2, at(r), off, (room.0 * s, room.1 * s), clip)) {
                    canvas.draw_image(at(r), clip, &list.images[k as usize], st.scaled)
                }
            }
            Item::Layer { r, at: k } if list.layers[k as usize].bitmap.2.is_vector() && single(st, canvas, &list.layers[k as usize], at(r), off, clip) => {}
            Item::Layer { r, at: k } if s == 1.0 => canvas.draw_layer(at(r), clip, off, &list.layers[k as usize], st.scaled),
            Item::Layer { r, at: k } => {
                let l = &list.layers[k as usize];
                let tile = (((l.tile.0 as f32 * s).round() as u32).max(1), ((l.tile.1 as f32 * s).round() as u32).max(1));
                let l = layer::Layer { tile, origin: (px(l.origin.0, s), px(l.origin.1, s)), part: l.part.map(|p| layer::Part { k: p.k.map(|k| k / f64::from(s)), ..p }), ..l.clone() };
                canvas.draw_layer(at(r), clip, off, &l, st.scaled)
            }
            Item::Gradient { r, at: k } => {
                let g = &list.gradients[k as usize];
                if let Some((from, n, how)) = g.path {
                    std::hint::cold_path();
                    if let Some(c) = canvas.cover_path(&list.segs[from as usize..(from + n) as usize], how, off, s, clip, false) {
                        canvas.draw_gradient(at(r), clip, off, s, g, &list.ramp, gradient::Edge::Cover(&c), st.row);
                    }
                    continue;
                }
                let edge = if g.shape == u32::MAX { gradient::Edge::Box } else { gradient::Edge::Round(shape(g.shape)) };
                canvas.draw_gradient(at(r), clip, off, s, g, &list.ramp, edge, st.row)
            }
            Item::Backdrop { r, sigma } => canvas.blur(at(r).intersect(clip), sigma * s),
            Item::PushLayer { r, alpha } => {
                let whole = at(r);
                let r = whole.intersect(clip).intersect(bounds);
                st.layers.push((r, alpha, st.saved.len(), canvas.nest, std::mem::take(&mut canvas.soft)));
                // A surface (`Builder::surface`) has raster tiles of its own.
                if alpha == 255 {
                    canvas.nest = gradient::Nest::surface(whole);
                }
                if !r.is_empty() {
                    canvas.open(r, st.saved);
                }
            }
            Item::PopLayer => {
                let (r, alpha, from, nest, soft) = st.layers.pop().expect("a layer is open");
                (canvas.nest, canvas.soft) = (nest, soft);
                if !r.is_empty() {
                    canvas.restore(r, &st.saved[from..], alpha);
                }
                st.saved.truncate(from);
            }
            Item::PushRound(k) | Item::PushEdge(k) => {
                // The pixels under the corners are kept; at `PopRound` the ones outside the curve get them back.
                let sh = shape(k);
                let r = round::reach(sh.r, canvas.by).intersect(clip).intersect(bounds);
                let rim = match first_picture(list, each.as_slice()) {
                    _ if matches!(item, Item::PushEdge(_)) => Rim::Layer(canvas.nest),
                    Some(p) => Rim::Picture(at(p)),
                    None => Rim::Each,
                };
                st.rounds.push((r, sh, st.saved.len(), rim));
                match rim {
                    Rim::Layer(nest) => canvas.nest = nest.layer(sh.r, off),
                    // Skia keeps the coverage of whole rows: the clip is soft in each raster tile that has a row of a corner, or the first row.
                    _ => canvas.soft.extend(sh.corners(sh.r).map(|c| IRect { x0: sh.r.x0, x1: sh.r.x1, ..c }).chain([IRect { y1: sh.r.y0 + 1, ..sh.r }])),
                }
                for c in sh.corners(r) {
                    if rim.is_clear(c) { canvas.open(c, st.saved) } else { canvas.save(c, st.saved) }
                }
            }
            Item::PopRound => {
                let (r, sh, from, rim) = st.rounds.pop().expect("a round clip is open");
                match rim {
                    Rim::Layer(nest) => canvas.nest = nest,
                    _ => canvas.soft.truncate(canvas.soft.len() - sh.corners(sh.r).count() - 1),
                }
                uncover(canvas, r, &st.saved[from..], &sh, rim);
                st.saved.truncate(from);
            }
            Item::PushClip(r) => st.clips.push(at(r).intersect(clip)),
            Item::PopClip => {
                st.clips.pop();
            }
            Item::Spacing { letter, word } => spacing = (letter, word),
            Item::Slant => st.glyphs.lean(true),
            Item::Text { x, baseline, size, color, at: from, len, face } => {
                let sp = std::mem::take(&mut spacing);
                text(canvas, &mut *st.glyphs, clip, x * s + tx as f32, px(baseline, s) + ty, size * s, color, face, (sp.0 * s, sp.1 * s), &list.text[from as usize..(from + len) as usize]);
                st.glyphs.lean(false);
                if wide && canvas.cut.as_ref().is_some_and(|c| c.wide.is_some()) {
                    // A cut that has the color only is for this text.
                    canvas.cut = canvas.cut.take().filter(|c| c.path.is_some() || !c.corners.is_empty());
                    canvas.cut.iter_mut().for_each(|c| c.wide = None);
                }
            }
            Item::PushScroll(node) => {
                st.offsets.push(off);
                if let Some(v) = view {
                    let (sx, sy) = v.scroll.of(node);
                    off = (off.0 - (sx * s).round() as i32, off.1 - (sy * s).round() as i32);
                }
            }
            Item::PopScroll | Item::PopSticky | Item::PopAttach => off = st.offsets.pop().expect("a scroll container or a sticky box is open"),
            Item::PushSticky(k) => {
                st.offsets.push(off);
                if let Some(v) = view {
                    let (own, _) = v.areas.stuck(k as usize, (v.scroll.x, v.scroll.y), &|n| v.scroll.of(n));
                    off = (off.0 + (own.0 * s).round() as i32, off.1 + (own.1 * s).round() as i32);
                }
            }
            Item::PushFixed => {
                // A fixed box is cut by the window only, and does not move. The round clips that are open cut what they hold up to here.
                for &(r, sh, from, rim) in st.rounds.iter().rev() {
                    uncover(canvas, r, &st.saved[from..], &sh, rim);
                }
                st.offsets.push(off);
                off = st.base;
                st.clips.push(bounds);
            }
            Item::PopFixed => {
                // The fixed box is now part of what the open round clips keep outside their curve.
                for &(r, sh, mut from, _) in st.rounds.iter() {
                    for c in sh.corners(r) {
                        canvas.save_over(c, &mut st.saved[from..]);
                        from += c.area();
                    }
                }
                st.clips.pop();
                off = st.offsets.pop().expect("a fixed box is open");
            }
            Item::Bars { node, r } => {
                if let Some(a) = view.and_then(|v| v.areas.get(node).map(|a| (v, a))) {
                    let (v, a) = a;
                    let (client, (sx, sy)) = (a.client(), v.scroll.of(node));
                    let look = bars::Look::new(&a.bar, s);
                    let (r, bw) = (at(r), look.width);
                    // The corner, when both bars show.
                    if a.bars.0 && a.bars.1 {
                        canvas.fill(IRect { x0: r.x1 - bw, y0: r.y1 - bw, ..r }.intersect(clip), look.track);
                    }
                    if a.bars.0 {
                        let strip = IRect { x0: r.x1 - bw, y1: r.y1 - if a.bars.1 { bw } else { 0 }, ..r };
                        look.draw(canvas, clip, strip, true, client.1, a.content.1, sy);
                    }
                    if a.bars.1 {
                        let strip = IRect { y0: r.y1 - bw, x1: r.x1 - if a.bars.0 { bw } else { 0 }, ..r };
                        look.draw(canvas, clip, strip, false, client.0, a.content.0, sx);
                    }
                }
            }
            Item::PushTransform { r, at: k, len } => {
                let body = &each.as_slice()[..len as usize];
                each.nth(len as usize);
                // The bitmap of the box has whole pixels: the matrix takes the part of a pixel.
                let ((mut m, home), by) = (list.mats[k as usize], std::mem::take(&mut st.slide));
                if SLID && !bare_css::transform::is_turn(m) && bare_css::transform::is_flat(&m) {
                    (m[4], m[5]) = (m[4] + by.0 / s, m[5] + by.1 / s);
                }
                canvas.by = (0.0, 0.0);
                if !direct::draw(st, canvas, body, (m, home), off, clip) {
                    turned(st, canvas, body, r, m, off, clip, bounds);
                }
                (st.slide, canvas.by) = (by, by);
            }
            Item::PushSlide { x, y, len } => {
                let body = &each.as_slice()[..len as usize];
                each.nth(len as usize);
                let by = st.slide;
                st.slide = (by.0 + x * s, by.1 + y * s);
                canvas.by = st.slide;
                crate::items(st, canvas, body, off);
                (st.slide, canvas.by) = (by, by);
            }
            Item::PopTransform | Item::PopSlide | Item::PopEffect => {}
            Item::PushEffect { r, at: k, len } => {
                let body = &each.as_slice()[..len as usize];
                each.nth(len as usize);
                effect::draw(st, canvas, body, r, k, off, clip);
            }
            Item::BackdropEffect { r, at: k } => effect::backdrop(st, canvas, at(r), k, off, clip),
            Item::PushAttach => {
                st.offsets.push(off);
                off = st.base;
            }
            Item::Field(node) => {
                if let Some(draw) = view.and_then(|v| v.fields) {
                    draw(node, canvas, &mut *st.glyphs, clip, off, s);
                }
            }
            Item::Later(_) => unreachable!("`Later` stays in the scratch lists"),
        }
    }
}

/// Draw the `body` of a box that the matrix `m` turns or flips (`Item::PushTransform`), and put the result on `canvas` where the matrix says. The
/// bitmap of the box (`r`, page pixels) is not empty at first: it holds the pixels that the box will cover, taken back through the matrix. So the box
/// draws over its own backdrop as usual, with no alpha in the bitmap, and each pixel goes to one pixel (`transform::is_turn`). The pixels of
/// `canvas` outside `clip` stay as they are.
#[allow(clippy::too_many_arguments)]
fn turned(st: &mut State, canvas: &mut Canvas, body: &[Item], r: IRect, m: bare_css::transform::Mat, off: (i32, i32), clip: IRect, bounds: IRect) {
    // In device pixels: the box, and the move of the matrix. The turn part does not change with the scale.
    let s = st.scale;
    let (r, m) = if s == 1.0 { (r, m) } else { (dev(r, s), [m[0], m[1], m[2], m[3], m[4] * s, m[5] * s, m[6] / s, m[7] / s, m[8]]) };
    if !bare_css::transform::is_turn(m) {
        return smooth::smooth(st, canvas, body, r, m, off, clip, bounds);
    }
    let (w, h) = ((r.x1 - r.x0) as usize, (r.y1 - r.y0) as usize);
    // A pixel (x, y) of the page goes to the pixel `dest(x, y)` of the canvas. The matrix is whole numbers: a turn, a flip, and a move in pixels.
    // The middle of the pixel goes to a point on a half, so the pixel is the floor: one less when the sign takes the middle down.
    let [a, b, c, d] = [m[0] as i32, m[1] as i32, m[2] as i32, m[3] as i32];
    let (e, f) = (m[4] as i32 + off.0 + if a + c < 0 { -1 } else { 0 }, m[5] as i32 + off.1 + if b + d < 0 { -1 } else { 0 });
    let dest = |x: i32, y: i32| (a * x + c * y + e, b * x + d * y + f);
    let cw = canvas.width as i32;
    // Each row of the bitmap is a straight run of pixels of the canvas: the step is `(a, b)` for a pixel to the right. A run that is
    // inside `inside` has no test for each pixel: both ends are in, and the region is a box.
    let run = |by: usize, inside: IRect| {
        let (x, y) = dest(r.x0, r.y0 + by as i32);
        let (x1, y1) = (x + a * (w as i32 - 1), y + b * (w as i32 - 1));
        let whole = [x, x1].iter().all(|&v| inside.x0 <= v && v < inside.x1) && [y, y1].iter().all(|&v| inside.y0 <= v && v < inside.y1);
        (x, y, whole)
    };
    let mut px = st.spare.pop().unwrap_or_default();
    px.clear();
    px.resize(w * h, 0xffff_ffff);
    let step = (b * cw + a) as isize;
    for by in 0..h {
        let (x, y, whole) = run(by, bounds);
        let row = &mut px[by * w..(by + 1) * w];
        if whole {
            let mut i = (y * cw + x) as isize;
            for p in row {
                *p = canvas.pixels[i as usize];
                i += step;
            }
        } else {
            for (bx, p) in row.iter_mut().enumerate() {
                let (x, y) = (x + a * bx as i32, y + b * bx as i32);
                if bounds.x0 <= x && x < bounds.x1 && bounds.y0 <= y && y < bounds.y1 {
                    *p = canvas.pixels[(y * cw + x) as usize];
                }
            }
        }
    }
    let mut sub = Canvas { width: w as u32, height: h as u32, pixels: canvas::Pixels::Own(px), by: (0.0, 0.0), nest: gradient::Nest::PAGE, soft: Vec::new(), cut: None, far: crate::hair::ALL };
    st.clips.push(sub.bounds());
    items(st, &mut sub, body, (-r.x0, -r.y0));
    st.clips.pop();
    let region = clip.intersect(bounds);
    let px = sub.pixels.into_vec();
    for by in 0..h {
        let (x, y, whole) = run(by, region);
        let row = &px[by * w..(by + 1) * w];
        if whole {
            let mut i = (y * cw + x) as isize;
            for &p in row {
                canvas.pixels[i as usize] = p;
                i += step;
            }
        } else {
            for (bx, &p) in row.iter().enumerate() {
                let (x, y) = (x + a * bx as i32, y + b * bx as i32);
                if region.x0 <= x && x < region.x1 && region.y0 <= y && y < region.y1 {
                    canvas.pixels[(y * cw + x) as usize] = p;
                }
            }
        }
    }
    st.spare.push(px);
}

/// `s` moved by `(dx, dy)` whole pixels.
fn moved(s: &canvas::Shape, (dx, dy): (i32, i32)) -> canvas::Shape {
    canvas::Shape { r: IRect { x0: s.r.x0 + dx, y0: s.r.y0 + dy, x1: s.r.x1 + dx, y1: s.r.y1 + dy }, rad: s.rad, under: s.under }
}

/// Draw one run of text. The letters are `font::width_of` apart, as layout placed them: whole units of 1/1000
/// em, added up, so a line of 1,000 letters ends where layout says. A Malayalam cluster is drawn with its shaped glyphs (`shape.rs`).
#[allow(clippy::too_many_arguments)]
pub fn text(canvas: &mut Canvas, glyphs: &mut Glyphs, clip: IRect, x: f32, baseline: i32, size: f32, color: u32, face: Face, spacing: (f32, f32), run: &str) {
    glyphs.color(color);
    if let Some(chain) = face.chain() {
        return web_text(canvas, glyphs, clip, (x, baseline), size, color, chain, spacing, run);
    }
    // A run with no spacing (nearly all of them) takes the loop that has no spacing in it.
    if spacing == (0.0, 0.0) {
        letters::<false>(canvas, glyphs, clip, x, baseline, size, color, face, spacing, run);
    } else {
        letters::<true>(canvas, glyphs, clip, x, baseline, size, color, face, spacing, run);
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn letters<const SPACED: bool>(canvas: &mut Canvas, glyphs: &mut Glyphs, clip: IRect, x: f32, baseline: i32, size: f32, color: u32, face: Face, (letter, word): (f32, f32), run: &str) {
    // Not even the tallest letter reaches the clip: skip the run.
    if (baseline as f32 + size * 0.4) < clip.y0 as f32 || (baseline as f32 - size * 1.2) > clip.y1 as f32 {
        return;
    }
    let px = font::cut(size) / 1000.0;
    let (mut units, mut extra): (Units, f32) = (0, 0.0);
    // The end of the Malayalam cluster that was drawn last: its other letters were drawn with it.
    let mut cluster = 0;
    for (i, c) in run.char_indices() {
        // A newline or a tab that was kept (`white-space: pre`) is not a letter, and has no width here.
        if c < ' ' || i < cluster {
            continue;
        }
        let shaped = shape::is_malayalam(c).then(|| {
            cluster = shape::cluster_end(run, i);
            shape::shape(face.is_bold(), &run[i..cluster])
        });
        let w = shaped.as_ref().map_or_else(|| font::width_of(face, c), |s| s.width);
        let mut at = x + units as f32 * px;
        units += w;
        // `letter-spacing` comes after each letter, and `word-spacing` after each space (`font::extra`).
        if SPACED {
            at += extra;
            if w != 0 {
                extra += letter;
            }
            if c == ' ' || c == '\u{a0}' {
                extra += word;
            }
        }
        if at > clip.x1 as f32 {
            break;
        }
        if c == ' ' {
            continue;
        }
        if let Some(shaped) = shaped {
            let face_id = 8 + face.is_bold() as FaceId;
            for g in shaped.glyphs.iter() {
                glyph(canvas, glyphs, clip, (at + g.x as f32 * px, baseline - (g.y as f32 * px).round() as i32), size, color, face_id, g.id);
            }
            continue;
        }
        let (face_id, id) = glyphs.glyph(face, c);
        glyph(canvas, glyphs, clip, (at, baseline), size, color, face_id, id);
    }
}

/// A part of a run of a style that names a web family (`web_parts`).
enum WebPart<'t> {
    /// Text of the built-in face.
    Built(&'t str),
    /// A glyph of an instance: the instance, the glyph, and its y in pixels.
    Glyph(u16, u16, f32),
}

/// Give each part of the run to `f` with its x, until `f` gives false. The run is cut where the face changes (`bare_layout::web::run_list`): a
/// run of a web face is shaped again here, with the kerning and the ligatures that layout measured.
fn web_parts<'t>(chain: u16, run: &'t str, x: f32, size: f32, spacing: (f32, f32), mut f: impl FnMut(f32, WebPart<'t>) -> bool) {
    use bare_layout::web::{self, Pick};
    let (letter, word) = spacing;
    let size = font::cut(size);
    let mut at = x;
    let mut shaped = Vec::new();
    for (range, pick) in web::run_list(chain, run) {
        let part = &run[range.clone()];
        let w = web::run_width(chain, run, range, pick) as f32 * size / Face::web(chain).per_em() + font::extra(part, spacing);
        match pick {
            Pick::Built => {
                if !f(at, WebPart::Built(part)) {
                    return;
                }
            }
            Pick::Web(n) => {
                shaped.clear();
                let Some((k, scale)) = web::instance_of(n, |i, _| (size * i.adjust / i.tables.upem() as f32, i.tables.scale(size * i.adjust))) else { continue };
                if web::glyphs_of(n, part, &mut shaped) {
                    // Chrome adds the advances up in 1/65536 px, each one rounded, with the scale of FreeType. That decides which quarter of a
                    // pixel a letter takes when its place is right between two.
                    let (mut pens, mut from) = (0, 0);
                    let (mut extra, mut last) = (0.0, usize::MAX);
                    for g in &shaped {
                        pens += scale.advance(g.x - from);
                        from = g.x;
                        let c = part[g.cluster as usize..].chars().next().unwrap_or(' ');
                        if c < ' ' {
                            continue;
                        }
                        let pen = at + pens as f32 / 65536.0 + extra;
                        if g.cluster as usize != last {
                            last = g.cluster as usize;
                            extra += letter;
                            if c == ' ' || c == '\u{a0}' {
                                extra += word;
                            }
                        }
                        if c != ' ' && !f(pen, WebPart::Glyph(n, g.id, g.y as f32 * k)) {
                            return;
                        }
                    }
                }
            }
        }
        at += w;
    }
}

/// The outline of a run with its pen at `(x, y)`, in the faces and at the places of its letters (a letter that is a picture has none).
pub(crate) fn run_outline(m: &bare_layout::font::Metrics, run: &str, (x, y): (f32, f32), spacing: (f32, f32), slant: bool) -> Vec<analytic::Seg> {
    let mut out = Vec::new();
    let add = |out: &mut Vec<analytic::Seg>, segs: Option<Vec<analytic::Seg>>, x: f32, y: f32| {
        out.extend(segs.into_iter().flatten().map(|mut s| {
            s.each(|p| *p = (p.0 + x, p.1 + y));
            s
        }));
    };
    let built = |out: &mut Vec<analytic::Seg>, face: Face, part: &str, mut x: f32| {
        for (c, w) in font::widths(face, part) {
            add(out, glyphs::outline(face, c, m.size, slant), x, y);
            x += bare_layout::font::Metrics { face, ..*m }.px(w) + if w != 0 { spacing.0 } else { 0.0 } + if c == ' ' || c == '\u{a0}' { spacing.1 } else { 0.0 };
        }
    };
    match m.face.chain() {
        None => built(&mut out, m.face, run, x),
        Some(chain) => web_parts(chain, run, x, m.size, spacing, |x, part| {
            match part {
                WebPart::Built(part) => built(&mut out, m.face.built_in(), part, x),
                WebPart::Glyph(n, id, up) => add(&mut out, glyphs::outline_web(n, id, m.size, slant), x, y - up),
            }
            true
        }),
    }
    out
}

/// Draw a run of a style that names a web family. A part of the built-in face goes through `letters`. Only a run that reaches the clip is shaped.
#[allow(clippy::too_many_arguments)]
#[cold]
fn web_text(canvas: &mut Canvas, glyphs: &mut Glyphs, clip: IRect, (x, baseline): (f32, i32), size: f32, color: u32, chain: u16, spacing: (f32, f32), run: &str) {
    if (baseline as f32 + size * 0.4) < clip.y0 as f32 || (baseline as f32 - size * 1.2) > clip.y1 as f32 {
        return;
    }
    glyphs.web_faces();
    let built = Face::web(chain).built_in();
    let was_slanted = glyphs.leaning();
    let mut now = None;
    web_parts(chain, run, x, size, spacing, |at, part| {
        // The glyphs come from left to right.
        if at > clip.x1 as f32 {
            return false;
        }
        match part {
            WebPart::Built(part) => {
                (now, _) = (None, (glyphs.lean(was_slanted), glyphs.embolden(false)));
                letters_from(canvas, glyphs, clip, at, baseline, size, color, built, spacing, part);
            }
            WebPart::Glyph(n, id, y) => {
                if now != Some(n) {
                    now = Some(n);
                    let (italic, bold) = bare_layout::web::instance_of(n, |i, _| (i.synthetic_italic, i.synthetic_bold)).unwrap_or_default();
                    glyphs.lean(was_slanted && italic);
                    glyphs.embolden(bold);
                }
                glyph(canvas, glyphs, clip, (at, baseline - y.round() as i32), size, color, WEB + n, id);
            }
        }
        true
    });
    glyphs.lean(was_slanted);
    glyphs.embolden(false);
}

/// `text` for a run of a built-in face that starts at `x`.
#[allow(clippy::too_many_arguments)]
fn letters_from(canvas: &mut Canvas, glyphs: &mut Glyphs, clip: IRect, x: f32, baseline: i32, size: f32, color: u32, face: Face, spacing: (f32, f32), run: &str) {
    text(canvas, glyphs, clip, x, baseline, size, color, face, spacing, run);
}

/// Draw one glyph with its pen at `at` (x) on the baseline (y).
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn glyph(canvas: &mut Canvas, glyphs: &mut Glyphs, clip: IRect, (at, baseline): (f32, i32), size: f32, color: u32, face_id: FaceId, id: u16) {
    if id == 0 {
        return;
    }
    // To the nearest quarter of a pixel: Skia adds 1/8 and cuts.
    let at = at + 0.5 / SUBPIXELS;
    let whole = at.floor();
    let e = glyphs.get(face_id, id, size, ((at - whole) * SUBPIXELS) as u8);
    if e.w > 0 {
        canvas.mask((whole as i32 + e.left as i32, baseline + e.top as i32), (e.w as usize, e.h as usize), glyphs.mask(e), color, clip);
    } else if e.h > 0 {
        canvas.color_glyph((whole as i32, baseline), glyphs.picture(e), color >> 24, clip);
    }
}

/// Paint a page into a new canvas of `width` by `height` pixels, with a new `Painter`. For one picture: a test, a
/// capture. A window keeps its `Painter` and draws into its own buffer (`Canvas::over`).
pub fn capture(doc: &Document, styles: &Styles, layout: &Layout, width: u32, height: u32) -> Canvas<'static> {
    let mut canvas = Canvas::new(width, height);
    Painter::new().paint(doc, styles, layout, &mut canvas);
    canvas
}
