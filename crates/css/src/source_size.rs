//! Which file of a `srcset` an `<img>` loads (HTML Standard, "Selecting an image source"), as Chrome chooses.
//!
//! - `candidates` reads a `srcset`: a URL can hold commas, and a candidate with a descriptor that is not valid does not count.
//! - `size` reads a `sizes`: the first entry whose media condition matches gives the width of the picture, else it is the width of the window. The
//!   entry `auto` is passed over (Chrome takes the width of the laid out box for a lazy picture): the entries after it are for browsers without it.
//! - `pick` turns a width descriptor into a density (width of the file over the width of the picture) and chooses for the density of the screen.

use crate::at_rules::{math, media_matches, split_top, words};

/// A file of a `srcset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate<'a> {
    pub url: &'a str,
    /// Its width in pixels (`480w`), else its density (`2x`, 1 with no descriptor).
    pub width: Option<f32>,
    pub density: f32,
}

/// The files of a `srcset`, in its order.
pub fn candidates(srcset: &str) -> Vec<Candidate<'_>> {
    let mut out = Vec::new();
    let mut rest = srcset;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return out;
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace()).unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(',');
        let (ended, tail) = (url.len() < end, &rest[end..]);
        let descriptors = if ended { "" } else { split_top(tail, ',').first().copied().unwrap_or("") };
        rest = if ended { tail } else { &tail[descriptors.len()..] };
        if let Some((width, density)) = descriptor(descriptors) {
            out.push(Candidate { url, width, density });
        }
    }
}

/// The width or the density that the descriptors of one file say. `None`: they are not valid. A height (`h`) needs a width, and does not count.
fn descriptor(text: &str) -> Option<(Option<f32>, f32)> {
    let (mut width, mut density, mut height) = (None, None, false);
    for d in text.split_ascii_whitespace() {
        let number = d.get(..d.len() - 1).unwrap_or("");
        let whole = || number.parse::<u32>().ok().filter(|&n| n > 0 && number.bytes().all(|b| b.is_ascii_digit()));
        match d.as_bytes()[d.len() - 1] {
            b'w' if width.is_none() && density.is_none() => width = Some(whole()? as f32),
            b'h' if !height && density.is_none() => {
                whole()?;
                height = true;
            }
            b'x' if width.is_none() && density.is_none() && !height && !number.starts_with('+') => {
                density = Some(number.parse::<f32>().ok().filter(|n| n.is_finite() && *n >= 0.0)?);
            }
            _ => return None,
        }
    }
    if height && width.is_none() { None } else { Some((width, density.unwrap_or(1.0))) }
}

/// The width of the picture that `sizes` says, in a window of `view` pixels.
pub fn size(sizes: &str, view: (f32, f32)) -> f32 {
    for entry in split_top(sizes, ',') {
        let Some(&last) = words(entry).last() else { continue };
        let at = last.as_ptr() as usize - entry.as_ptr() as usize;
        // A media type (`screen and ...`) and a percent are not valid here.
        let plain = |w: &&str| w.starts_with('(') || ["not", "and", "or"].iter().any(|k| w.eq_ignore_ascii_case(k));
        if !last.contains('%')
            && words(&entry[..at]).iter().all(plain)
            && media_matches(&entry[..at], view)
            && let Some(px) = math(&format!("calc({last})"), view).filter(|px| *px >= 0.0)
        {
            // To 1/64 px: a `calc()` with a division must not make a file of just that width too small.
            return (px * 64.0).round() / 64.0;
        }
    }
    view.0
}

/// The file for a screen of `screen` pixels per CSS pixel, and its density. `src` is the `src` of an `<img>`: a file of density 1, unless the
/// `srcset` has one or gives widths. `None`: there is no file.
pub fn pick<'a>(srcset: &'a str, sizes: Option<&str>, src: Option<&'a str>, view: (f32, f32), screen: f32) -> Option<(&'a str, f32)> {
    let list = candidates(srcset);
    let wide = list.iter().any(|c| c.width.is_some());
    let across = if wide { size(sizes.unwrap_or(""), view) } else { 0.0 };
    let mut files: Vec<(&str, f32)> = list.iter().map(|c| (c.url, c.width.map_or(c.density, |w| w / across))).collect();
    if let Some(src) = src
        && !wide
        && !files.iter().any(|f| f.1 == 1.0)
    {
        files.push((src, 1.0));
    }
    // Stable: of two files with one density, the first counts.
    files.sort_by(|a, b| a.1.total_cmp(&b.1));
    files.dedup_by(|b, a| a.1 == b.1);
    let mut at = 0;
    while at + 1 < files.len() {
        let (now, next) = (files[at].1, files[at + 1].1);
        if next >= screen {
            // The larger file when the screen is past the middle of the two (the geometric mean), and never a file too small for a plain screen.
            if screen <= 1.0 && screen > now || screen >= (now * next).sqrt() {
                at += 1;
            }
            break;
        }
        at += 1;
    }
    files.get(at).copied()
}
