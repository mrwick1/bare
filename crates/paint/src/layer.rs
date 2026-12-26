//! Images of a box: `background-image` and `mask-image`.
//!
//! The builder (`display.rs`) turns the style of a box into a `Layer`: the picture, the size of one tile, where the first tile starts and
//! whether it repeats along each axis. `Canvas::draw_layer` draws it. A layer with a `color` is a mask: the color shows through the alpha
//! of the picture. A layer with no color draws the picture.
//!
//! The picture is scaled to the size of the tile once (`resize.rs`). `Scaled` keeps the result by (picture, size), so a frame that draws the
//! same icon again scales nothing. The cache holds at most `MAX_BYTES`; it is emptied when it is full.

use crate::canvas::{Canvas, IRect, lay, part, premul};
use crate::resize::{pre, resize};
use bare_css::cascade::Pictures;
use bare_css::values::{Keyword, Length, Property, Value};
use bare_html::dom::Bitmap;
use std::collections::HashMap;
use std::sync::Arc;

/// The largest tile, in pixels (4 bytes each when scaled). A larger one is not drawn.
pub const MAX_TILE: u64 = 4 << 20;
/// What the cache of scaled pictures holds, at most, in bytes. The largest tile fits twice.
const MAX_BYTES: usize = 32 << 20;
/// The number of pictures that the cache holds, at most.
const MAX_ENTRIES: usize = 256;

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
}

/// The pictures that were scaled, by (the pixels of the picture, width, height).
type ScaledEntry = (bare_html::dom::Pixels, Arc<[u32]>);

#[derive(Default)]
pub struct Scaled {
    map: HashMap<(usize, u32, u32), ScaledEntry>,
    bytes: usize,
    /// How many pictures were scaled (not found in `map`): a test reads it.
    pub made: usize,
}

impl Scaled {
    /// The pixels of `bitmap` at `w` by `h`, premultiplied. For another size than its own: that one needs no copy.
    pub fn get(&mut self, bitmap: &Bitmap, w: u32, h: u32) -> Arc<[u32]> {
        let key = (bitmap.2.addr(), w, h);
        if let Some((_, px)) = self.map.get(&key) {
            return px.clone();
        }
        let px: Arc<[u32]> = match bitmap.2.at(w, h) {
            Some(mut px) => {
                px.iter_mut().for_each(|p| *p = pre(*p));
                px.into()
            }
            None => resize(&bitmap.2, (bitmap.0, bitmap.1), (w, h)).into(),
        };
        if self.map.len() >= MAX_ENTRIES || self.bytes + px.len() * 4 > MAX_BYTES {
            self.map.clear();
            self.bytes = 0;
        }
        self.bytes += px.len() * 4;
        self.made += 1;
        // The map holds the source too: the pointer in the key stays the address of this picture and no other.
        self.map.insert(key, (bitmap.2.clone(), px.clone()));
        px
    }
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
    let (iw, ih) = (image.0 as f32, image.1 as f32);
    let (aw, ah) = ((area.x1 - area.x0) as f32, (area.y1 - area.y0) as f32);
    // A length against `base`; `None` for `auto`.
    let len = |v: Value, base: f32| match v {
        Value::Length(Length::Px(x)) => Some(x),
        Value::Length(Length::Percent(x)) => Some(x * base / 100.0),
        Value::Length(Length::Calc(i)) => {
            let (px, pct) = bare_css::cascade::picture_calc(i);
            Some(px + pct * base / 100.0)
        }
        _ => None,
    };
    let get = |p: Property| set.get(p);
    let (sx, sy) = (get(p.size[0]), get(p.size[1]));
    let cover = match sx {
        Value::Keyword(Keyword::Cover) if natural => Some(true),
        Value::Keyword(Keyword::Contain) if natural => Some(false),
        _ => None,
    };
    let (tw, th) = fit(cover, (len(sx, aw), len(sy, ah)), (iw, ih), (aw, ah), natural)?;
    let at = |v: Value, free: f32| len(v, free).unwrap_or(0.0).round() as i32;
    let origin = (area.x0 + at(get(p.position[0]), aw - tw), area.y0 + at(get(p.position[1]), ah - th));
    let repeat = match get(p.repeat) {
        Value::Keyword(Keyword::NoRepeat) => (false, false),
        Value::Keyword(Keyword::RepeatX) => (true, false),
        Value::Keyword(Keyword::RepeatY) => (false, true),
        _ => (true, true),
    };
    Some(((tw as u32, th as u32), origin, repeat))
}

/// The size of a tile, in whole pixels: `cover` (true) or `contain` (false), or the two `sides` (`None` for `auto`), of a picture of `image` pixels in
/// an area of `area` pixels. `None` when it is empty or too large to draw.
pub(crate) fn fit(cover: Option<bool>, sides: (Option<f32>, Option<f32>), (iw, ih): (f32, f32), (aw, ah): (f32, f32), natural: bool) -> Option<(f32, f32)> {
    if iw < 1.0 || ih < 1.0 {
        return None;
    }
    let (w, h) = match (cover, sides) {
        (Some(cover), _) => {
            let (kx, ky) = (aw / iw, ah / ih);
            let s = if cover { kx.max(ky) } else { kx.min(ky) };
            (iw * s, ih * s)
        }
        (_, (Some(w), Some(h))) => (w, h),
        (_, (Some(w), None)) => (w, if natural { w * ih / iw } else { ih }),
        (_, (None, Some(h))) => (if natural { h * iw / ih } else { iw }, h),
        _ => (iw, ih),
    };
    // A gradient has no size limit of its own. The clamp keeps the pixel math inside `i32`.
    let (tw, th) = (w.round().clamp(0.0, MAX_SIDE), h.round().clamp(0.0, MAX_SIDE));
    let small = !natural || (tw as u64) * (th as u64) <= MAX_TILE && tw <= 65536.0 && th <= 65536.0;
    (tw >= 1.0 && th >= 1.0 && small).then_some((tw, th))
}

impl Canvas<'_> {
    /// Draw `layer` inside `r` and `clip`, moved by `off`. Not inline: the loop that draws a display list is hot, and a page with no
    /// background image or mask never gets here.
    #[inline(never)]
    pub fn draw_layer(&mut self, r: IRect, clip: IRect, off: (i32, i32), l: &Layer, scaled: &mut Scaled) {
        let vis = r.intersect(clip).intersect(self.bounds());
        let (tw, th) = (l.tile.0 as i32, l.tile.1 as i32);
        let (ox, oy) = (l.origin.0 + off.0, l.origin.1 + off.1);
        // Without a repeat, the picture is the one tile.
        let xs = if l.repeat.0 { (vis.x0, vis.x1) } else { (vis.x0.max(ox), vis.x1.min(ox + tw)) };
        let ys = if l.repeat.1 { (vis.y0, vis.y1) } else { (vis.y0.max(oy), vis.y1.min(oy + th)) };
        let own = l.tile == (l.bitmap.0, l.bitmap.1);
        let whole = || l.bitmap.2.len() == l.bitmap.0 as usize * l.bitmap.1 as usize;
        if vis.is_empty() || xs.0 >= xs.1 || ys.0 >= ys.1 || !(!own && l.bitmap.2.is_vector() || whole()) {
            return;
        }
        let px = if own { l.bitmap.2.shared() } else { scaled.get(&l.bitmap, l.tile.0, l.tile.1) };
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
                _ => lay(dst, src.map(|p| part(color, p >> 24))),
            }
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
        let l = Layer { bitmap: bitmap(2, 2, 0xff00_ff00), tile: (2, 2), origin: (1, 1), repeat: (true, false), color: 0 };
        c.draw_layer(IRect { x0: 0, y0: 0, x1: 8, y1: 4 }, c.bounds(), (0, 0), &l, &mut cache);
        // Repeats along x in both directions from x = 1, and stays on rows 1 and 2.
        assert_eq!([c.pixel(0, 1), c.pixel(1, 1), c.pixel(7, 2), c.pixel(1, 0), c.pixel(1, 3)], [0xff00_ff00, 0xff00_ff00, 0xff00_ff00, 0xffff_ffff, 0xffff_ffff]);
        // A mask: the color where the picture has alpha, nothing where it has none.
        let mut c = Canvas::new(4, 1);
        let l = Layer { bitmap: (2, 1, vec![0xff00_0000, 0x0000_0000].into()), tile: (2, 1), origin: (0, 0), repeat: (false, false), color: 0xffff_0000 };
        c.draw_layer(IRect { x0: 0, y0: 0, x1: 4, y1: 1 }, c.bounds(), (0, 0), &l, &mut cache);
        assert_eq!([c.pixel(0, 0), c.pixel(1, 0), c.pixel(2, 0)], [0xffff_0000, 0xffff_ffff, 0xffff_ffff]);
    }
}
