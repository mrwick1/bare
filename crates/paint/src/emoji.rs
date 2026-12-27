//! The color glyphs of a font of pictures (`CBDT` with PNG, Noto Color Emoji), with the same numbers as Chrome (Skia,
//! `SkTypeface_fontations.cpp`). The picture is halved while it stays at least as large as the glyph, then each pixel of the glyph takes the four pixels of that
//! level around its middle. The caller keeps the result for each size and quarter pixel.

use crate::resize::{self, Axis};
use ab_glyph::{Font as _, FontRef, GlyphId, GlyphImageFormat};

/// The pixels of one glyph, each times its alpha. `left` and `top` are from the pen to the first pixel.
pub(crate) struct Picture {
    pub px: Box<[u32]>,
    pub w: usize,
    pub left: i32,
    pub top: i32,
}

/// The glyph `id` at `size` pixels, `dx` pixels right of a whole pixel. `None` when the font has no picture for it.
#[cold]
pub(crate) fn picture(font: &FontRef, id: u16, size: f32, dx: f32) -> Option<Picture> {
    let img = font.glyph_raster_image2(GlyphId(id), size.ceil() as u16)?;
    if !matches!(img.format, GlyphImageFormat::Png) || img.pixels_per_em == 0 {
        return None;
    }
    let ((w, h), src) = decode(img.data)?;
    let k = size / f32::from(img.pixels_per_em);
    let (x, y) = (img.origin.x * k + dx, -(img.origin.y + f32::from(img.height)) * k);
    let (left, top) = (x.floor(), y.floor());
    let (dw, dh) = (((x + w as f32 * k).ceil() - left) as usize, ((y + h as f32 * k).ceil() - top) as usize);
    // A size of a zoom that nobody reads: draw nothing, as for a letter (`Glyphs::fill`).
    if dw * dh > 1 << 20 {
        return None;
    }
    let level = if k < 1.0 { -k.log2() as u32 } else { 0 };
    let (src, (lw, lh)) = resize::halved(&src, (w, h), level);
    let axis = |level: u32, whole: u32, from: f32, n: usize| Axis::placed(level, 1.0 / k * (level as f32 / whole as f32), from, n);
    let (ax, ay) = (axis(lw, w, x - left, dw), axis(lh, h, y - top, dh));
    let mut px = Vec::with_capacity(dw * dh);
    let inside = |i: usize, from: f32, side: u32| (0.0..side as f32 * k).contains(&(i as f32 + 0.5 - from));
    let mut line = Vec::new();
    for (r, row) in ay.rows(&src, lw as usize).enumerate() {
        let on = inside(r, y - top, h);
        px.extend(ax.row(row, &mut line, |p| p).1.enumerate().map(|(i, p)| if on && inside(i, x - left, w) { p } else { 0 }));
    }
    Some(Picture { px: px.into(), w: dw, left: left as i32, top: top as i32 })
}

/// The size and the pixels of a PNG file of a font.
fn decode(data: &[u8]) -> Option<((u32, u32), Vec<u32>)> {
    let mut d = png::Decoder::new(std::io::Cursor::new(data));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut r = d.read_info().ok()?;
    let (w, h) = (r.info().width, r.info().height);
    // The strikes of the known fonts have sides of 128 to 160 pixels.
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let mut buf = vec![0; r.output_buffer_size()?];
    r.next_frame(&mut buf).ok()?;
    let argb = |r: u8, g: u8, b: u8, a: u8| u32::from_be_bytes([a, r, g, b]);
    let px: Vec<u32> = match r.output_color_type().0 {
        png::ColorType::Rgba => buf.chunks_exact(4).map(|p| argb(p[0], p[1], p[2], p[3])).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).map(|p| argb(p[0], p[0], p[0], p[1])).collect(),
        _ => return None,
    };
    (px.len() == (w * h) as usize).then_some(((w, h), px))
}
