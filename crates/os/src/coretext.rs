//! The installed fonts of macOS, asked from CoreText. The names of the generic families and the order of the questions are those of Chrome on macOS.
//!
//! CoreText gives a file and the PostScript name of a face. The number of the face in a collection comes from the name tables of the file.

use super::{Found, Want, along};
use crate::framework::{CoreFoundation, Owned, P, framework};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Range {
    at: isize,
    len: isize,
}

framework!(CoreText, "/System/Library/Frameworks/CoreText.framework/CoreText", {
    fn CTFontDescriptorCreateWithAttributes(P) -> P;
    fn CTFontDescriptorCreateMatchingFontDescriptors(P, P) -> P;
    fn CTFontDescriptorCopyAttribute(P, P) -> P;
    fn CTFontCreateWithFontDescriptor(P, f64, *const f64) -> P;
    fn CTFontCreateWithName(P, f64, *const f64) -> P;
    fn CTFontCreateUIFontForLanguage(u32, f64, P) -> P;
    fn CTFontCreateForString(P, P, Range) -> P;
    fn CTFontCopyFontDescriptor(P) -> P;
    fn CTFontCopyDefaultCascadeListForLanguages(P, P) -> P;
    fn CTFontGetGlyphsForCharacters(P, *const u16, *mut u16, isize) -> u8;
} {
    kCTFontFamilyNameAttribute;
    kCTFontNameAttribute;
    kCTFontDisplayNameAttribute;
    kCTFontURLAttribute;
    kCTFontTraitsAttribute;
    kCTFontWeightTrait;
    kCTFontWidthTrait;
    kCTFontSymbolicTrait;
});

/// The weights of CoreText and the CSS weights (`NSFontWeightUltraLight` to `NSFontWeightBlack`), as Skia maps them.
const WEIGHTS: [(f32, f32); 9] = [(-0.8, 100.0), (-0.6, 200.0), (-0.4, 300.0), (0.0, 400.0), (0.23, 500.0), (0.3, 600.0), (0.4, 700.0), (0.56, 800.0), (0.62, 900.0)];
const ITALIC: u32 = 1;
/// `kCTFontUIFontSystem`.
const SYSTEM_FONT: u32 = 2;
/// The name that stands for the font of the system. CoreText gives it no family name.
const SYSTEM: &str = "system-ui";
const EMOJI: &str = "Apple Color Emoji";

/// The font of a generic family: the defaults of Chrome on macOS (`locale_settings_mac.grd`), checked with Chrome 155.
pub fn generic(name: &str) -> Option<&'static str> {
    Some(match name {
        "serif" => "Times",
        "sans-serif" => "Helvetica",
        "monospace" => "Menlo",
        "system-ui" => SYSTEM,
        "cursive" => "Apple Chancery",
        "fantasy" => "Papyrus",
        "math" => "STIX Two Math",
        "emoji" => EMOJI,
        _ => return None,
    })
}

struct Ct {
    cf: &'static CoreFoundation,
    ct: &'static CoreText,
}

fn ct() -> Option<Ct> {
    Some(Ct { cf: CoreFoundation::get()?, ct: CoreText::get()? })
}

/// A face of a family: what the choice needs.
struct Member {
    weight: f32,
    /// -1 to 1, 0 is normal.
    width: f32,
    italic: bool,
}

impl Ct {
    /// The descriptors of the faces whose `attribute` is `value`. CoreText itself never puts another font in its place.
    fn matching(&self, attribute: P, value: &str) -> Option<Owned> {
        let value = self.cf.string(value)?;
        // SAFETY: the objects live until the end of the calls, which keep their own counts.
        unsafe {
            let attributes = self.cf.dictionary(&[(attribute, value.get())])?;
            let descriptor = Owned::new((self.ct.CTFontDescriptorCreateWithAttributes)(attributes.get()))?;
            let must = self.cf.set(&[attribute])?;
            Owned::new((self.ct.CTFontDescriptorCreateMatchingFontDescriptors)(descriptor.get(), must.get()))
        }
    }

    /// # Safety
    /// `d` is a live font descriptor.
    unsafe fn attribute(&self, d: P, name: P) -> Option<Owned> {
        // SAFETY: the caller gives a live descriptor, and the names are constants.
        unsafe { Owned::new((self.ct.CTFontDescriptorCopyAttribute)(d, name)) }
    }

    /// # Safety
    /// `d` is a live font descriptor.
    unsafe fn member(&self, d: P) -> Option<Member> {
        // SAFETY: the traits are a dictionary of numbers.
        unsafe {
            let traits = self.attribute(d, self.ct.kCTFontTraitsAttribute)?;
            let number = |key| self.cf.number((self.cf.CFDictionaryGetValue)(traits.get(), key)).unwrap_or(0.0);
            Some(Member {
                weight: along(number(self.ct.kCTFontWeightTrait) as f32, |i| WEIGHTS[i].0, |i| WEIGHTS[i].1, WEIGHTS.len()).round(),
                width: number(self.ct.kCTFontWidthTrait) as f32,
                italic: number(self.ct.kCTFontSymbolicTrait) as u32 & ITALIC != 0,
            })
        }
    }

    /// The file and the face of a descriptor, if the file has outlines or pictures that we can draw.
    ///
    /// # Safety
    /// `d` is a live font descriptor.
    unsafe fn found(&self, d: P) -> Option<Found> {
        // SAFETY: the attributes have these types.
        unsafe {
            let path = self.cf.path(self.attribute(d, self.ct.kCTFontURLAttribute)?.get())?;
            let name = self.cf.text(self.attribute(d, self.ct.kCTFontNameAttribute)?.get())?;
            let member = self.member(d)?;
            let index = face_number(&path, &name)?;
            Some(Found { path, index, weight: member.weight, italic: member.italic })
        }
    }

    /// The best face of an array of descriptors, in the order of CSS (CSS Fonts 4, section 5.2): width, then slant, then weight.
    fn best(&self, of: &Owned, want: Want) -> Option<Found> {
        // CSS widths in percent, and the width trait: 0.2 for each step of the OpenType width class.
        let width = along(want.stretch, |i| [50.0, 75.0, 100.0, 125.0, 200.0][i], |i| [-0.8, -0.4, 0.0, 0.4, 0.8][i], 5);
        // SAFETY: the array holds descriptors and outlives this block.
        unsafe {
            let mut all: Vec<(f32, bool, f32, P)> = self.cf.items(of.get()).into_iter().filter_map(|d| self.member(d).map(|m| ((m.width - width).abs(), m.italic != want.italic, weight_distance(want.weight, m.weight), d))).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
            all.iter().find_map(|&(.., d)| self.found(d))
        }
    }

    /// Does the font draw the letter?
    ///
    /// # Safety
    /// `font` is a live font.
    unsafe fn has(&self, font: P, c: char) -> bool {
        let (mut units, mut glyphs) = ([0u16; 2], [0u16; 2]);
        let n = c.encode_utf16(&mut units).len();
        // SAFETY: both lists have `n` items.
        unsafe { (self.ct.CTFontGetGlyphsForCharacters)(font, units.as_ptr(), glyphs.as_mut_ptr(), n as isize) != 0 && glyphs[0] != 0 }
    }

    /// # Safety
    /// `font` is a live font.
    unsafe fn found_font(&self, font: P) -> Option<Found> {
        // SAFETY: the descriptor of a live font.
        unsafe { self.found(Owned::new((self.ct.CTFontCopyFontDescriptor)(font))?.get()) }
    }
}

/// How far a face of weight `has` is from the wanted weight, in the order of CSS: from 400 to 500 first the heavier ones up to 500, then the lighter
/// ones, then the rest. Below 400 the lighter ones are first, above 500 the heavier ones.
fn weight_distance(want: f32, has: f32) -> f32 {
    let away = (has - want).abs();
    let first = match want {
        w if (400.0..=500.0).contains(&w) => {
            if has >= w && has <= 500.0 {
                return away;
            }
            has < w
        }
        w if w < 400.0 => has <= w,
        w => has >= w,
    };
    if first { 1000.0 + away } else { 2000.0 + away }
}

/// The face for a family name, or for a PostScript name, as Chrome takes both. `None` when no installed font has the name.
pub fn find(family: &str, want: Want) -> Option<Found> {
    let ct = ct()?;
    if family == SYSTEM || family.eq_ignore_ascii_case("BlinkMacSystemFont") {
        // SAFETY: the font is a new object. The font of the system is one variable file for the upright faces and one for the italic ones.
        return unsafe {
            let font = Owned::new((ct.ct.CTFontCreateUIFontForLanguage)(SYSTEM_FONT, 16.0, null()))?;
            let upright = ct.found_font(font.get())?;
            let slanted = upright.path.with_file_name("SFNSItalic.ttf");
            Some(if want.italic && slanted.exists() { Found { path: slanted, italic: true, ..upright } } else { upright })
        };
    }
    // A name with a dot at the start is a private font of the system: CoreText gives another font for it and writes a warning.
    if family.starts_with('.') {
        return None;
    }
    ct.matching(ct.ct.kCTFontFamilyNameAttribute, family).and_then(|all| ct.best(&all, want)).or_else(|| ct.matching(ct.ct.kCTFontNameAttribute, family).and_then(|all| ct.best(&all, want)))
}

/// The font that CoreText puts in for a letter. `color`: only the font of color pictures.
pub fn for_char(c: char, color: bool) -> Option<Found> {
    let ct = ct()?;
    // SAFETY: each object lives in an `Owned` until its last use.
    unsafe {
        let named = |name: &str| Owned::new((ct.ct.CTFontCreateWithName)(ct.cf.string(name)?.get(), 16.0, null()));
        if color {
            let emoji = named(EMOJI)?;
            return if ct.has(emoji.get(), c) { ct.found_font(emoji.get()) } else { None };
        }
        let base = named("Helvetica")?;
        let text = ct.cf.string(c.encode_utf8(&mut [0; 4]))?;
        let font = Owned::new((ct.ct.CTFontCreateForString)(base.get(), text.get(), Range { at: 0, len: c.len_utf16() as isize }))?;
        if ct.has(font.get(), c)
            && let Some(found) = ct.found_font(font.get())
        {
            return Some(found);
        }
        // No font, or one whose outlines we cannot read (`hvgl`): the first other font of the fallback list.
        let list = Owned::new((ct.ct.CTFontCopyDefaultCascadeListForLanguages)(base.get(), null_mut()))?;
        ct.cf.items(list.get()).into_iter().find_map(|d| {
            let font = Owned::new((ct.ct.CTFontCreateWithFontDescriptor)(d, 16.0, null()))?;
            if ct.has(font.get(), c) { ct.found(d) } else { None }
        })
    }
}

/// The face with this PostScript name or full name, for `local()`.
pub fn by_name(name: &str) -> Option<Found> {
    if name.starts_with('.') {
        return None;
    }
    let ct = ct()?;
    let any = Want { weight: 400.0, stretch: 100.0, italic: false };
    [ct.ct.kCTFontNameAttribute, ct.ct.kCTFontDisplayNameAttribute].into_iter().find_map(|a| ct.best(&ct.matching(a, name)?, any))
}

/// The folders of the fonts, and the version of the system: its fonts are on a read-only volume. While none of them changes, no answer changes.
pub fn sources() -> Option<Vec<PathBuf>> {
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Fonts"));
    Some(["/System/Library/CoreServices/SystemVersion.plist", "/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"].into_iter().map(PathBuf::from).chain(home).collect())
}

/// The number of the face with this PostScript name in its file: 0 for a file with one face. `None` when the file cannot be read, or has no outlines
/// or pictures of a known kind.
fn face_number(path: &Path, name: &str) -> Option<u32> {
    let file = std::fs::File::open(path).ok()?;
    let read = |at: u32, n: usize| {
        let mut b = vec![0; n];
        file.read_exact_at(&mut b, at as u64).ok().map(|()| b)
    };
    let u32_at = |b: &[u8], i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let u16_at = |b: &[u8], i: usize| Some(u16::from_be_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize);
    let head = read(0, 12)?;
    let starts: Vec<u32> = if &head[..4] == b"ttcf" {
        let n = u32_at(&head, 8)?.min(256) as usize;
        read(12, n * 4)?.chunks_exact(4).filter_map(|b| u32_at(b, 0)).collect()
    } else {
        vec![0]
    };
    let tables = |start: u32| -> Option<Vec<u8>> { read(start.checked_add(12)?, u16_at(&read(start, 6)?, 4)? * 16) };
    let drawn = |t: &[u8]| t.chunks_exact(16).any(|r| [b"glyf", b"CFF ", b"CFF2", b"sbix", b"CBDT"].contains(&&[r[0], r[1], r[2], r[3]]));
    let has_name = |t: &[u8]| -> Option<bool> {
        let r = t.chunks_exact(16).find(|r| r.starts_with(b"name"))?;
        let b = read(u32_at(r, 8)?, u32_at(r, 12)?.min(1 << 20) as usize)?;
        let text = u16_at(&b, 4)?;
        Some((0..u16_at(&b, 2)?).any(|i| {
            let r = 6 + i * 12;
            let field = |k: usize| u16_at(&b, r + k * 2);
            let text = || b.get(text + field(5)?..text + field(5)? + field(4)?);
            // Name 6 is the PostScript name: ASCII, in one byte (platform 1) or in two.
            field(3) == Some(6) && text().is_some_and(|t| if field(0) == Some(1) { t == name.as_bytes() } else { t.chunks_exact(2).map(|p| p[1]).eq(name.bytes()) })
        }))
    };
    let n = if starts.len() == 1 { 0 } else { starts.iter().position(|&s| tables(s).and_then(|t| has_name(&t)) == Some(true)).unwrap_or(0) };
    drawn(&tables(*starts.get(n)?)?).then_some(n as u32)
}

#[cfg(test)]
#[path = "coretext_tests.rs"]
mod tests;
