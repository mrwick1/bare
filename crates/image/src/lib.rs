//! Image decoders for `<img>`: PNG, JPEG, WebP and GIF into `0xAARRGGBB` pixels (not premultiplied).
//!
//! Each format has two steps. `size` reads the header only and allocates nothing. `decode` checks the same limits, then reads the
//! pixels. A file over a limit fails with an error before any pixel buffer exists: a bad image cannot use the memory of the page.
//! The crates are `png`, `image-webp` and `gif` (pure Rust); JPEG is in `jpeg.rs`. Animation is not supported: the first frame of an
//! animated WebP or GIF is decoded and the rest is not read. A GIF frame is put at its place on a clear screen of the size of the
//! file; the decoder gives that frame in its own buffer first.

use std::io::Cursor;
use std::sync::Arc;

mod jpeg;
mod profile;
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

/// The size of the picture, from the header only.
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
        // The logical screen: two little-endian 16 bit numbers after the signature.
        Kind::Gif => match b.get(6..10) {
            Some(s) => check(u32::from(u16::from_le_bytes([s[0], s[1]])), u32::from(u16::from_le_bytes([s[2], s[3]]))),
            None => Err(Error::Corrupt),
        },
    }
}

/// The end of the header of the scan of a baseline JPEG that ends with its end marker (the start of its entropy data), or `None` for any
/// other file. The decoder reads what it can of the entropy data and fills the rest, so a damaged scan does not fail: the tables and the
/// frame in front of it are what can, and the markers inside it and at its end. A file that is cut at this point is the proof that the tables are good.
fn tables_end(b: &[u8]) -> Option<usize> {
    if kind(b) != Some(Kind::Jpeg) {
        return None;
    }
    // The first start-of-frame says how the file is coded: 0xC0 baseline and 0xC1 extended sequential, both with Huffman tables, with 1 or 3
    // components (the decoder is asked for RGBA).
    let mut at = 2;
    let mut sequential = false;
    // The bytes of the segment at `at`: the marker and its length (which counts its own two bytes).
    let segment = |at: usize| Some(2 + usize::from(u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?])));
    // Each step moves `at` by 1 or more bytes, so the walk ends.
    while let (Some(&0xff), Some(&m)) = (b.get(at), b.get(at + 1)) {
        match m {
            0xc0 | 0xc1 => {
                sequential = matches!(b.get(at + 9), Some(1 | 3));
                at += segment(at)?;
            }
            // Another start of frame, or a restart interval (the decoder checks the numbers of the restart markers).
            0xc2..=0xcf if !matches!(m, 0xc4 | 0xc8 | 0xcc) => return None,
            0xdd => return None,
            // The start of the data: its header ends after its length.
            0xda => {
                let end = at + segment(at)?;
                // In the entropy data a 0xFF byte has a 0x00 after it. Another marker there, a fill byte, or a damaged end marker makes the
                // decoder fail, and it is not looked for here.
                let clean = || b[end..b.len() - 1].windows(2).all(|w| w[0] != 0xff || w[1] == 0);
                return (sequential && end < b.len() && b.ends_with(&[0xff, 0xd9]) && clean()).then_some(end);
            }
            // A marker with no length, or a fill byte.
            0x01 | 0xd0..=0xd8 => at += 2,
            0xff => at += 1,
            _ => at += segment(at)?,
        }
    }
    None
}

/// Say whether `decode(b)` works, with as little work as the answer allows: the pixels when it had to decode in full, and `None` when it
/// proved the answer from the tables of a baseline JPEG (a cut or damaged scan does not fail there: the tests damage every byte of each format
/// to show that this gives the answer of `decode`). It allocates the buffer of a decode, so the caller makes room for `4 * width * height` bytes.
pub fn verify(b: &[u8]) -> Result<Option<Arc<[u32]>>, Error> {
    if let Some(end) = tables_end(b)
        && decode(&b[..end]).is_ok()
    {
        return Ok(None);
    }
    decode(b).map(|i| Some(i.pixels))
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
    // SAFETY: the same memory as `words`, which is not used while `bytes` lives. `u8` has alignment 1 and takes any bit pattern.
    let bytes = unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), n * 4) };
    let mut profile = None;
    // The bytes that the decoder gave for each pixel.
    let channels = match kind(b).ok_or(Error::Unsupported)? {
        Kind::Png => {
            let mut d = png::Decoder::new(Cursor::new(b));
            d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
            let mut r = d.read_info().map_err(|_| Error::Corrupt)?;
            let size = r.output_buffer_size().ok_or(Error::Pixels)?;
            let out = bytes.get_mut(..size).ok_or(Error::Pixels)?;
            let f = r.next_frame(out).map_err(|_| Error::Corrupt)?;
            let i = r.info();
            // `sRGB` says it all. A picture with no word about its colors is sRGB too.
            let profile = match (&i.icc_profile, i.gama_chunk, i.chrm_chunk) {
                (Some(icc), ..) => profile::Profile::icc(icc),
                (None, Some(g), c) if i.srgb.is_none() => {
                    profile::Profile::png(g.into_value(), c.map(|c| [c.white, c.red, c.green, c.blue].map(|(x, y)| (x.into_value(), y.into_value()))))
                }
                _ => None,
            };
            let channels = match f.color_type {
                png::ColorType::Rgba => 4,
                png::ColorType::Rgb => 3,
                png::ColorType::GrayscaleAlpha => 2,
                png::ColorType::Grayscale => 1,
                png::ColorType::Indexed => return Err(Error::Corrupt),
            };
            if f.buffer_size() != n * channels {
                return Err(Error::Corrupt);
            }
            widen(bytes, n, channels, |p| match *p {
                [r, g, b, a] => argb(a, r, g, b),
                [r, g, b] => argb(255, r, g, b),
                [g, a] => argb(a, g, g, g),
                _ => argb(255, p[0], p[0], p[0]),
            });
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
mod scan_tests;
#[cfg(test)]
mod webp_alpha_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod jpeg_tests;
#[cfg(test)]
mod jpeg_halved_tests;
