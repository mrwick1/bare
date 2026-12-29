//! Font metrics: how wide a letter is, and how tall a line of text is.
//!
//! A real browser asks the font. Chrome shapes each run of text with HarfBuzz and keeps the result in a cache (one
//! `ShapeResult` for each item of text). Firefox keeps a cache of shaped words (`gfxShapedWord`), and WebKit a cache of
//! word widths. Shaping is the slow part of layout: it turns letters into glyphs, with kerning (`AV` closer together)
//! and ligatures (`fi` as one glyph).
//!
//! `bare` has no shaping and no cache (`docs/internal/decisions.md`, "Fonts"). The width of a letter comes from the advance width
//! of the face (`hmtx`): Noto Sans Regular and Bold for proportional text, and Noto Sans Mono for `monospace`. In Noto Sans
//! Mono every letter is 0.6 em. In Noto Sans each letter has its own width, and the tables are in `advances.rs`. A test page
//! in Chrome with the same font gives the same layout. The width of a word is the sum of the widths of its letters. There is
//! no kerning (`AV` closer together) and no ligature (`fi` as one glyph). The bitmap font of module 5 must keep these numbers.
//!
//! Widths are counted in 1/1000 em (`Units`), as whole numbers. The fonts have 1000 units to the em, so the unit is the
//! number in `hmtx`: a letter of Noto Sans Mono is 600, a wide letter (Chinese, Japanese, Korean) is 1000, an accent on a
//! letter is 0. Adding whole numbers has no rounding error, so a line of 1,000 letters is exactly the sum of its letters.
//! Pixels come at the end: `px(units)`.

use crate::{advances, shape, web};
use bare_css::cascade::ComputedStyle;
use bare_css::values::{Keyword, Property, Value};

/// A width in 1/1000 em. JS: a number, but always a whole one.
pub type Units = u32;

/// The widths of a web face or an installed face count in 1/256 of that unit, which is exact for 1000 and 2048 units to the em: Chrome does
/// not round the width of a word.
pub const FINE: Units = 256;

/// The x-height of Noto Sans Mono and the width of the `0` of Noto Sans, in em.
pub(crate) const BUILT_IN_UNITS: (f32, f32) = (0.536, 0.572);

/// The width of a letter of Noto Sans Mono: 0.6 em (600 of the 1000 units of the font). Also the width of a letter that Noto Sans lacks.
pub const LETTER: Units = 600;
/// The width of a wide letter. The fonts have none: the browser takes it from another font, and those are 1 em wide.
pub const WIDE: Units = 1000;

/// The face that measures and draws the text of an element: `font-family` and `font-weight` choose it. A number, so that a copy, a compare
/// and a `match` stay as cheap as for an enum of one byte: 0 to 6 are the built-in faces, and `WEB` and more name a chain of web faces
/// (`web.rs`). The letters that no web face has are drawn by the built-in face of the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Face(u16);

#[allow(non_upper_case_globals)]
impl Face {
    /// Noto Sans Regular: any family that is not a monospace one, and the initial value.
    pub const Sans: Face = Face(0);
    /// Noto Sans Bold: the same, with `font-weight` 550 or more, as Chrome does for a font of the system (paint chooses bold in the same way).
    pub const SansBold: Face = Face(1);
    /// Noto Sans Mono Regular: `monospace` and the common monospace names.
    pub const Mono: Face = Face(2);
    /// Noto Sans Mono Bold. It has the same advance as the Regular one, so layout treats the two alike. Paint draws the bold glyphs.
    pub const MonoBold: Face = Face(3);
    /// Noto Serif Regular: `serif` and the common serif names.
    pub const Serif: Face = Face(4);
    /// Noto Serif Bold: the same, with `font-weight` 600 or more.
    pub const SerifBold: Face = Face(5);
    /// Only in layout: letters that stand one below the other (`text-orientation: upright`). Each takes the height of a line.
    pub const Upright: Face = Face(6);
    /// The first number of a web chain.
    const WEB: u16 = 16;
    /// The most chains a page can have.
    pub const MAX_CHAINS: usize = (u16::MAX - Face::WEB) as usize;

    /// The face of the chain `n`.
    pub fn web(n: u16) -> Face {
        Face(n + Face::WEB)
    }

    /// The number of the chain of a web face.
    #[inline(always)]
    pub fn chain(self) -> Option<u16> {
        if self.0 >= Face::WEB { Some(self.0 - Face::WEB) } else { None }
    }
}

impl Face {
    /// How many units of its widths make one em.
    #[inline(always)]
    pub fn per_em(self) -> f32 {
        if self.0 >= Face::WEB { (1000 * FINE) as f32 } else { 1000.0 }
    }

    #[inline(always)]
    pub fn of(style: &ComputedStyle) -> Face {
        // The test comes before any read of the style: with no web font, what is left has no call, so a caller that does not use the face
        // does not pay for it.
        if web::any() {
            return Face::of_web(style);
        }
        Face::built_with(style, style.get(Property::FontFamily))
    }

    /// `of` while some page has web fonts. Only a list of names (`Value::Number`) can name a web family, but any value can stand for an installed font.
    #[cold]
    #[inline(never)]
    fn of_web(style: &ComputedStyle) -> Face {
        let family = style.get(Property::FontFamily);
        let built = Face::built_with(style, family);
        if (matches!(family, Value::Number(_)) || web::system()) && web::active() { web::face_of(style, built).unwrap_or(built) } else { built }
    }

    /// The built-in face for a style with this `font-family`.
    #[inline(always)]
    fn built_with(style: &ComputedStyle, family: Value) -> Face {
        let bold = matches!(style.get(Property::FontWeight), Value::Number(w) if w >= 550.0);
        match (bare_css::families::generic(family), bold) {
            (Keyword::Monospace, false) => Face::Mono,
            (Keyword::Monospace, true) => Face::MonoBold,
            (Keyword::Serif, false) => Face::Serif,
            (Keyword::Serif, true) => Face::SerifBold,
            (Keyword::Upright, _) => Face::Upright,
            (_, false) => Face::Sans,
            (_, true) => Face::SansBold,
        }
    }

    /// The built-in face that draws the letters that a web face does not have.
    pub fn built_in(self) -> Face {
        if let Some(c) = self.chain() { web::builtin(c) } else { self }
    }

    #[inline(always)]
    pub fn is_mono(self) -> bool {
        match self {
            Face::Mono | Face::MonoBold => true,
            f => f.chain().is_some_and(|c| web::builtin(c).is_mono()),
        }
    }

    #[inline(always)]
    pub fn is_bold(self) -> bool {
        match self {
            Face::MonoBold | Face::SansBold | Face::SerifBold => true,
            f => f.chain().is_some_and(|c| web::builtin(c).is_bold()),
        }
    }

    /// The width of a space. A tab goes to the next stop of 8 of them.
    pub fn space(self) -> Units {
        if self == Face::Upright {
            STANDING
        } else if matches!(self, Face::Mono | Face::MonoBold) {
            LETTER
        } else if let Some(c) = self.chain() {
            web::space(c)
        } else {
            260
            // In Noto Sans and Noto Serif, Regular and Bold alike (the test `advances_by_face` checks it).
        }
    }

    /// The advances of the letters 0 to 127.
    pub(crate) fn ascii(self) -> &'static [u16; 128] {
        self.built_in().ascii_built()
    }

    /// `ascii` of a built-in face.
    #[inline(always)]
    pub(crate) fn ascii_built(self) -> &'static [u16; 128] {
        match self {
            Face::Mono | Face::MonoBold => &[LETTER as u16; 128],
            Face::SansBold => &advances::BOLD_ASCII,
            Face::Serif => &advances::SERIF_ASCII,
            Face::SerifBold => &advances::SERIF_BOLD_ASCII,
            Face::Upright => &[STANDING as u16; 128],
            _ => &advances::REGULAR_ASCII,
        }
    }
}

/// The advance down of a letter that stands in vertical text: the ascent and the descent of the font.
pub const STANDING: Units = 1362;

/// The biggest font size, in pixels. Chrome has the same limit (`kMaximumAllowedFontSize`).
pub const MAX_SIZE: f32 = 10_000.0;

/// The font numbers for one font size, in pixels.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub size: f32,
    pub face: Face,
    /// From the baseline up to the top of the tallest letter.
    pub ascent: f32,
    /// From the baseline down to the bottom of `g` and `p`.
    pub descent: f32,
}

/// Equal when the line box is the same: the size, the ascent and the descent. The face is not compared. Bold and regular text, and Noto Sans
/// and Noto Sans Mono, have the same line numbers, and an inline box with such a font has no reason to make its own fragment (`inline.rs`, `culled`).
impl PartialEq for Metrics {
    fn eq(&self, other: &Metrics) -> bool {
        (self.size, self.ascent, self.descent) == (other.size, other.ascent, other.descent)
    }
}

impl Metrics {
    /// The metrics for a font size in pixels. Noto Sans, Noto Sans Mono and Noto Serif alike: ascent 1069 and descent 293 for 1000 units.
    /// Chrome rounds the ascent and the descent to whole pixels (`SimpleFontData`), so we do too.
    #[inline(always)]
    pub fn new(size: f32, face: Face) -> Metrics {
        let size = size.clamp(0.0, MAX_SIZE);
        let (ascent, descent) = if let Some(c) = face.chain() { Metrics::web(size, c) } else { Metrics::built(size) };
        Metrics { size, face, ascent, descent }
    }

    #[inline(always)]
    fn built(size: f32) -> (f32, f32) {
        (round(size * 1.069), round(size * 0.293))
    }

    /// The ascent and the descent of a web face. A pair comes back in registers. A `Metrics` would come back in memory, and then each caller
    /// of `new` and `of` would work out all fields, also the ones that it does not use.
    #[cold]
    #[inline(never)]
    fn web(size: f32, chain: u16) -> (f32, f32) {
        web::line_numbers(chain).map_or_else(|| Metrics::built(size), |(a, d, _)| (round(size * a), round(size * d)))
    }

    /// The `lineGap` of a web face in whole pixels. Only `line-height: normal` has it: the box of an inline element does not.
    #[cold]
    #[inline(never)]
    fn gap(size: f32, chain: u16) -> f32 {
        web::line_numbers(chain).map_or(0.0, |(_, _, g)| round(size * g))
    }

    /// The room above and below the baseline of a line with `line-height: normal`, for the line numbers of a face, in em. `None`: a built-in face.
    pub(crate) fn of_lines(size: f32, lines: Option<(f32, f32, f32)>) -> (f32, f32) {
        let Some((a, d, g)) = lines else { return Metrics::built(size) };
        let (a, d, g) = (round(size * a), round(size * d), round(size * g));
        let above = (g / 2.0).floor();
        (a + above, d + g - above)
    }

    #[inline(always)]
    pub fn of(style: &ComputedStyle) -> Metrics {
        Metrics::new(style.px(Property::FontSize), Face::of(style))
    }

    /// Pixels for a width in 1/1000 em, for the size that the letters have (`cut`).
    pub fn px(&self, units: Units) -> f32 {
        self.scale()(units)
    }

    /// `px` for many pieces of text: the size is cut once.
    #[inline(always)]
    pub fn scale(&self) -> impl Fn(Units) -> f32 + Copy + use<> {
        let (size, em) = (cut(self.size), self.face.per_em());
        move |units| units as f32 * size / em
    }

    /// Half the x-height as Chrome keeps it, rounded to 1/64 px (`vertical-align: middle`).
    pub fn half_x_height(&self) -> f32 {
        round(self.size * self.face.chain().and_then(web::font_units).unwrap_or(BUILT_IN_UNITS).0 * 32.0) / 64.0
    }

    /// The height of a line for `line-height: normal`: the ascent, the descent and the `lineGap` of a web font.
    pub fn normal_line_height(&self) -> f32 {
        self.ascent + self.descent + self.face.chain().map_or(0.0, |c| Metrics::gap(self.size, c))
    }

    /// The computed `line-height` in pixels: `normal`, a number (times the font size), or a length.
    pub fn line_height(&self, style: &ComputedStyle) -> f32 {
        let px = match style.get(Property::LineHeight) {
            // As in Chrome, the size goes to the nearest 1/64 px, and the product is cut to 1/64 px.
            Value::Number(n) => floor(round(self.size * 64.0) * n) / 64.0,
            Value::Keyword(Keyword::Normal) => self.normal_line_height(),
            // The cascade turns `em` and `%` into pixels.
            _ => round(style.px(Property::LineHeight) * 64.0) / 64.0,
        };
        px.clamp(0.0, crate::block::MAX_PX)
    }
}

/// The whole part of a length. `as` has extra steps for NaN and for numbers that do not fit: the processor gives `i64::MIN` for them, and a
/// length is never one.
#[inline(always)]
pub fn whole(x: f32) -> f32 {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{_mm_cvttss_si64, _mm_set_ss};
        // SAFETY: every x86-64 processor has SSE.
        unsafe { _mm_cvttss_si64(_mm_set_ss(x)) as f32 }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        x as i64 as f32
    }
}

/// `f32::round` for a length that is not negative. Like `floor`, the method is a call into the C library.
pub fn round(x: f32) -> f32 {
    let t = whole(x);
    if x - t >= 0.5 { t + 1.0 } else { t }
}

/// `f32::floor` for lengths. The plain method is a call into the C library on a build without SSE4.1, and a line calls it often.
pub fn floor(x: f32) -> f32 {
    let t = whole(x);
    if t > x { t - 1.0 } else { t }
}

/// A length cut down to 1/64 px, as Chrome's `LayoutUnit` does for line heights and `vertical-align`.
pub fn lu(px: f32) -> f32 {
    floor(px * 64.0) / 64.0
}

/// `px / n` cut to 1/64 px toward zero, as a division of a `LayoutUnit` in Chrome.
pub fn share(px: f32, n: f32) -> f32 {
    whole(px * 64.0 / n) / 64.0
}

/// Parts of a length that go to the 1/64 px grid one after the other, as the flex layout of Chrome does it: each one is rounded, and what the
/// rounding lost goes to the next one.
#[derive(Default)]
pub struct Parts(f64);

impl Parts {
    pub fn near(&mut self, px: f64) -> f32 {
        let want = px * 64.0 + self.0;
        let whole = (want + 0.5001).floor();
        self.0 = want - whole;
        (whole / 64.0) as f32
    }
}

/// The size that the letters of a font have in Chrome: cut down to 1/100 px (`FontDescription::EffectiveFontSize`), then to 1/64 px (FreeType).
/// `18.72` is a little less as a `f32`, so it gives 18.71.
pub fn cut(size: f32) -> f32 {
    lu(floor(size * 100.0) / 100.0)
}

/// The end of a piece of text on the 1/64 px grid: Chrome rounds the width of each text item up (`ShapeResult::SnappedWidth`).
/// A sum of `f32` that is on the grid can end a little above it, by a few of its last bits: that does not count.
pub fn lu_up(px: f32) -> f32 {
    let v = px * 64.0;
    -floor(v * 2.4e-7 - v) / 64.0
}

/// The width of one letter in a face. An accent that sits on the letter before it is 0. Zero-width spaces and joiners are 0.
/// Noto Sans has the letters of its table. The others have the width that they have in Noto Sans Mono: 0.6 em, 0 or 1 em. (Paint draws the
/// arrows, math signs and shapes that Noto Sans lacks with the Noto Sans Mono glyph.)
pub fn width_of(face: Face, c: char) -> Units {
    if let Some(chain) = face.chain() {
        return web::width_of(chain, c);
    }
    built_width_of(face, c)
}

/// `width_of` for a built-in face: a loop over the letters of one run calls this, and tests for a web face once, outside.
#[inline(never)]
pub(crate) fn built_width_of(face: Face, c: char) -> Units {
    if face == Face::Upright {
        return if has_width(c) { STANDING } else { 0 };
    }
    match raw_width_of(face, c) {
        MALAYALAM => malayalam_width_of(face, c),
        w => w,
    }
}

/// `raw_width_of` gives this for a Malayalam letter: its width needs the shaper.
const MALAYALAM: Units = Units::MAX;

/// `width_of`, but `MALAYALAM` for a Malayalam letter. Not for `Face::Upright`.
#[inline(always)]
fn raw_width_of(face: Face, c: char) -> Units {
    let cp = c as u32;
    // The callers have sent a web face to `web` already.
    if !matches!(face, Face::Mono | Face::MonoBold) {
        if cp < 0x80 {
            return face.ascii_built()[cp as usize] as Units;
        }
        let table: &[(u32, u16)] = match face {
            Face::SansBold => &advances::BOLD,
            Face::Serif => &advances::SERIF,
            Face::SerifBold => &advances::SERIF_BOLD,
            _ => &advances::REGULAR,
        };
        if let Ok(i) = table.binary_search_by_key(&cp, |&(cp, _)| cp) {
            return table[i].1 as Units;
        }
    }
    if shape::is_malayalam(c) {
        return MALAYALAM;
    }
    mono_width_of(cp)
}

/// The width of a letter in Noto Sans Mono, and of a letter that no face has.
fn mono_width_of(cp: u32) -> Units {
    if cp < 0x300 {
        // Latin, the most common case: one compare. (The soft hyphen U+00AD is only drawn at a line break.)
        return if cp == 0xad { 0 } else { LETTER };
    }
    if is_wide(cp) {
        return WIDE;
        // Before the table of accents: no wide letter is an accent, and Chinese text skips the search.
    }
    if matches!(cp, 0x200b..=0x200f | 0x2060 | 0xfeff) || bare_unicode::find(bare_unicode::tables::MARKS, cp).is_some() {
        return 0;
    }
    LETTER
}

/// Does a letter have a width? An accent that sits on the letter before it has none. (`letter-spacing` comes after a letter, not after an accent.)
pub fn has_width(c: char) -> bool {
    mono_width_of(c as u32) != 0
}

/// Is it a letter of the "wide" set of Unicode (East Asian Width W and F): Chinese, Japanese, Korean, full-width forms
/// and most emoji. Only the big blocks are here: a short list, and no table.
fn is_wide(cp: u32) -> bool {
    matches!(cp,
        0x1100..=0x115f | 0x2e80..=0x303e | 0x3041..=0x33ff | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xa000..=0xa4cf
        | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xff60 | 0xffe0..=0xffe6
        | 0x1f300..=0x1f64f | 0x1f900..=0x1f9ff | 0x20000..=0x2fffd | 0x30000..=0x3fffd)
}

/// The width of a piece of text with no spaces. Plain ASCII is the fast case.
pub fn width(face: Face, text: &str) -> Units {
    if let Some(chain) = face.chain() {
        return web::width(chain, text);
    }
    if text.is_ascii() {
        return ascii_width(face, text.as_bytes());
    }
    if face == Face::Upright {
        return text.chars().map(|c| width_of(face, c)).sum();
    }
    let mut sum: Units = 0;
    for c in text.chars() {
        match raw_width_of(face, c) {
            MALAYALAM => return widths(face, text).fold(0, |sum: Units, (_, w)| sum.saturating_add(w)),
            w => sum = sum.saturating_add(w),
            // `saturating_add`: a sum that is too big stops at the largest `u32`, and does not wrap round to a small number.
        }
    }
    sum
}

/// Every face draws Malayalam with the built-in Noto Sans Malayalam face, so a letter has that width. A cluster has its shaped width
/// (`widths`). Out of line: the common letters keep a small `width_of`.
#[cold]
#[inline(never)]
fn malayalam_width_of(face: Face, c: char) -> Units {
    shape::advance(face.is_bold(), c)
}

/// Each letter of `text` with its width. A Malayalam cluster is shaped as one (`shape.rs`): its first letter has the width of the
/// cluster, and the others 0. A loop that adds up the widths of letters uses this, so that it agrees with `width` and with paint.
pub fn widths(face: Face, text: &str) -> impl Iterator<Item = (char, Units)> + '_ {
    let mut cluster = 0;
    // A web face gives its letters from the shaper at once. The others have none of this.
    let web = if let Some(chain) = face.chain() { web::widths(chain, text) } else { Vec::new() };
    let mut web = web.into_iter();
    let is_web = face.chain().is_some();
    text.char_indices().map(move |(i, c)| {
        if is_web {
            return web.next().unwrap_or((c, 0));
        }
        if i < cluster {
            return (c, 0);
        }
        if !shape::is_malayalam(c) {
            return (c, width_of(face, c));
        }
        cluster = shape::cluster_end(text, i);
        (c, shape::shape(face.is_bold(), &text[i..cluster]).width)
    })
}

/// The width of ASCII text: one byte is one letter.
pub fn ascii_width(face: Face, text: &[u8]) -> Units {
    if let Some(chain) = face.chain() {
        return web::width(chain, std::str::from_utf8(text).unwrap_or_default());
    }
    if face.is_mono() {
        return (text.len() as Units).saturating_mul(LETTER);
    }
    let table = face.ascii();
    text.iter().fold(0, |sum: Units, &b| sum.saturating_add(table[b as usize & 127] as Units))
}

/// `letter-spacing` and `word-spacing` of a style, in pixels. `spaced`: `Styles::spaced`, false for most pages.
pub fn spacing(spaced: bool, style: &ComputedStyle) -> (f32, f32) {
    // Chrome cuts both to 1/65536 of a pixel (`TextRunLayoutUnit`).
    let cut = |p| (style.px(p) * 65536.0).trunc() / 65536.0;
    if spaced { (cut(Property::LetterSpacing), cut(Property::WordSpacing)) } else { (0.0, 0.0) }
}

/// The distance between two tab stops, in pixels (`tab-size`: 8 spaces, or a length).
pub fn tab(style: &ComputedStyle, m: &Metrics, (letter, word): (f32, f32)) -> f32 {
    let count = match if style.has(bare_css::rare::groups::TAB) { style.pictures().find(Property::TabSize) } else { None } {
        Some(Value::Length(bare_css::values::Length::Px(x))) => return x,
        Some(Value::Number(n)) => n,
        _ => 8.0,
    };
    m.px(m.face.space()) * count + count * (letter + word)
}

/// The width that `letter-spacing` and `word-spacing` add to a piece of text: `letter` after each letter (also the last one,
/// as in Chrome), and `word` more after each space. An accent that sits on a letter is no letter of its own.
pub fn extra(text: &str, (letter, word): (f32, f32)) -> f32 {
    let (mut letters, mut spaces) = (0u32, 0u32);
    for c in text.chars() {
        letters += has_width(c) as u32;
        spaces += (c == ' ' || c == '\u{a0}') as u32;
    }
    letters as f32 * letter + spaces as f32 * word
}

/// The same for a run of spaces of this width in a face (a run of collapsing spaces is one space).
pub fn extra_spaces(face: Face, width: Units, (letter, word): (f32, f32)) -> f32 {
    // The kerning with the next letter is in the width too.
    ((width + face.space() / 2) / face.space()) as f32 * (letter + word)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::tests::rect_in;

    /// The width of `text` in an inline-block box (shrink-to-fit: the width of its text) at 16 px.
    fn width_of_text(style: &str, text: &str) -> f32 {
        rect_in(&format!("<span id=x style='display:inline-block;font-size:16px;{style}'>{text}</span>"), "", "", "x").w
    }

    /// The advances here are from `hmtx` of the font files: W 930, i 258, l 258 in Noto Sans Regular; W 967, i 299, l 298 in Bold.
    /// `the_advance_tables_match_the_font_files` (bare-paint) checks the tables against the files.
    #[test]
    fn sans_serif_text_uses_the_advances_of_noto_sans() {
        let sans = width_of_text("font-family: sans-serif", "Wil");
        assert!((sans - (930 + 258 + 258) as f32 * 16.0 / 1000.0).abs() < 1.0 / 64.0, "{sans}");
        assert!((sans - 3.0 * 0.6 * 16.0).abs() > 1.0, "not three letters of 0.6 em");
        assert_eq!(width_of_text("", "Wil"), sans, "the initial family is sans-serif");
        assert_eq!(width_of_text("font-family: Verdana, Geneva, sans-serif", "Wil"), sans);
    }

    #[test]
    fn monospace_text_keeps_0_6_em_a_letter() {
        for family in ["monospace", "Courier New", "Menlo, sans-serif"] {
            let w = width_of_text(&format!("font-family: {family}"), "Wil");
            assert!((w - 3.0 * 0.6 * 16.0).abs() < 1.0 / 64.0, "{family}: {w}");
        }
        assert!((width_of_text("", "<code>Wil</code>") - 3.0 * 0.6 * 16.0).abs() < 1.0 / 64.0, "the UA sheet: `code` is monospace");
    }

    #[test]
    fn the_first_family_decides() {
        let sans = width_of_text("font-family: sans-serif", "Wil");
        assert_eq!(width_of_text("font-family: \"Unknown\", monospace", "Wil"), sans);
        assert_eq!(width_of_text("font-family: Verdana, monospace", "Wil"), sans);
    }

    #[test]
    fn bold_sans_uses_the_bold_advances() {
        let bold = width_of_text("font-family: sans-serif; font-weight: bold", "Wil");
        assert!((bold - (967 + 299 + 298) as f32 * 16.0 / 1000.0).abs() < 1.0 / 64.0, "{bold}");
        assert_eq!(width_of_text("font-weight: 600", "Wil"), bold, "600 is bold, as in paint");
        assert_eq!(width_of_text("font-weight: 500", "Wil"), width_of_text("", "Wil"), "500 is regular, as in paint");
        let mono = width_of_text("font-family: monospace; font-weight: bold", "Wil");
        assert!((mono - 3.0 * 0.6 * 16.0).abs() < 1.0 / 64.0, "bold mono has the same advance: {mono}");
    }

    #[test]
    fn advances_by_face() {
        assert_eq!(width_of(Face::Sans, 'W'), 930);
        assert_eq!(width_of(Face::SansBold, 'W'), 967);
        assert_eq!(width_of(Face::Mono, 'W'), LETTER);
        assert_eq!(width_of(Face::MonoBold, 'W'), LETTER);
        assert_eq!(width_of(Face::Sans, ' '), 260);
        assert_eq!(width(Face::Sans, "Wil"), 1446);
        assert_eq!(width_of(Face::Sans, '\u{e9}'), 564, "a letter of Latin-1 is in the table");
        assert_eq!(width_of(Face::SansBold, '\u{e9}'), 597);
        assert_eq!(width_of(Face::Sans, '\u{301}'), 0, "an accent has no width");
        assert_eq!(width_of(Face::Sans, '\u{ad}'), 0, "the soft hyphen");
        assert_eq!(width_of(Face::Sans, '\u{4e2d}'), WIDE, "Chinese: 1 em");
        for c in ['\u{2190}', '\u{21d4}', '\u{221a}', '\u{221e}', '\u{2248}', '\u{2260}', '\u{2264}', '\u{2265}', '\u{25a0}', '\u{25cf}', '\u{25ff}'] {
            assert_eq!(width_of(Face::Sans, c), LETTER, "{c:?}: Noto Sans lacks it, paint takes the Mono glyph, and layout uses 0.6 em");
            assert_eq!(width_of(Face::SansBold, c), LETTER, "{c:?}");
        }
        assert_eq!(width_of(Face::Serif, 'W'), 1047);
        assert_eq!(width_of(Face::SerifBold, 'W'), 1067);
        assert_eq!(width_of(Face::Serif, ' '), 260);
        assert_eq!(width_of(Face::SerifBold, ' '), 260);
        assert_eq!(width(Face::Serif, "Wil"), 1047 + 320 + 310);
        assert_eq!(width(Face::SerifBold, "Wil"), 1067 + 352 + 352);
        assert_eq!(width_of(Face::Serif, '\u{e9}'), 535, "a letter of Latin-1 is in the table");
        assert_eq!(width_of(Face::SerifBold, '\u{e9}'), 572);
        assert_eq!(width_of(Face::Serif, '\u{4e2d}'), WIDE);
        assert_eq!(width_of(Face::Serif, '\u{2190}'), LETTER, "Noto Serif lacks the arrows as well");
    }

    #[test]
    fn serif_families_choose_the_serif_face() {
        let w = |css: &str| width_of_text(css, "Wil");
        let (regular, bold) = (w("font-family: Georgia, serif"), w("font-family: serif; font-weight: bold"));
        assert!((regular - (1047 + 320 + 310) as f32 * 16.0 / 1000.0).abs() < 1.0 / 64.0, "{regular}");
        assert!((bold - (1067 + 352 + 352) as f32 * 16.0 / 1000.0).abs() < 1.0 / 64.0, "{bold}");
        assert_eq!(w("font-family: Verdana, serif"), w(""), "the first entry decides");
        assert_eq!(Metrics::new(16.0, Face::Serif), Metrics::new(16.0, Face::Sans), "the line numbers are the same");
    }
}
