//! Text: cut the text of a page into words and spaces, follow the `white-space` rules, and measure each piece.
//!
//! In HTML, `a    b` and `a\n\n  b` both show as `a b`: a run of spaces, tabs and newlines is one space ("collapsing").
//! A space at the start or the end of a line is not shown. `white-space` changes this:
//!
//! ```text
//!               spaces     newlines   lines wrap
//! normal        collapse   collapse   yes
//! nowrap        collapse   collapse   no
//! pre           keep       keep       no
//! pre-wrap      keep       keep       yes
//! pre-line      collapse   keep       yes
//! break-spaces  keep       keep       yes
//! ```
//!
//! How real browsers do it: Chrome (LayoutNG) copies the text of a whole paragraph into one new string, with the
//! spaces already collapsed and `text-transform` already done (`NGInlineItemsBuilder`). It keeps a map from the places
//! in that string back to the places in the DOM (`NGOffsetMapping`), for the caret and for selection. Firefox keeps a
//! transformed copy of the text in each text run (`gfxTextRun`). Both pay with a second copy of all the text on the page.
//!
//! Our choice: no copy. A `Piece` is a range of bytes in the text of one DOM node, with its width. A run of spaces is
//! one `Space` piece, and paint draws it as one space. So the text of the page stays in one place, the DOM's text buffer,
//! and paint reads it from there. The one thing that crosses text nodes is whether the last piece was a space: in
//! `a <b> b</b>` the space in the `b` element is thrown away. `Flow` carries it from one node to the next.
//!
//! Comments compare Rust with JavaScript, because you know JS.

use crate::advances;
use crate::font::{self, Face, Metrics, Units};
use bare_css::cascade::ComputedStyle;
use bare_css::values::{Keyword, Property, Value};
use icu_segmenter::{LineSegmenter, options::LineBreakOptions};

/// The `white-space` rules of a box, as three switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhiteSpace {
    /// A run of spaces is one space.
    pub collapse: bool,
    /// A newline ends the line.
    pub newlines: bool,
    /// A line may break at a space when the next word does not fit.
    pub wrap: bool,
}

impl WhiteSpace {
    pub fn of(style: &ComputedStyle) -> WhiteSpace {
        let (collapse, newlines, wrap) = match style.get(Property::WhiteSpace) {
            Value::Keyword(Keyword::Nowrap) => (true, false, false),
            Value::Keyword(Keyword::Pre) => (false, true, false),
            Value::Keyword(Keyword::PreWrap | Keyword::BreakSpaces) => (false, true, true),
            Value::Keyword(Keyword::PreLine) => (true, true, true),
            _ => (true, false, true),
            // `normal`
        };
        WhiteSpace { collapse, newlines, wrap }
    }
}

/// The effective policy; no-wrap white-space always wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wrap {
    Normal,
    BreakWord,
    Anywhere,
    All,
}

impl Wrap {
    pub(crate) fn of(style: &ComputedStyle, ws: WhiteSpace) -> Self {
        if !ws.wrap { return Self::Normal; }
        if style.get(Property::WordBreak) == Value::Keyword(Keyword::BreakAll) { return Self::All; }
        match style.get(Property::OverflowWrap) {
            Value::Keyword(Keyword::Anywhere) => Self::Anywhere,
            Value::Keyword(Keyword::BreakWord) => Self::BreakWord,
            _ => Self::Normal,
        }
    }

    pub(crate) fn min_content(self) -> bool { matches!(self, Self::Anywhere | Self::All) }
}

/// Segment one affected unbreakable unit, including seams between DOM text nodes.
/// Callers retain the source ranges; ICU returns UTF-8 byte boundaries in this join.
pub(crate) fn grapheme_breaks<'a>(parts: impl Iterator<Item = &'a str>) -> Vec<usize> {
    let mut joined = String::new();
    for part in parts { joined.push_str(part); }
    icu_segmenter::GraphemeClusterSegmenter::new().segment_str(&joined).collect()
}

/// The same case conversion as Pieces::width, with word-start state across sources.
/// Spacing still counts source letters, as font::extra does.
pub fn transformed_width(face: Face, c: char, transform: Transform, word_start: &mut bool) -> Units {
    let width = match transform {
        Transform::Upper => c.to_uppercase().map(|u| font::width_of(face, u)).sum(),
        Transform::Lower => c.to_lowercase().map(|l| font::width_of(face, l)).sum(),
        Transform::Capitalize if *word_start => c.to_uppercase().map(|u| font::width_of(face, u)).sum(),
        Transform::Caps(caps) => caps.width(face, c.encode_utf8(&mut [0; 4])),
        _ => font::width_of(face, c),
    };
    *word_start = matches!(c, ' ' | '\t' | '\n');
    width
}

/// `text-transform`: the letters change case when they are shown. The DOM keeps the text as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transform {
    None,
    Upper,
    Lower,
    /// The first letter of each word.
    Capitalize,
    /// `font-variant-caps`.
    Caps(Caps),
}

/// The small capitals of a style. The fonts have none of their own: Chrome draws capitals at 0.7 of the size, in whole pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    kind: CapsKind,
    /// The size of a small capital, in parts of `ONE` of the size of the text. Two bytes: `Transform` is copied for each word.
    ratio: u16,
}

const ONE: u32 = 1 << 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CapsKind {
    /// `small-caps`: the small letters.
    Small,
    /// `small-caps` with `text-transform: lowercase`: all letters.
    Letters,
    /// `all-small-caps`: all of the text, the spaces and the digits too.
    All,
    /// `all-small-caps` with a `text-transform` that gives all letters one case: small letters (`true`) or capitals.
    AllOf(bool),
    /// `unicase`: all but the small letters, which stay as they are.
    Unicase,
}

impl Caps {
    /// Is `c` drawn at the small size, and is it a small letter? Text with one answer is shaped alone: no kerning goes across.
    pub fn part(self, c: char) -> (bool, bool) {
        let lower = match self.kind {
            CapsKind::Letters | CapsKind::AllOf(true) => c.is_lowercase() || c.is_uppercase(),
            CapsKind::AllOf(false) => false,
            _ => c.is_lowercase(),
        };
        (matches!(self.kind, CapsKind::All | CapsKind::AllOf(_)) || lower != (self.kind == CapsKind::Unicase), lower)
    }

    /// The size of a small capital in text of this size.
    pub fn small(size: f32) -> f32 {
        (size * 0.7).round()
    }

    fn scaled(self, w: Units, small: bool) -> Units {
        if small { (u64::from(w) * u64::from(self.ratio) / u64::from(ONE)) as Units } else { w }
    }

    /// Add `c` as it is drawn.
    pub fn show(self, c: char, out: &mut String) {
        if self.kind == CapsKind::Unicase { out.push(c) } else { out.extend(c.to_uppercase()) }
    }

    /// The width of `word`. Not inline: the loop of text with no small capitals is hot.
    #[cold]
    #[inline(never)]
    fn width(self, face: Face, word: &str) -> Units {
        let (mut sum, mut part, mut rest) = (0, String::with_capacity(word.len()), word.chars().peekable());
        while let Some(&c) = rest.peek() {
            let kind = self.part(c);
            part.clear();
            while let Some(c) = rest.next_if(|&c| self.part(c) == kind) {
                self.show(c, &mut part);
            }
            sum += self.scaled(font::width(face, &part), kind.0);
        }
        sum
    }

    /// The kerning of the letters `a` and `b`, one of them a space.
    fn kerning(self, chain: u16, a: char, b: char) -> i32 {
        let kind = self.part(a);
        if self.part(b) != kind {
            return 0;
        }
        let shown = |c: char| if self.kind == CapsKind::Unicase { c } else { c.to_uppercase().next().unwrap_or(c) };
        let kern = crate::web::kerning(chain, shown(a), shown(b));
        if kind.0 { (i64::from(kern) * i64::from(self.ratio) / i64::from(ONE)) as i32 } else { kern }
    }
}

impl Transform {
    pub fn of(style: &ComputedStyle) -> Transform {
        if style.has(bare_css::rare::groups::FLOW)
            && let Some(t) = Transform::caps(style)
        {
            return t;
        }
        match style.get(Property::TextTransform) {
            Value::Keyword(Keyword::Uppercase) => Transform::Upper,
            Value::Keyword(Keyword::Lowercase) => Transform::Lower,
            Value::Keyword(Keyword::Capitalize) => Transform::Capitalize,
            _ => Transform::None,
        }
    }

    /// `font-variant-caps`, if it changes a letter.
    #[inline(never)]
    fn caps(style: &ComputedStyle) -> Option<Transform> {
        let kind = match style.pictures().find(Property::FontVariantCaps)? {
            Value::Keyword(Keyword::SmallCaps | Keyword::PetiteCaps) => CapsKind::Small,
            Value::Keyword(Keyword::AllSmallCaps | Keyword::AllPetiteCaps) => CapsKind::All,
            Value::Keyword(Keyword::Unicase) => CapsKind::Unicase,
            _ => return None,
        };
        let kind = match style.get(Property::TextTransform) {
            // Capitals from `text-transform` have no small letter left.
            Value::Keyword(Keyword::Uppercase) if kind == CapsKind::Small => return Some(Transform::Upper),
            Value::Keyword(Keyword::Lowercase) if kind == CapsKind::Small => CapsKind::Letters,
            Value::Keyword(k @ (Keyword::Uppercase | Keyword::Lowercase)) if kind == CapsKind::All => CapsKind::AllOf(k == Keyword::Lowercase),
            _ => kind,
        };
        let size = style.px(Property::FontSize);
        let ratio = if size > 0.0 { (Caps::small(size) / font::cut(size) * ONE as f32) as u16 } else { 0 };
        Some(Transform::Caps(Caps { kind, ratio }))
    }
}

/// One piece of the text of a node. `start` and `end` are byte places in the text of that node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    /// Letters with no space between them. The word may go on in the next text node: `a<b>b</b>` is one word.
    Word { start: u32, end: u32, width: Units },
    /// The start of a word, up to a place where a line may break with no space: `line-` of `line-height`.
    Part { start: u32, end: u32, width: Units },
    /// Spaces. With `collapse`, the whole run of spaces, tabs and newlines is one space wide. A line may break after it.
    Space { start: u32, end: u32, width: Units },
    /// A newline that ends the line (`pre`, `pre-wrap`, `pre-line`).
    Newline { at: u32 },
    /// A tab that is kept (`pre`, `pre-wrap`). It goes to the next tab stop: the line breaker knows where that is.
    Tab { at: u32 },
}

/// What one text node tells the next one in the same paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flow {
    /// The last piece was a space, or this is the start of a line. A collapsible space here is thrown away.
    pub after_space: bool,
}

impl Flow {
    /// The start of a paragraph: as after a space, so that the spaces at the start are thrown away.
    pub fn new() -> Flow {
        Flow { after_space: true }
    }
}

impl Default for Flow {
    fn default() -> Flow {
        Flow::new()
    }
}

/// The pieces of the text of one node. JS: like a generator that yields `Piece`s.
pub struct Pieces<'t> {
    text: &'t str,
    pos: usize,
    ws: WhiteSpace,
    transform: Transform,
    face: Face,
    /// The advances of the letters (`stops`), and is a word of them as wide as their sum? Not when `text-transform` changes the letters.
    table: &'static [u16; 256],
    plain: bool,
    /// The width of a space in the face.
    space: Units,
    /// Are all spaces this wide? A web face can kern them, and `font-variant-caps` can make them small.
    even: bool,
    /// Do all runs of spaces, tabs and newlines give one space of this width?
    simple: bool,
    /// The tables of a web face that has all of printable ASCII (`web::ascii_tables`), so a word needs no look at the faces.
    ascii: Option<std::sync::Arc<crate::face_tables::FaceTables>>,
    flow: &'t mut Flow,
    // `&mut`: the iterator changes the `Flow` of its caller, so the next text node sees where this one ended.
}

/// Cut the text of a node into pieces.
pub fn pieces<'t>(text: &'t str, ws: WhiteSpace, transform: Transform, face: Face, flow: &'t mut Flow) -> Pieces<'t> {
    // A built-in face has the width of a space in its table. A web face is out of line.
    if let Some(chain) = face.chain() {
        let ascii = if matches!(transform, Transform::None) { crate::web::ascii_tables(chain) } else { None };
        return Pieces { text, pos: 0, ws, transform, face, table: stops_of(face.built_in()), plain: false, space: face.space(), even: false, simple: false, ascii, flow };
    }
    let table = stops_of(face);
    let even = !matches!(transform, Transform::Caps(_));
    Pieces { text, pos: 0, ws, transform, face, table, plain: matches!(transform, Transform::None), space: (table[b' ' as usize] & !STOP) as Units, even, simple: even && ws.collapse && !ws.newlines, ascii: None, flow }
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n')
    // The HTML parser already turned `\r` into `\n`. The form feed (`\x0c`) stays a letter, as in Chrome.
}

/// The advance of each ASCII letter, with `STOP` on a byte that ends the word, that a line may break next to, or that is not
/// ASCII. So a word needs one look at each letter.
const STOP: u16 = 0x8000;

const fn stops(advances: &[u16; 128]) -> [u16; 256] {
    let mut t = [STOP; 256];
    let mut i = 0;
    while i < 128 {
        t[i] = advances[i] | if matches!(i as u8, b' ' | b'\t' | b'\n' | b'-' | b'?' | b'(' | b'<' | b'[' | b'{') { STOP } else { 0 };
        i += 1;
    }
    t
}

#[inline(always)]
fn stops_of(face: Face) -> &'static [u16; 256] {
    static MONO: [u16; 256] = stops(&[font::LETTER as u16; 128]);
    static BOLD: [u16; 256] = stops(&advances::BOLD_ASCII);
    static SERIF: [u16; 256] = stops(&advances::SERIF_ASCII);
    static SERIF_BOLD: [u16; 256] = stops(&advances::SERIF_BOLD_ASCII);
    static UPRIGHT: [u16; 256] = stops(&[font::STANDING as u16; 128]);
    static REGULAR: [u16; 256] = stops(&advances::REGULAR_ASCII);
    match face {
        Face::Mono | Face::MonoBold => &MONO,
        Face::SansBold => &BOLD,
        Face::Serif => &SERIF,
        Face::SerifBold => &SERIF_BOLD,
        Face::Upright => &UPRIGHT,
        _ => &REGULAR,
    }
}

/// May a line break between two ASCII letters? The table of Chrome 159, asked for each pair (`kFastLineBreakTable`). It is
/// not the table of Unicode: no break after a `/`. A digit after a `-` also needs a letter or a digit before the `-`.
fn breaks_between(a: u8, b: u8) -> bool {
    match a {
        b'-' => !matches!(b, b'!' | b'$' | b')' | b',' | b'.' | b'/' | b':' | b';' | b'>' | b'?' | b']' | b'}' | 0..=b' ' | 127),
        b'?' => !matches!(b, b'!' | b'"' | b'\'' | b')' | b',' | b'.' | b'/' | b':' | b';' | b'?' | b']' | b'}' | 0..=b' ' | 127),
        b'(' | b'<' | b'[' | b'{' | b'$' | b'\'' | b'/' | b'@' | b'^' | b'_' | b'`' | 0..=b' ' | 127.. => false,
        _ => !a.is_ascii_alphanumeric() && matches!(b, b'(' | b'<' | b'[' | b'{'),
    }
}

/// May a line break between the text of a node and the text of the next one? `foo-<b>bar</b>`.
#[inline(always)]
pub fn breaks(before: &str, text: &str) -> bool {
    match (before.as_bytes().last(), text.as_bytes().first()) {
        (Some(&a), Some(&b)) if (a | b) >= 0x80 => breaks_wide(before, text),
        (Some(&a), Some(&b)) => !a.is_ascii_alphanumeric() && breaks_between(a, b),
        _ => false,
    }
}

#[cold]
#[inline(never)]
fn breaks_wide(before: &str, text: &str) -> bool {
    let (Some(a), Some(b)) = (before.chars().next_back(), text.chars().next()) else { return false };
    let pair = String::from_iter([a, b]);
    wide_break(&pair, 0) == Some(a.len_utf8())
}

/// The first place in `text` after `from` where Unicode lets a line break (UAX 14), up to the first space. Chrome asks ICU
/// too for a pair with a letter outside Latin-1.
#[cold]
#[inline(never)]
fn wide_break(text: &str, from: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut seen = from;
    for b in LineSegmenter::new_for_non_complex_scripts(LineBreakOptions::default()).segment_str(&text[from..]) {
        let at = from + b;
        if bytes[seen..at].iter().any(|&b| is_space(b)) || at == bytes.len() || is_space(bytes[at]) {
            return None;
        }
        seen = at;
        // A soft hyphen is not shown yet when a line breaks there, so no line breaks there.
        if at > from && !text[..at].ends_with('\u{ad}') && (bytes[at] >= 0x80 || bytes[at - 1] >= 0x80 || breaks_between(bytes[at - 1], bytes[at])) {
            return Some(at);
        }
    }
    None
}

impl Iterator for Pieces<'_> {
    type Item = Piece;

    fn next(&mut self) -> Option<Piece> {
        let bytes = self.text.as_bytes();
        loop {
            let start = self.pos;
            let &b = bytes.get(start)?;
            if !is_space(b) {
                // A word: up to the next space, or to a place where a line may break.
                // One pass finds the end and adds up the widths, up to a byte that needs a closer look.
                let table = self.table;
                let (mut sum, mut end) = (0u64, start);
                while let Some(&b) = bytes.get(end)
                    && let w = table[b as usize]
                    && w & STOP == 0
                {
                    sum += w as u64;
                    end += 1;
                }
                if !self.plain || bytes.get(end).is_some_and(|&b| !is_space(b)) {
                    return Some(self.word(start, end, sum));
                }
                self.pos = end;
                self.flow.after_space = false;
                return Some(Piece::Word { start: start as u32, end: end as u32, width: sum.min(Units::MAX as u64) as Units });
            }
            if self.simple {
                self.pos = bytes[start..].iter().position(|&b| !is_space(b)).map_or(bytes.len(), |i| start + i);
                if std::mem::replace(&mut self.flow.after_space, true) {
                    continue;
                }
                return Some(Piece::Space { start: start as u32, end: self.pos as u32, width: self.space });
            }
            if !self.ws.collapse {
                // Spaces are kept: each space is one space wide, each tab and newline is a piece of its own.
                self.flow.after_space = true;
                self.pos += 1;
                match b {
                    b'\n' if self.ws.newlines => return Some(Piece::Newline { at: start as u32 }),
                    b'\t' => return Some(Piece::Tab { at: start as u32 }),
                    _ => {
                        let end = bytes[start..].iter().position(|&b| b != b' ').map_or(bytes.len(), |i| start + i);
                        self.pos = end.max(start + 1);
                        let count = (self.pos - start) as Units;
                        return Some(Piece::Space { start: start as u32, end: self.pos as u32, width: self.space_width(self.pos, count) });
                    }
                }
            }
            // Spaces collapse. With `pre-line` a newline still ends the line, and the spaces around it go.
            let end = bytes[start..].iter().position(|&b| !is_space(b)).map_or(bytes.len(), |i| start + i);
            if self.ws.newlines
                && let Some(i) = bytes[start..end].iter().position(|&b| b == b'\n')
            {
                self.pos = start + i + 1;
                self.flow.after_space = true;
                return Some(Piece::Newline { at: (start + i) as u32 });
            }
            self.pos = end;
            if self.flow.after_space {
                continue;
                // A second space in a row, or a space at the start of a line: nothing to show.
            }
            self.flow.after_space = true;
            return Some(Piece::Space { start: start as u32, end: end as u32, width: self.space_width(end, 1) });
        }
    }
}

impl Pieces<'_> {
    /// `width` for a web face, with the kerning of the last letter and the space after it. The kerning of a space and the letter after it is
    /// in the width of the space (`space_width`): it goes with the space at the start and the end of a line.
    #[cold]
    #[inline(never)]
    fn web_width(&self, chain: u16, start: usize, end: usize) -> Units {
        let word = &self.text[start..end];
        let face = Face::web(chain);
        let width = match self.transform {
            Transform::None => {
                let (text, len) = (&self.text[start..], end - start);
                self.ascii.as_ref().and_then(|t| t.ascii_width(text, len)).unwrap_or_else(|| crate::web::width_in(chain, text, 0..len))
            }
            Transform::Caps(caps) => {
                let width = caps.width(face, word);
                let after = self.text[end..].chars().next().and_then(|c| one(c, self.ws, self.transform, false)).filter(|&c| c == ' ');
                let kern = after.zip(word.chars().next_back()).map_or(0, |(space, last)| caps.kerning(chain, last, space));
                return width.saturating_add_signed(kern);
            }
            // Shaped as the letters that paint draws, so with their kerning, and with the space after the word.
            t => {
                let bytes = self.text.as_bytes();
                let mut shown = String::with_capacity(word.len() + 1);
                let mut chars = word.chars();
                if t == Transform::Capitalize && self.flow.after_space {
                    shown.extend(chars.next().into_iter().flat_map(char::to_uppercase));
                }
                match t {
                    Transform::Upper => shown.extend(chars.flat_map(char::to_uppercase)),
                    Transform::Lower => shown.extend(chars.flat_map(char::to_lowercase)),
                    _ => shown.push_str(chars.as_str()),
                }
                let to = shown.len();
                shown.extend((bytes.get(end) == Some(&b' ')).then_some(' '));
                crate::web::width_in(chain, &shown, 0..to)
            }
        };
        // A newline that shows as a space.
        if self.ws.collapse && !self.ws.newlines && matches!(self.text.as_bytes().get(end), Some(b'\n' | b'\t')) {
            let last = word.chars().next_back().and_then(|c| one(c, self.ws, self.transform, false));
            return width.saturating_add_signed(last.map_or(0, |c| crate::web::kerning(chain, c, ' ')));
        }
        width
    }

    /// The width of `count` spaces with the text from `end` after them.
    #[inline(always)]
    fn space_width(&self, end: usize, count: Units) -> Units {
        let width = count.saturating_mul(self.space);
        if self.even { width } else { self.kerned_space(end, width) }
    }

    #[cold]
    #[inline(never)]
    fn kerned_space(&self, end: usize, width: Units) -> Units {
        if let Transform::Caps(caps) = self.transform {
            let next = self.text[end..].chars().next().filter(|c| !matches!(c, ' ' | '\t' | '\n'));
            let kern = self.face.chain().zip(next).map_or(0, |(chain, c)| caps.kerning(chain, ' ', c));
            return caps.scaled(width, caps.part(' ').0).saturating_add_signed(kern);
        }
        let Some(chain) = self.face.chain() else { return width };
        let next = self.text[end..].chars().next().and_then(|c| one(c, self.ws, self.transform, true));
        let kern = |c| match &self.ascii {
            Some(t) if matches!(c, ' '..='~') => t.after_space(c),
            _ => crate::web::after_space(chain, c),
        };
        width.saturating_add_signed(next.map_or(0, kern))
    }

    /// The rest of the word from `start`, with a byte at `end` that is not a plain letter. `sum`: the width up to there.
    #[inline(never)]
    fn word(&mut self, start: usize, mut end: usize, mut sum: u64) -> Piece {
        let bytes = self.text.as_bytes();
        let mut ascii = true;
        let part = loop {
            let Some(&b) = bytes.get(end).filter(|&&b| !is_space(b)) else { break false };
            let w = self.table[b as usize];
            let (to, part) = if w & STOP == 0 { (end + 1, false) } else { self.look(start, end, b) };
            if to > end {
                sum += (w & !STOP) as u64;
            }
            // The letters outside ASCII have no width in the table.
            ascii &= b < 0x80;
            end = to;
            if part {
                break true;
            }
        };
        self.pos = end;
        let mut width = if ascii && self.plain {
            sum.min(Units::MAX as u64) as Units
        } else if ascii && self.even && matches!(self.transform, Transform::Upper) {
            bytes[start..end].iter().map(|b| Units::from(self.table[b.to_ascii_uppercase() as usize] & !STOP)).fold(0, Units::saturating_add)
        } else {
            self.width(start, end)
        };
        if part && let Some(chain) = self.face.chain() {
            // The rest of the word is most often on the same line: the two parts are kerned.
            let at = |c: Option<char>| c.and_then(|c| one(c, self.ws, self.transform, false));
            if let (Some(a), Some(b)) = (at(self.text[start..end].chars().next_back()), at(self.text[end..].chars().next())) {
                width = width.saturating_add_signed(crate::web::kerning(chain, a, b));
            }
        }
        self.flow.after_space = false;
        let (start, end) = (start as u32, end as u32);
        if part { Piece::Part { start, end, width } } else { Piece::Word { start, end, width } }
    }

    /// A byte of the word from `start` that is not a plain letter: where the word goes on, and if a line may break there.
    fn look(&self, start: usize, end: usize, b: u8) -> (usize, bool) {
        let bytes = self.text.as_bytes();
        if b >= 0x80 {
            // The letters of Latin, Greek, Cyrillic, Hebrew and Arabic, and the quotes of English: no break.
            let quote = b == 0xe2 && bytes[end + 1] == 0x80 && matches!(bytes[end + 2], 0x98..=0x9d);
            if self.ws.wrap && b >= 0xdb && !quote {
                return match wide_break(self.text, start) {
                    Some(at) => (at, true),
                    None => (bytes[end..].iter().position(|&b| is_space(b)).map_or(bytes.len(), |i| end + i), false),
                };
            }
            return (end + if b >= 0xf0 { 4 } else if b >= 0xe0 { 3 } else { 2 }, false);
        }
        if !self.ws.wrap {
            return (end + 1, false);
        }
        if !matches!(b, b'-' | b'?') {
            let before = end > start && breaks_between(bytes[end - 1], b);
            return if before { (end, true) } else { (end + 1, false) };
        }
        let next = bytes.get(end + 1).copied().unwrap_or(0);
        let minus = b == b'-' && next.is_ascii_digit() && !(end > 0 && bytes[end - 1].is_ascii_alphanumeric());
        // `-\u{2013}`: Unicode has the answer. The other letters are as in ASCII.
        let breaks = !minus && if next >= 0xdb { wide_break(self.text, end) == Some(end + 1) } else { next >= 0x80 || breaks_between(b, next) };
        (end + 1, breaks)
    }

    /// The width of a word, after `text-transform`. A change of case can change the number of letters: `ß` becomes `SS`.
    fn width(&self, start: usize, end: usize) -> Units {
        let (face, word) = (self.face, &self.text[start..end]);
        if let Some(chain) = face.chain() {
            return self.web_width(chain, start, end);
        }
        match self.transform {
            Transform::None => return font::width(face, word),
            Transform::Caps(caps) => return caps.width(face, word),
            // In Noto Sans Mono, all letters of ASCII have one width.
            _ if face.is_mono() && word.is_ascii() => return font::width(face, word),
            _ => {}
        }
        let upper = |c: char| c.to_uppercase().fold(0, |sum: Units, u| sum + font::built_width_of(face, u));
        let lower = |c: char| c.to_lowercase().fold(0, |sum: Units, l| sum + font::built_width_of(face, l));
        let mut chars = word.chars();
        let first = match (self.transform, self.flow.after_space) {
            (Transform::Upper, _) | (Transform::Capitalize, true) => chars.next().map_or(0, upper),
            _ => 0,
        };
        let rest: Units = match self.transform {
            Transform::Upper => chars.map(upper).sum(),
            Transform::Lower => chars.map(lower).sum(),
            _ => font::width(face, chars.as_str()),
        };
        first.saturating_add(rest)
    }
}

/// The last letter of the text so far and its web font, while the next text can touch it: the two are kerned as in one text (`y</a>,`). Chrome
/// shapes the text of a paragraph at once, and stops only where the font changes or an edge of a box comes between.
#[derive(Default)]
pub struct Joint(Option<(u16, char)>);

impl Joint {
    /// The kerning in pixels before `text`, which comes next, and if it belongs to a space.
    #[inline]
    pub fn before(&self, text: &str, m: &Metrics, ws: WhiteSpace, transform: Transform, flow: &Flow) -> Option<(f32, bool)> {
        let (chain, last) = self.0?;
        if m.face.chain() != Some(chain) {
            return None;
        }
        self.kern(chain, last, text, m, ws, transform, flow)
    }

    #[inline(never)]
    fn kern(&self, chain: u16, last: char, text: &str, m: &Metrics, ws: WhiteSpace, transform: Transform, flow: &Flow) -> Option<(f32, bool)> {
        let skip = ws.collapse && flow.after_space;
        let first = text.chars().find(|c| !(skip && matches!(c, ' ' | '\t' | '\n')))?;
        let first = one(first, ws, transform, flow.after_space)?;
        let kern = crate::web::kerning(chain, last, first);
        (kern != 0).then(|| (if kern < 0 { -m.px(-kern as Units) } else { m.px(kern as Units) }, last == ' '))
    }

    /// `text` is the last text now.
    #[inline]
    pub fn after(&mut self, text: &str, m: &Metrics, ws: WhiteSpace, transform: Transform, flow: &Flow) {
        let Some(chain) = m.face.chain() else {
            self.0 = None;
            return;
        };
        // Only spaces, after a space or at the start: they are not shown, so the text before is still the last one.
        if ws.collapse && self.0.is_none_or(|l| l.1 == ' ') && text.bytes().all(is_space) {
            return;
        }
        self.0 = text.chars().next_back().and_then(|c| one(c, ws, transform, false)).filter(|&c| c != ' ' || flow.after_space || !ws.collapse).map(|c| (chain, c));
    }

    /// Can the next text be kerned with the last one?
    #[inline]
    pub fn open(&self) -> bool {
        self.0.is_some()
    }

    /// An edge or a box comes between.
    #[inline]
    pub fn cut(&mut self) {
        self.0 = None;
    }
}

/// The letter that `c` shows as, or `None` when that is not one letter of the font.
fn one(c: char, ws: WhiteSpace, transform: Transform, word_start: bool) -> Option<char> {
    if matches!(c, ' ' | '\t' | '\n') {
        return (c == ' ' || ws.collapse && !ws.newlines).then_some(' ');
    }
    match transform {
        Transform::None => Some(c),
        Transform::Upper => c.to_uppercase().next(),
        Transform::Lower => c.to_lowercase().next(),
        Transform::Capitalize if word_start => c.to_uppercase().next(),
        Transform::Capitalize => Some(c),
        Transform::Caps(_) => None,
    }
}

/// The end of the text `start..end` of `node` on the 1/64 px grid: it starts at `x`, and its words are `w` wide (`web::run_end`).
#[cold]
pub(crate) fn end_of(tree: &crate::boxes::Tree, node: bare_html::dom::NodeId, (start, end): (u32, u32), x: f32, w: f32) -> f32 {
    let style = tree.style(node);
    let (m, transform) = (Metrics::of(style), Transform::of(style));
    let (Some(chain), Transform::None | Transform::Upper | Transform::Lower, false) = (m.face.chain(), transform, tree.split) else { return font::lu_up(x + w) };
    let bare_html::dom::NodeData::Text(span) = *tree.doc.data(node) else { return font::lu_up(x + w) };
    let raw = &tree.doc.text(span)[start as usize..end as usize];
    let (spacing, text) = (font::spacing(tree.styles.spaced(), style), || shown(raw, WhiteSpace::of(style), transform, false));
    let more = if spacing == (0.0, 0.0) { 0.0 } else { font::extra(&text(), spacing) };
    crate::web::run_end(chain, m.size, x, (w, more), raw, || text().into())
}

/// Apply `text-transform` to a piece of text, for paint. Collapsed spaces become one space. `word_start`: the text starts
/// a new word (for `capitalize`).
pub fn shown(text: &str, ws: WhiteSpace, transform: Transform, mut word_start: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    for c in text.chars() {
        let space = matches!(c, ' ' | '\t' | '\n');
        if space && ws.collapse {
            if !last_space {
                out.push(' ');
            }
        } else {
            match transform {
                Transform::Upper => out.extend(c.to_uppercase()),
                Transform::Lower => out.extend(c.to_lowercase()),
                Transform::Capitalize if word_start && !space => out.extend(c.to_uppercase()),
                Transform::Caps(caps) => caps.show(c, &mut out),
                _ => out.push(c),
            }
        }
        last_space = space;
        word_start = space;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::LETTER;

    const NORMAL: WhiteSpace = WhiteSpace { collapse: true, newlines: false, wrap: true };
    const PRE: WhiteSpace = WhiteSpace { collapse: false, newlines: true, wrap: false };
    const PRE_LINE: WhiteSpace = WhiteSpace { collapse: true, newlines: true, wrap: true };

    /// The pieces as short text: `w:abc` for a word, `s` for a space with its width in letters, `n` and `t`.
    fn cut(text: &str, ws: WhiteSpace, transform: Transform, flow: &mut Flow) -> Vec<String> {
        pieces(text, ws, transform, Face::Mono, flow)
            .map(|p| match p {
                Piece::Word { start, end, width } | Piece::Part { start, end, width } => format!("{}:{}", &text[start as usize..end as usize], width),
                Piece::Space { width, .. } => format!("s{}", width / LETTER),
                Piece::Newline { .. } => "n".to_string(),
                Piece::Tab { .. } => "t".to_string(),
            })
            .collect()
    }

    #[test]
    fn spaces_collapse() {
        assert_eq!(cut("  a   b\n\n c  ", NORMAL, Transform::None, &mut Flow::new()), ["a:600", "s1", "b:600", "s1", "c:600", "s1"]);
        // The space at the end stays here: the line breaker drops it at the end of a line, and it may be the space
        // between this node and the next one.
    }

    #[test]
    fn spaces_collapse_across_nodes() {
        let mut flow = Flow::new();
        assert_eq!(cut("a ", NORMAL, Transform::None, &mut flow), ["a:600", "s1"]);
        assert_eq!(cut(" b", NORMAL, Transform::None, &mut flow), ["b:600"]);
        assert_eq!(cut("   ", NORMAL, Transform::None, &mut flow), ["s1"], "the space between b and c");
        assert_eq!(cut(" ", NORMAL, Transform::None, &mut flow), Vec::<String>::new(), "a second space in a row");
        assert_eq!(cut("c", NORMAL, Transform::None, &mut flow), ["c:600"]);
        assert_eq!(cut("d", NORMAL, Transform::None, &mut flow), ["d:600"]);
    }

    #[test]
    fn pre_keeps_everything() {
        assert_eq!(cut("a  b\n\tc", PRE, Transform::None, &mut Flow::new()), ["a:600", "s2", "b:600", "n", "t", "c:600"]);
        assert_eq!(cut("  ", PRE, Transform::None, &mut Flow::new()), ["s2"]);
    }

    #[test]
    fn pre_line_keeps_newlines_only() {
        assert_eq!(cut("a  \n  b\n\nc", PRE_LINE, Transform::None, &mut Flow::new()), ["a:600", "n", "b:600", "n", "n", "c:600"]);
        // The spaces before and after a newline go (CSS Text 3, "Phase I: Collapsing and Transformation").
    }

    #[test]
    fn graphemes_cross_source_parts_and_keep_utf8_offsets() {
        assert_eq!(super::grapheme_breaks(["e", "\u{301}", "👩", "\u{200d}", "💻", "x"].into_iter()), vec![0, 3, 14, 15]);
    }

    #[test]
    fn widths() {
        assert_eq!(font::width(Face::Mono, "hello"), 3000);
        assert_eq!(font::width(Face::Mono, "e\u{301}"), 600, "an accent on a letter has no width");
        assert_eq!(font::width(Face::Mono, "\u{4e2d}\u{6587}"), 2000, "Chinese letters are 1 em");
        assert_eq!(font::width(Face::Mono, "caf\u{e9}"), 2400);
        assert_eq!(cut("stra\u{df}e", NORMAL, Transform::Upper, &mut Flow::new()), ["stra\u{df}e:4200"], "\u{df} becomes SS");
        assert_eq!(cut("\u{df}a \u{df}b", NORMAL, Transform::Capitalize, &mut Flow::new()), ["\u{df}a:1800", "s1", "\u{df}b:1800"]);
        let mut flow = Flow { after_space: false };
        assert_eq!(cut("\u{df}c", NORMAL, Transform::Capitalize, &mut flow), ["\u{df}c:1200"], "not the start of a word");
    }

    #[test]
    fn shown_text() {
        assert_eq!(shown("a  \n b", NORMAL, Transform::None, true), "a b");
        assert_eq!(shown("hello world", NORMAL, Transform::Capitalize, true), "Hello World");
        assert_eq!(shown("a  b", PRE, Transform::Upper, true), "A  B");
    }

    #[test]
    fn metrics() {
        let m = font::Metrics::new(16.0, Face::Mono);
        assert_eq!((m.ascent, m.descent), (17.0, 5.0));
        assert_eq!(m.normal_line_height(), 22.0);
        assert_eq!(m.px(6000), 96.0, "ten letters at 16px");
    }
}
