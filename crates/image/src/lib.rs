//! Image decoders for `<img>`: PNG, JPEG, WebP and GIF into `0xAARRGGBB` pixels (not premultiplied).
//!
//! Each format has two steps. `size` reads the header only and allocates nothing. `decode` checks the same limits, then reads the
//! pixels. A file over a limit fails with an error before any pixel buffer exists: a bad image cannot use the memory of the page.
//! The crates are `png`, `image-webp` and `gif` (pure Rust); JPEG is in `jpeg.rs`, and the lossy WebP with no alpha in `vp8.rs`. Animation is not supported: the first frame of an
//! animated WebP or GIF is decoded and the rest is not read. A GIF frame is put at its place on a clear screen of the size of the
//! file; the decoder gives that frame in its own buffer first.

use std::io::Cursor;
use std::sync::Arc;

mod jpeg;
mod profile;
#[cfg(test)]
mod rows_tests;
mod vp8;
mod vp8_tables;
#[cfg(test)]
mod profile_tests;

/// The bytes of one file. The caller reads at most this much from the network.
pub const MAX_BYTES: usize = 32 << 20;
/// The pixels of one image. 16 M pixels are 64 MiB of decoded memory: a larger picture is refused, not scaled.
pub const MAX_PIXELS: u64 = 16 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Webp,
    Gif,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// More than `MAX_BYTES` of file.
    TooLarge,
    /// A side of 0, or more than `MAX_PIXELS` pixels.
    Pixels,
    /// Not PNG, JPEG, WebP or GIF.
    Unsupported,
    /// The header or the data is damaged.
    Corrupt,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u32]>,
}

/// The format of a file, from its first bytes.
pub fn kind(b: &[u8]) -> Option<Kind> {
    if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        Some(Kind::Png)
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Kind::Jpeg)
    } else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some(Kind::Webp)
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some(Kind::Gif)
    } else {
        None
    }
}

fn check(w: u32, h: u32) -> Result<(u32, u32), Error> {
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS { Err(Error::Pixels) } else { Ok((w, h)) }
}

/// The size of the picture, from what the file has in front of its pixels. It decodes no pixel: a file that is cut or damaged after that is a
/// picture (as in Chrome), and only `decode` fails.
pub fn size(b: &[u8]) -> Result<(u32, u32), Error> {
    if b.len() > MAX_BYTES {
        return Err(Error::TooLarge);
    }
    match kind(b).ok_or(Error::Unsupported)? {
        Kind::Png => {
            let r = png::Decoder::new(Cursor::new(b)).read_info().map_err(|_| Error::Corrupt)?;
            let i = r.info();
            check(i.width, i.height)
        }
        Kind::Jpeg => {
            let d = jpeg::Decoder::new(b)?;
            Ok((d.width, d.height))
        }
        Kind::Webp => {
            let d = image_webp::WebPDecoder::new(Cursor::new(b)).map_err(|_| Error::Corrupt)?;
            let (w, h) = d.dimensions();
            check(w, h)
        }
        // The logical screen: two little-endian 16 bit numbers after the signature. A file with no frame is not a picture.
        Kind::Gif => {
            let mut d = gif::DecodeOptions::new().read_info(Cursor::new(b)).map_err(|_| Error::Corrupt)?;
            d.next_frame_info().map_err(|_| Error::Corrupt)?.ok_or(Error::Corrupt)?;
            check(d.width().into(), d.height().into())
        }
    }
}

fn png_reader(b: &[u8]) -> Result<png::Reader<Cursor<&[u8]>>, Error> {
    let mut d = png::Decoder::new(Cursor::new(b));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    d.read_info().map_err(|_| Error::Corrupt)
}

/// The bytes of a pixel that the reader gives, and the colors that the file names.
fn png_colors(r: &png::Reader<Cursor<&[u8]>>) -> Result<(usize, Option<profile::Profile>), Error> {
    let i = r.info();
    // `sRGB` says it all. A picture with no word about its colors is sRGB too.
    let profile = match (&i.icc_profile, i.gama_chunk, i.chrm_chunk) {
        (Some(icc), ..) => profile::Profile::icc(icc),
        (None, Some(g), c) if i.srgb.is_none() => {
            profile::Profile::png(g.into_value(), c.map(|c| [c.white, c.red, c.green, c.blue].map(|(x, y)| (x.into_value(), y.into_value()))))
        }
        _ => None,
    };
    let channels = match r.output_color_type().0 {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return Err(Error::Corrupt),
    };
    Ok((channels, profile))
}

fn png_pixel(p: &[u8]) -> u32 {
    match *p {
        [r, g, b, a] => argb(a, r, g, b),
        [r, g, b] => argb(255, r, g, b),
        [g, a] => argb(a, g, g, g),
        _ => argb(255, p[0], p[0], p[0]),
    }
}

/// The frame of a lossy WebP file with one picture and no alpha.
fn webp_frame(b: &[u8]) -> Option<&[u8]> {
    let mut at = 12;
    loop {
        let head = b.get(at..at + 8)?;
        let size = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        match &head[..4] {
            // A file that is cut gives what it has.
            b"VP8 " => return b[at + 8..].get(..size).or(Some(&b[at + 8..])),
            b"VP8X" | b"ICCP" | b"EXIF" | b"XMP " => at = at.checked_add(8 + size + size % 2)?,
            _ => return None,
        }
    }
}

/// Decode a file and give each row of its pixels, from the top, so the picture is never in memory as a whole. `false`, with no row: this
/// kind of file cannot. After an error, some rows may have been given.
pub fn rows(b: &[u8], mut each: impl FnMut(&[u32])) -> Result<bool, Error> {
    let (width, height) = size(b)?;
    let mut line = vec![0; width as usize];
    match kind(b) {
        Some(Kind::Png) => {
            let mut r = png_reader(b)?;
            if r.info().interlaced {
                return Ok(false);
            }
            let (channels, profile) = png_colors(&r)?;
            for _ in 0..height {
                let row = r.next_row().map_err(|_| Error::Corrupt)?.ok_or(Error::Corrupt)?;
                let row = row.data();
                if row.len() != line.len() * channels {
                    return Err(Error::Corrupt);
                }
                match channels {
                    4 => line.iter_mut().zip(row.as_chunks::<4>().0).for_each(|(o, p)| *o = png_pixel(p)),
                    3 => line.iter_mut().zip(row.as_chunks::<3>().0).for_each(|(o, p)| *o = png_pixel(p)),
                    _ => line.iter_mut().zip(row.chunks_exact(channels)).for_each(|(o, p)| *o = png_pixel(p)),
                }
                if let Some(p) = &profile {
                    p.apply(&mut line);
                }
                each(&line);
            }
        }
        Some(Kind::Webp) => {
            let Some(frame) = webp_frame(b) else { return Ok(false) };
            // The crate reads the header, so the same files are pictures as before.
            let mut d = image_webp::WebPDecoder::new(Cursor::new(b)).map_err(|_| Error::Corrupt)?;
            if d.has_alpha() || d.is_animated() {
                return Ok(false);
            }
            let profile = d.icc_profile().ok().flatten().and_then(|icc| profile::Profile::icc(&icc));
            let f = vp8::decode(frame, (width as usize, height as usize)).ok_or(Error::Corrupt)?;
            f.rows(|row| match &profile {
                Some(p) => {
                    line.copy_from_slice(row);
                    p.apply(&mut line);
                    each(&line);
                }
                None => each(row),
            });
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Decode a file. The pixels are made in their final buffer: the decoder writes its output (3 or 4 bytes for each pixel) into the
/// start of it, and the conversion to `0xAARRGGBB` runs in place, from the last pixel to the first so that a 3 byte pixel is read
/// before a 4 byte one covers it. A file never holds a staging buffer, a `Vec` of pixels or a copy for the `Arc`: the peak is the
/// pixels, 4 bytes each, and what the decoder keeps for itself.
pub fn decode(b: &[u8]) -> Result<Image, Error> {
    let (width, height) = size(b)?;
    let n = width as usize * height as usize;
    let pixels = Arc::<[u32]>::new_zeroed_slice(n);
    // SAFETY: all bits zero is a valid `u32`.
    let mut pixels = unsafe { pixels.assume_init() };
    let words = Arc::get_mut(&mut pixels).ok_or(Error::Corrupt)?;
    let mut left = &mut words[..];
    let made = rows(b, |row| {
        let (to, rest) = std::mem::take(&mut left).split_at_mut(row.len());
        to.copy_from_slice(row);
        left = rest;
    })?;
    if made {
        return Ok(Image { width, height, pixels });
    }
    // SAFETY: the same memory as `words`, which is not used while `bytes` lives. `u8` has alignment 1 and takes any bit pattern.
    let bytes = unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), n * 4) };
    let mut profile = None;
    // The bytes that the decoder gave for each pixel.
    let channels = match kind(b).ok_or(Error::Unsupported)? {
        // Interlaced: `rows` makes the others.
        Kind::Png => {
            let mut r = png_reader(b)?;
            let size = r.output_buffer_size().ok_or(Error::Pixels)?;
            let out = bytes.get_mut(..size).ok_or(Error::Pixels)?;
            let f = r.next_frame(out).map_err(|_| Error::Corrupt)?;
            let (channels, profile) = png_colors(&r)?;
            if f.buffer_size() != n * channels {
                return Err(Error::Corrupt);
            }
            widen(bytes, n, channels, |p| png_pixel(p));
            if let Some(p) = profile {
                p.apply(words_of(&mut pixels)?);
            }
            return Ok(Image { width, height, pixels });
        }
        Kind::Jpeg => {
            jpeg::Decoder::new(b)?.decode(words)?;
            if let Some(p) = profile::of_jpeg(b).and_then(|icc| profile::Profile::icc(&icc)) {
                p.apply(words);
            }
            return Ok(Image { width, height, pixels });
        }
        Kind::Webp => {
            let mut d = image_webp::WebPDecoder::new(Cursor::new(b)).map_err(|_| Error::Corrupt)?;
            let size = d.output_buffer_size().ok_or(Error::Pixels)?;
            let channels = if d.has_alpha() { 4 } else { 3 };
            if size != n * channels {
                return Err(Error::Corrupt);
            }
            d.read_image(&mut bytes[..size]).map_err(|_| Error::Corrupt)?;
            profile = d.icc_profile().ok().flatten().and_then(|icc| profile::Profile::icc(&icc));
            channels
        }
        Kind::Gif => {
            let mut o = gif::DecodeOptions::new();
            o.set_color_output(gif::ColorOutput::RGBA);
            o.set_memory_limit(gif::MemoryLimit::Bytes((MAX_PIXELS * 4).try_into().map_err(|_| Error::Pixels)?));
            let mut d = o.read_info(Cursor::new(b)).map_err(|_| Error::Corrupt)?;
            let f = d.read_next_frame().map_err(|_| Error::Corrupt)?.ok_or(Error::Corrupt)?;
            let (left, top, fw, fh) = (usize::from(f.left), usize::from(f.top), usize::from(f.width), usize::from(f.height));
            if f.buffer.len() != fw * fh * 4 {
                return Err(Error::Corrupt);
            }
            // The screen starts clear (all zero). The part of the frame that is outside the screen is cut.
            let w = width as usize;
            for y in 0..fh.min((height as usize).saturating_sub(top)) {
                let cols = fw.min(w.saturating_sub(left));
                if cols == 0 {
                    break;
                }
                let at = ((top + y) * w + left) * 4;
                bytes[at..at + cols * 4].copy_from_slice(&f.buffer[y * fw * 4..(y * fw + cols) * 4]);
            }
            4
        }
    };
    // Chrome lets libwebp multiply the colors by the alpha, and that cuts the result where the painter rounds it.
    let cut = kind(b) == Some(Kind::Webp) && profile.is_none();
    widen(bytes, n, channels, |p| match *p {
        [r, g, b, a] if cut && a != 255 => argb(a, floor(r, a), floor(g, a), floor(b, a)),
        [r, g, b, a] => argb(a, r, g, b),
        _ => argb(255, p[0], p[1], p[2]),
    });
    if let Some(p) = profile {
        p.apply(words_of(&mut pixels)?);
    }
    Ok(Image { width, height, pixels })
}

/// The pixels of a JPEG at 1/2, 1/4 or 1/8 of its size (`times` is 1 to 3), as its blocks give them: less work than `decode`, and a smaller
/// buffer. `None` for another kind of file, and for a size that Chrome does not read this way.
pub fn decode_halved(b: &[u8], times: u32) -> Option<Arc<[u32]>> {
    let mut d = (kind(b)? == Kind::Jpeg).then(|| jpeg::Decoder::new(b).ok())??;
    if !d.halve(times) {
        return None;
    }
    let mut pixels: Arc<[u32]> = std::iter::repeat_n(0, d.width as usize * d.height as usize).collect();
    let words = Arc::get_mut(&mut pixels)?;
    d.decode(words).ok()?;
    if let Some(p) = profile::of_jpeg(b).and_then(|icc| profile::Profile::icc(&icc)) {
        p.apply(words);
    }
    Some(pixels)
}

/// The color that gives `c * a / 255` without its fraction when the painter multiplies it by the alpha `a` and rounds.
fn floor(c: u8, a: u8) -> u8 {
    let (c, a) = (u32::from(c), u32::from(a));
    if a == 0 { 0 } else { ((c * a / 255 * 255 + a / 2) / a) as u8 }
}

fn words_of(pixels: &mut Arc<[u32]>) -> Result<&mut [u32], Error> {
    Arc::get_mut(pixels).ok_or(Error::Corrupt)
}

/// Turn `n` pixels of `channels` bytes each, at the start of `bytes`, into `n` words of 4 bytes (`u32` in native order), in place.
fn widen(bytes: &mut [u8], n: usize, channels: usize, to_word: impl Fn(&[u8]) -> u32) {
    for i in (0..n).rev() {
        let word = to_word(&bytes[i * channels..(i + 1) * channels]);
        bytes[i * 4..i * 4 + 4].copy_from_slice(&word.to_ne_bytes());
    }
}

fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    u32::from(a) << 24 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

#[cfg(test)]
mod damaged_tests;
#[cfg(test)]
mod webp_alpha_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod jpeg_tests;
#[cfg(test)]
mod jpeg_halved_tests;
