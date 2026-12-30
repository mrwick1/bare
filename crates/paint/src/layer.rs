//! Images of a box: `background-image` and `mask-image`.
//!
//! The builder (`display.rs`) turns the style of a box into a `Layer`: the picture, the size of one tile, where the first tile starts and
//! whether it repeats along each axis. `Canvas::draw_layer` draws it. A layer with a `color` is a mask: the color shows through the alpha
//! of the picture. A layer with no color draws the picture.
//!
//! The picture is scaled to the size of the tile once (`resize.rs`). `Scaled` keeps the result by (picture, size), so a frame that draws the
//! same icon again scales nothing. The cache holds at most `MAX_BYTES`. When it is full, what the frame before did not use goes; what this
//! frame uses stays (a picture that finds no room is made again at each frame, from its source).
//!
//! The picture of an `<img>` drawn smaller than its source is kept the same way (`Scaled::kept`, and `Scaled::nearest` for `sharp`), and so the
//! source pixels are not needed after the first frame: a picture that is kept as its file (`Pixels::file`) lets them go (`Pixels::release`).

use crate::canvas::{Canvas, IRect, lay, premul};
use crate::gradient::Nest;
use crate::resize::{Axis, level, pre, resize, resize_rows};
use crate::smooth::scale;
use bare_css::cascade::Pictures;
use bare_css::values::{Keyword, Length, Property, Value};
use bare_html::dom::Bitmap;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The largest tile, in pixels (4 bytes each when scaled). A larger one is not drawn.
pub const MAX_TILE: u64 = 4 << 20;
/// What the cache of scaled pictures holds, at most, in bytes: the old limit of the decoded pictures of a page (`BUDGET` in `bare/src/images.rs`).
/// A picture is scaled to a size smaller than its source, so a page that the old limit let show fits here. The largest tile fits four times.
const MAX_BYTES: usize = 64 << 20;
/// The number of pictures that the cache holds, at most.
const MAX_ENTRIES: usize = 256;
/// How many pictures of shapes keep their items.
const MAX_LISTS: usize = 64;

/// One image of a box.
#[derive(Debug, Clone)]
pub struct Layer {
    pub bitmap: Bitmap,
    /// The size of one tile, in pixels.
    pub tile: (u32, u32),
    /// Where the tile with index (0, 0) starts, in page pixels.
    pub origin: (i32, i32),
    /// Does the picture repeat along x, and along y?
    pub repeat: (bool, bool),
    /// 0: draw the picture. Else `0xAARRGGBB`: draw this color where the picture has alpha.
    pub color: u32,
    /// One copy fills the rectangle of the item: the part of the picture that it shows. Then `tile`, `origin` and `repeat` have no use.
    pub part: Option<Part>,
}

/// The part of a picture that fills a rectangle, for x and for y.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    /// The pixels of the picture for one pixel of the place.
    pub k: [f64; 2],
    /// The place in the picture of the top left corner.
    pub from: [f64; 2],
}

/// A length cut to 1/64 pixel, as the layout units of Chrome.
fn cut(x: f64) -> f64 {
    (x * 64.0 + 1e-6_f64.copysign(x)).trunc() / 64.0
}

/// The place where one copy of a picture is enough, and the part of the picture for it: Chrome draws such a picture with one call, from the
/// part that the box has before its edges go to whole pixels. `None`: the picture repeats, or it is at its own size on whole pixels.
/// `tile`: the size of a copy. `at`: the position of the copy on an axis, from the free space. `area`: the
/// positioning area, and `loose`: the painted box, both `[x0, y0, x1, y1]` before the snap. `to`: the painted box in whole pixels.
pub(crate) fn one(image: &Bitmap, tile: (f64, f64), at: impl Fn(usize, f32) -> f32, repeat: (bool, bool), area: [f64; 4], loose: [f64; 4], to: IRect) -> Option<(IRect, Part)> {
    if image.2.is_vector() {
        return None;
    }
    let (image, tile, repeat) = ([f64::from(image.0), f64::from(image.1)], [cut(tile.0), cut(tile.1)], [repeat.0, repeat.1]);
    let (snapped, mut place, mut part) = ([to.x0, to.y0, to.x1, to.y1], [0; 4], Part { k: [1.0; 2], from: [0.0; 2] });
    for i in 0..2 {
        if tile[i] <= 0.0 {
            return None;
        }
        let (a, b) = (loose[i], loose[i + 2]);
        let mut start = area[i] + cut(f64::from(at(i, (area[i + 2] - area[i] - tile[i]) as f32)));
        let (mut from, mut end) = (a, b);
        (place[i], place[i + 2]) = (snapped[i], snapped[i + 2]);
        if repeat[i] {
            start -= ((start - a) / tile[i]).ceil() * tile[i];
            if start + tile[i] < b {
                return None;
            }
        } else {
            if start > a {
                (from, place[i]) = (start, start.round() as i32);
            }
            if start + tile[i] < b {
                (end, place[i + 2]) = (start + tile[i], (start + tile[i]).round() as i32);
            }
        }
        let k = image[i] / tile[i];
        part.k[i] = (end - from) * k / f64::from((place[i + 2] - place[i]).max(1));
        part.from[i] = (from - start) * k;
    }
    let own = part.k == [1.0; 2] && part.from.iter().all(|v| v.fract() == 0.0);
    (!own).then_some((IRect { x0: place[0], y0: place[1], x1: place[2], y1: place[3] }, part))
}

/// The start of a gradient on an axis, and how much of its last pixel it covers. Chrome puts the start on a whole pixel and keeps the length:
/// a tile of 10.6 px has 0.6 of its eleventh pixel. `side`: the length of the tile, `None` for all of the area. `at`: the position from the
/// free room. `loose`: the positioning area before the snap, `whole`: in whole pixels.
pub(crate) fn last(side: Option<f32>, repeat: bool, at: impl Fn(f32) -> f32, loose: (f64, f64), whole: (i32, i32)) -> Option<(i32, u8)> {
    let room = cut(loose.1 - loose.0);
    let side = side.map_or(room, |s| cut(f64::from(s)));
    let all = side == room;
    if repeat && !all {
        return None;
    }
    // A tile as large as the area goes to whole pixels with it. The free room does not.
    let side = if all { f64::from(whole.1 - whole.0) } else { side };
    let off = cut(f64::from(at((room - side) as f32)));
    let (from, len) = if off > 0.0 { ((loose.0 + off).round() as i32, side) } else { (whole.0 + off.round() as i32, side + off) };
    let less = len.round() - len;
    Some((from, if less > 0.0 { ((1.0 - less) * 256.0).round().min(255.0) as u8 } else { 255 }))
}

/// The pictures that were scaled, by (the pixels of the picture, width, height, the bits of the room of a picture of shapes, or `NEAREST`).
type Key = (usize, u32, u32, [u32; 2]);
/// The mark of a picture scaled with the nearest pixels: no room has these bits.
const NEAREST: [u32; 2] = [u32::MAX; 2];
type ListEntry = (bare_html::dom::PixelsId, Option<Rc<crate::display::DisplayList>>);
/// The picture (its identity only: a picture that the page dropped frees its file), the result (premultiplied), the frame that used it last.
type ScaledEntry = (bare_html::dom::PixelsId, Arc<[u32]>, u64);

/// The pixels before and after a picture of shapes was drawn. The next frame often has the same ones before.
pub(crate) struct Drawn {
    /// The key holds its address.
    px: bare_html::dom::PixelsId,
    /// The frame that used it last.
    frame: u64,
    pub before: Under,
    pub after: Vec<u32>,
}

impl Drawn {
    fn pixels(&self) -> usize {
        self.after.len() + self.before.len()
    }
}

/// What was under a picture: one color, or other pixels.
#[derive(PartialEq)]
pub(crate) enum Under {
    Flat(u32),
    Pixels(Vec<u32>),
}

impl Under {
    fn len(&self) -> usize {
        if let Under::Pixels(p) = self { p.len() } else { 0 }
    }
}

fn key(px: &bare_html::dom::Pixels, (w, h): (u32, u32), room: (f32, f32)) -> Key {
    (px.addr(), w, h, [room.0.to_bits(), room.1.to_bits()])
}

#[derive(Default)]
pub struct Scaled {
    map: HashMap<Key, ScaledEntry>,
    /// The bytes of `map` and `drawn`.
    bytes: usize,
    /// The number of the frame that draws now (`next_frame`).
    frame: u64,
    /// The items of pictures of shapes, by the same key.
    lists: HashMap<Key, ListEntry>,
    /// The pixels of pictures of shapes as the page has them, by the same key, the place on the page and the part that shows.
    drawn: HashMap<(Key, Nest, IRect), Drawn>,
    /// How many pictures were scaled (not found in `map`): a test reads it.
    pub made: usize,
}

impl Scaled {
    /// A new frame starts. What the frames before it used, and this one does not, goes when the cache is full.
    pub fn next_frame(&mut self) {
        self.frame += 1;
    }

    /// The pixels of `bitmap` at `w` by `h`, premultiplied, kept for the next frame when there is room (else made again at the next one). Empty
    /// when the source is not `bitmap.0` by `bitmap.1` pixels. A picture of shapes is drawn at this size and its source is not read.
    pub fn get(&mut self, bitmap: &Bitmap, w: u32, h: u32) -> Arc<[u32]> {
        self.get_in(bitmap, w, h, (w as f32, h as f32))
    }

    /// `get` for a picture of shapes that has the `room` before its sides went to whole pixels.
    pub fn get_in(&mut self, bitmap: &Bitmap, w: u32, h: u32, room: (f32, f32)) -> Arc<[u32]> {
        self.kept_in(bitmap, w, h, room).unwrap_or_else(|| {
            let small = small(bitmap, (w, h));
            let src = if small.is_some() || bitmap.2.is_vector() { Arc::default() } else { bitmap.2.shared() };
            smooth(bitmap, small, src, (w, h), room)
        })
    }

    /// `get`, but `None` when the cache has no room for the result that this frame did not use, and then nothing is made.
    pub fn kept(&mut self, bitmap: &Bitmap, w: u32, h: u32) -> Option<Arc<[u32]>> {
        self.kept_in(bitmap, w, h, (w as f32, h as f32))
    }

    fn kept_in(&mut self, bitmap: &Bitmap, w: u32, h: u32, room: (f32, f32)) -> Option<Arc<[u32]>> {
        let key = key(&bitmap.2, (w, h), room);
        if let Some(px) = self.found(&key) {
            return Some(px);
        }
        self.room(w as usize * h as usize).then(|| {
            // A picture that is drawn at one size only needs no whole decode. The box of the others changes, and they keep their pixels (`make`).
            if !bitmap.2.is_ready()
                && !self.map.keys().any(|k| k.0 == key.0)
                && let Some(px) = resize_rows((bitmap.0, bitmap.1), (w, h), |each| bitmap.2.rows(each))
            {
                return self.make(key, bitmap, false, |_| px.into());
            }
            let small = small(bitmap, (w, h));
            self.make(key, bitmap, small.is_none() && !bitmap.2.is_vector(), |src| smooth(bitmap, small, src, (w, h), room))
        })
    }

    /// The pixels of `bitmap` at `w` by `h`, each the nearest source pixel (`Canvas::draw_image` with `sharp`), premultiplied. Empty when the
    /// source is not `bitmap.0` by `bitmap.1` pixels, and then nothing is kept. `None` when the cache has no room for them that this frame did
    /// not use: the caller draws from the source pixels.
    pub fn nearest(&mut self, bitmap: &Bitmap, w: u32, h: u32) -> Option<Arc<[u32]>> {
        let key = (bitmap.2.addr(), w, h, NEAREST);
        if let Some(px) = self.found(&key) {
            return Some(px);
        }
        self.room(w as usize * h as usize).then(|| self.make(key, bitmap, true, |src| pick(&src, bitmap.0, bitmap.1, w, h)))
    }

    fn found(&mut self, key: &Key) -> Option<Arc<[u32]>> {
        let e = self.map.get_mut(key)?;
        e.2 = self.frame;
        Some(e.1.clone())
    }

    /// Is there room for so many pixels? The entries that this frame did not use go for them, all at once.
    fn room(&mut self, pixels: usize) -> bool {
        let fits = |s: &Scaled| s.map.len() + s.drawn.len() < MAX_ENTRIES && s.bytes + pixels * 4 <= MAX_BYTES;
        if !fits(self) {
            let frame = self.frame;
            self.map.retain(|_, e| e.2 == frame && e.0.alive());
            self.drawn.retain(|_, e| e.frame == frame && e.px.alive());
            self.bytes = 4 * (self.map.values().map(|e| e.1.len()).sum::<usize>() + self.drawn.values().map(Drawn::pixels).sum::<usize>());
        }
        fits(self)
    }

    /// Make the result with `scale`, which reads the source when `read` is set, and keep it.
    fn make(&mut self, key: Key, bitmap: &Bitmap, read: bool, scale: impl FnOnce(Arc<[u32]>) -> Arc<[u32]>) -> Arc<[u32]> {
        // The result is all that this size needs: a picture kept as its file lets the source go. Not when another size of it was drawn: its box
        // changes size (an animation), and the next frame needs the source again. The list of kept pixels bounds those. A source that is not in
        // the list is read and not put there: it would only push out pixels that wait for their first paint.
        let other = self.map.keys().any(|k| k.0 == key.0);
        let src = match (read, other) {
            (false, _) => Arc::default(),
            (true, true) => bitmap.2.shared(),
            (true, false) => bitmap.2.read(),
        };
        let px = scale(src);
        if !other {
            bitmap.2.release();
        }
        if px.is_empty() {
            return px;
        }
        self.bytes += px.len() * 4;
        self.made += 1;
        // The id keeps the address in the key for this picture and no other.
        self.map.insert(key, (bitmap.2.id(), px.clone(), self.frame));
        px
    }

    /// The picture of shapes `px` as it was drawn at the place `at` of the page, where `part` of it shows.
    pub(crate) fn drawn(&mut self, px: &bare_html::dom::Pixels, size: (u32, u32), room: (f32, f32), at: Nest, part: IRect) -> Option<&Drawn> {
        let e = self.drawn.get_mut(&(key(px, size, room), at, part))?;
        e.frame = self.frame;
        Some(e)
    }

    /// Keep the pixels for `drawn`, if there is room.
    pub(crate) fn keep(&mut self, px: &bare_html::dom::Pixels, size: (u32, u32), room: (f32, f32), at: Nest, part: IRect, before: Under, after: Vec<u32>) {
        let new = Drawn { px: px.id(), frame: self.frame, before, after };
        let n = new.pixels();
        if self.room(n) {
            self.bytes += n * 4;
            if let Some(old) = self.drawn.insert((key(px, size, room), at, part), new) {
                self.bytes -= old.pixels() * 4;
            }
        }
    }

    /// The items that draw the picture of shapes `px` on `w` by `h` pixels. `None`: it is not one, or its text is not an SVG file.
    pub(crate) fn list(&mut self, px: &bare_html::dom::Pixels, size: (u32, u32), room: (f32, f32)) -> Option<Rc<crate::display::DisplayList>> {
        let text = px.text()?;
        let key = key(px, size, room);
        if let Some((_, list)) = self.lists.get(&key) {
            return list.clone();
        }
        if self.lists.len() >= MAX_LISTS {
            self.lists.clear();
        }
        let list = crate::svg::picture(text, size, room).map(Rc::new);
        self.lists.insert(key, (px.id(), list.clone()));
        list
    }
}

/// The halved picture that a place of `d` pixels takes its colors from, when the file of `bitmap` gives it (a JPEG), and its size.
fn small(bitmap: &Bitmap, d: (u32, u32)) -> Option<(Arc<[u32]>, (u32, u32))> {
    let size = (bitmap.0, bitmap.1);
    let times = level(size, d);
    let px = if times > 0 { bitmap.2.halved(times)? } else { return None };
    Some((px, (size.0 >> times, size.1 >> times)))
}

/// `bitmap` at `w` by `h`, premultiplied, as `resize` makes it. `small`: what the function of that name gives. `src`: the pixels of the picture,
/// not read when there is a small one, and for a picture of shapes.
fn smooth(bitmap: &Bitmap, small: Option<(Arc<[u32]>, (u32, u32))>, src: Arc<[u32]>, (w, h): (u32, u32), room: (f32, f32)) -> Arc<[u32]> {
    // A JPEG has no alpha.
    if let Some((px, size)) = small {
        return if size == (w, h) { px } else { resize(&px, size, (w, h)).into() };
    }
    if let Some(mut px) = bitmap.2.at(w, h, room) {
        px.iter_mut().for_each(|p| *p = pre(*p));
        return px.into();
    }
    if src.len() != bitmap.0 as usize * bitmap.1 as usize {
        return Arc::default();
    }
    resize(&src, (bitmap.0, bitmap.1), (w, h)).into()
}

/// `src` (`sw` by `sh`) at `dw` by `dh`, each pixel the one that `Canvas::draw_image` takes with `sharp`: the source pixel at the middle of it.
fn pick(src: &[u32], sw: u32, sh: u32, dw: u32, dh: u32) -> Arc<[u32]> {
    if src.len() != sw as usize * sh as usize {
        return Arc::default();
    }
    let col = |x: u32| ((u64::from(x) * 2 + 1) * u64::from(sw) / (u64::from(dw) * 2)) as usize;
    let mut out = Vec::with_capacity(dw as usize * dh as usize);
    for y in 0..dh {
        let sy = ((u64::from(y) * 2 + 1) * u64::from(sh) / (u64::from(dh) * 2)) as usize;
        let row = &src[sy * sw as usize..(sy + 1) * sw as usize];
        out.extend((0..dw).map(|x| pre(row[col(x)])));
    }
    out.into()
}

/// The properties of a kind of layer.
#[derive(Clone, Copy)]
pub struct Props {
    pub size: [Property; 2],
    pub position: [Property; 2],
    pub repeat: Property,
}

pub const BACKGROUND: Props = Props {
    size: [Property::BackgroundSizeX, Property::BackgroundSizeY],
    position: [Property::BackgroundPositionX, Property::BackgroundPositionY],
    repeat: Property::BackgroundRepeat,
};

pub const MASK: Props = Props {
    size: [Property::MaskSizeX, Property::MaskSizeY],
    position: [Property::MaskPositionX, Property::MaskPositionY],
    repeat: Property::MaskRepeat,
};

/// The longest side of a tile, in pixels.
const MAX_SIDE: f32 = 16_777_216.0;

/// The size, the start and the repeat of a tile.
pub type Tile = ((u32, u32), (i32, i32), (bool, bool));

/// The size of the tile, the start of the first tile and the repeat of a picture of `image` pixels in `area` (the positioning area), from
/// the style. `None` when the tile is empty or too large to draw.
/// `natural`: the picture has a size of its own. A gradient does not: `image` is the area, and a side that is `auto` is the side of the area.
pub fn geometry(set: &Pictures, p: Props, image: (u32, u32), area: IRect, natural: bool) -> Option<Tile> {
    let image = (image.0 as f32, image.1 as f32);
    let (aw, ah) = ((area.x1 - area.x0) as f32, (area.y1 - area.y0) as f32);
    let (cover, sides) = size_of(set, p, (aw, ah), natural);
    let (tw, th) = fit(cover, sides, image, (aw, ah), natural)?;
    let at = |i: usize, free: f32| len(set.get(p.position[i]), free).unwrap_or(0.0).round() as i32;
    Some(((tw as u32, th as u32), (area.x0 + at(0, aw - tw), area.y0 + at(1, ah - th)), repeat_of(set, p)))
}

/// `one` for the picture `image` of a style with one picture. `area` and `to` are the positioning area and the painted box in whole pixels,
/// each with the same box before the snap.
pub(crate) fn single(set: &Pictures, p: Props, image: &Bitmap, area: (IRect, [f64; 4]), to: (IRect, [f64; 4])) -> Option<(IRect, Part)> {
    let size = ((area.0.x1 - area.0.x0) as f32, (area.0.y1 - area.0.y0) as f32);
    let (cover, sides) = size_of(set, p, size, true);
    let tile = exact(cover, sides, (image.0 as f32, image.1 as f32), size, true);
    one(image, tile, |i, free| len(set.get(p.position[i]), free).unwrap_or(0.0), repeat_of(set, p), area.1, to.1, to.0)
}

/// A length against `base`; `None` for `auto`.
pub(crate) fn len(v: Value, base: f32) -> Option<f32> {
    match v {
        Value::Length(Length::Px(x)) => Some(x),
        Value::Length(Length::Percent(x)) => Some(x * base / 100.0),
        Value::Length(Length::Calc(i)) => {
            let (px, pct) = bare_css::cascade::picture_calc(i);
            Some(px + pct * base / 100.0)
        }
        _ => None,
    }
}

/// The size of a picture in an area of `a` pixels: `cover` (true) or `contain` (false), or the two sides.
fn size_of(set: &Pictures, p: Props, a: (f32, f32), natural: bool) -> (Option<bool>, (Option<f32>, Option<f32>)) {
    let (sx, sy) = (set.get(p.size[0]), set.get(p.size[1]));
    let cover = match sx {
        Value::Keyword(Keyword::Cover) if natural => Some(true),
        Value::Keyword(Keyword::Contain) if natural => Some(false),
        _ => None,
    };
    (cover, (len(sx, a.0), len(sy, a.1)))
}

fn repeat_of(set: &Pictures, p: Props) -> (bool, bool) {
    match set.get(p.repeat) {
        Value::Keyword(Keyword::NoRepeat) => (false, false),
        Value::Keyword(Keyword::RepeatX) => (true, false),
        Value::Keyword(Keyword::RepeatY) => (false, true),
        _ => (true, true),
    }
}

/// The size of a tile, in whole pixels: `cover` (true) or `contain` (false), or the two `sides` (`None` for `auto`), of a picture of `image` pixels in
/// an area of `area` pixels. `None` when it is empty or too large to draw.
pub(crate) fn fit(cover: Option<bool>, sides: (Option<f32>, Option<f32>), (iw, ih): (f32, f32), (aw, ah): (f32, f32), natural: bool) -> Option<(f32, f32)> {
    if iw < 1.0 || ih < 1.0 {
        return None;
    }
    let (w, h) = exact(cover, sides, (iw, ih), (aw, ah), natural);
    let (w, h) = (w as f32, h as f32);
    // A gradient has no size limit of its own. The clamp keeps the pixel math inside `i32`.
    let (tw, th) = (w.round().clamp(0.0, MAX_SIDE), h.round().clamp(0.0, MAX_SIDE));
    let small = !natural || (tw as u64) * (th as u64) <= MAX_TILE && tw <= 65536.0 && th <= 65536.0;
    (tw >= 1.0 && th >= 1.0 && small).then_some((tw, th))
}

/// The size of a tile, as `fit`, before it goes to whole pixels.
pub(crate) fn exact(cover: Option<bool>, sides: (Option<f32>, Option<f32>), (iw, ih): (f32, f32), (aw, ah): (f32, f32), natural: bool) -> (f64, f64) {
    let (iw, ih, aw, ah) = (f64::from(iw), f64::from(ih), f64::from(aw), f64::from(ah));
    match (cover, (sides.0.map(f64::from), sides.1.map(f64::from))) {
        (Some(cover), _) if (aw * ih > ah * iw) == cover => (aw, aw * ih / iw),
        (Some(_), _) => (ah * iw / ih, ah),
        (_, (Some(w), Some(h))) => (w, h),
        (_, (Some(w), None)) => (w, if natural { w * ih / iw } else { ih }),
        (_, (None, Some(h))) => (if natural { h * iw / ih } else { iw }, h),
        _ => (iw, ih),
    }
}

impl Canvas<'_> {
    /// Draw `layer` inside `r` and `clip`, moved by `off`. Not inline: the loop that draws a display list is hot, and a page with no
    /// background image or mask never gets here.
    #[inline(never)]
    pub fn draw_layer(&mut self, r: IRect, clip: IRect, off: (i32, i32), l: &Layer, scaled: &mut Scaled) {
        let vis = crate::round::reach(r, self.by).intersect(clip).intersect(self.bounds());
        if let Some(p) = l.part {
            return self.draw_part(r, vis, l, p, scaled);
        }
        let (tw, th) = (l.tile.0 as i32, l.tile.1 as i32);
        let (ox, oy) = (l.origin.0 + off.0, l.origin.1 + off.1);
        // Without a repeat, the picture is the one tile.
        let xs = if l.repeat.0 { (vis.x0, vis.x1) } else { (vis.x0.max(ox), vis.x1.min(ox + tw)) };
        let ys = if l.repeat.1 { (vis.y0, vis.y1) } else { (vis.y0.max(oy), vis.y1.min(oy + th)) };
        let own = l.tile == (l.bitmap.0, l.bitmap.1);
        if vis.is_empty() || xs.0 >= xs.1 || ys.0 >= ys.1 {
            return;
        }
        let px = if own { l.bitmap.2.shared() } else { scaled.get(&l.bitmap, l.tile.0, l.tile.1) };
        // A source that is not the size of the picture (a failed decode) draws nothing.
        if px.len() != tw as usize * th as usize {
            return;
        }
        let w = self.width as usize;
        // The tile column of the first pixel; it goes up by one for each pixel and wraps.
        let tx0 = (xs.0 - ox).rem_euclid(tw) as usize;
        let color = premul(l.color);
        for y in ys.0..ys.1 {
            let row = &px[((y - oy).rem_euclid(th) * tw) as usize..][..tw as usize];
            let dst = &mut self.pixels[y as usize * w + xs.0 as usize..y as usize * w + xs.1 as usize];
            let src = row[tx0..].iter().chain(row.iter().cycle()).copied();
            match (l.color, own) {
                (0, true) => lay(dst, src.map(pre)),
                (0, false) => lay(dst, src),
                _ => lay(dst, src.map(|p| scale(color, p >> 24))),
            }
        }
    }

    /// Fill the pixels `vis` of the place `r` with a part of the picture of `l`. The pixels come from the picture, or from a halved one that
    /// `scaled` keeps: a big picture at a new size on each frame makes no copy.
    fn draw_part(&mut self, r: IRect, vis: IRect, l: &Layer, p: Part, scaled: &mut Scaled) {
        let size = (l.bitmap.0, l.bitmap.1);
        if vis.is_empty() {
            return;
        }
        let side = |s: u32, k: f64| (f64::from(s) / k).round().max(1.0) as u32;
        let shapes = l.bitmap.2.is_vector();
        let to = (side(size.0, p.k[0]), side(size.1, p.k[1]));
        let from = if shapes { to } else { crate::resize::level_size(size, to) };
        let small = (shapes || from != size).then(|| scaled.get(&l.bitmap, from.0, from.1));
        // The halved picture, or the picture itself: a source that is not the size of the picture (a failed decode) draws nothing.
        let whole = small.is_none().then(|| l.bitmap.2.shared());
        let src: &[u32] = small.as_deref().or(whole.as_deref()).unwrap_or_default();
        if src.len() != from.0 as usize * from.1 as usize {
            return;
        }
        let axis = |s: u32, all: u32, i: usize, place: (f32, f32), vis: (i32, i32)| {
            let part = f64::from(s) / f64::from(all);
            let from = p.from[i] * part;
            Axis::drawn(s, (from, from + p.k[i] * part * f64::from(place.1 - place.0)), place, vis, i == 0)
        };
        let by = self.by;
        let ax = axis(from.0, size.0, 0, (r.x0 as f32 + by.0, r.x1 as f32 + by.0), (vis.x0, vis.x1));
        let ay = axis(from.1, size.1, 1, (r.y0 as f32 + by.1, r.y1 as f32 + by.1), (vis.y0, vis.y1));
        let (color, w) = (premul(l.color), self.width as usize);
        let rows = self.pixels[vis.y0 as usize * w..vis.y1 as usize * w].chunks_exact_mut(w).map(|row| &mut row[vis.x0 as usize..vis.x1 as usize]);
        let pre = |q| if small.is_some() { q } else { pre(q) };
        let mut line = Vec::new();
        for (two, row) in ay.rows(src, from.0 as usize).zip(rows) {
            let px = ax.row(two, &mut line, pre).1;
            if l.color == 0 { lay(row, px) } else { lay(row, px.map(|q| scale(color, q >> 24))) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(w: u32, h: u32, px: u32) -> Bitmap {
        (w, h, vec![px; (w * h) as usize].into())
    }

    #[test]
    fn a_cache_hit_scales_nothing() {
        let b: Bitmap = (2, 1, vec![0xffff_0000, 0].into());
        let mut cache = Scaled::default();
        let first = cache.get(&b, 4, 1);
        let again = cache.get(&b, 4, 1);
        assert_eq!((cache.made, Arc::ptr_eq(&first, &again)), (1, true));
    }

    #[test]
    fn tiles_repeat_and_a_mask_shows_the_color() {
        let mut cache = Scaled::default();
        let mut c = Canvas::new(8, 4);
        let l = Layer { bitmap: bitmap(2, 2, 0xff00_ff00), tile: (2, 2), origin: (1, 1), repeat: (true, false), color: 0, part: None };
        c.draw_layer(IRect { x0: 0, y0: 0, x1: 8, y1: 4 }, c.bounds(), (0, 0), &l, &mut cache);
        // Repeats along x in both directions from x = 1, and stays on rows 1 and 2.
        assert_eq!([c.pixel(0, 1), c.pixel(1, 1), c.pixel(7, 2), c.pixel(1, 0), c.pixel(1, 3)], [0xff00_ff00, 0xff00_ff00, 0xff00_ff00, 0xffff_ffff, 0xffff_ffff]);
        // A mask: the color where the picture has alpha, nothing where it has none.
        let mut c = Canvas::new(4, 1);
        let l = Layer { bitmap: (2, 1, vec![0xff00_0000, 0x0000_0000].into()), tile: (2, 1), origin: (0, 0), repeat: (false, false), color: 0xffff_0000, part: None };
        c.draw_layer(IRect { x0: 0, y0: 0, x1: 4, y1: 1 }, c.bounds(), (0, 0), &l, &mut cache);
        assert_eq!([c.pixel(0, 0), c.pixel(1, 0), c.pixel(2, 0)], [0xffff_0000, 0xffff_ffff, 0xffff_ffff]);
    }
}
