//! `@font-face` rules: what the descriptors say. No file is read here.
//!
//! The values follow Chrome 159 (the tests in `font_face_tests.rs`). A rule has a face only with one family name and one good `src`.
//! A descriptor that is not good is left out, and the next one of the same name can still set it. `!important` is not good in
//! this rule. The loader reads the sources later, and the layout reads the rest.

use crate::families::{self, Name};
use crate::parser::Declaration;
use crate::tokenizer::{tokenize, Token};
use std::sync::Arc;

/// Where the bytes of a face can come from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// `url()`. The text is as written: the loader makes it absolute against the address of the sheet. `format` and `tech` are in lowercase.
    Url { url: Box<str>, format: Option<Box<str>>, tech: Option<Box<str>> },
    /// `local()`: the full name or the PostScript name of an installed font.
    Local(Box<str>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Normal,
    Italic,
    /// The range of angles in degrees. Plain `oblique` is 14 to 14.
    Oblique(f32, f32),
}

/// `font-display`, in the order of the standard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Display {
    Auto,
    Block,
    Swap,
    Fallback,
    Optional,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    /// The name of the family as written (quotes and escapes taken off).
    pub family: Arc<str>,
    pub style: Style,
    /// The range of weights, as written: `900 100` stays so. A single value is twice the same number.
    pub weight: (f32, f32),
    /// The range in percent of normal width.
    pub stretch: (f32, f32),
    /// The code points, as ranges with both ends in. `U+0-10FFFF` when the rule has none.
    pub ranges: Box<[(u32, u32)]>,
    pub display: Display,
    /// `ascent-override`, `descent-override` and `line-gap-override` in percent. `None` is `normal`.
    pub ascent: Option<f32>,
    pub descent: Option<f32>,
    pub line_gap: Option<f32>,
    /// `size-adjust` in percent.
    pub size_adjust: f32,
    pub sources: Box<[Source]>,
    /// The sheet of the rule: a place in the sheets of the rule set (`RuleSet::source`).
    pub sheet: u32,
}

const FORMATS: [&str; 11] = ["woff2", "woff", "truetype", "opentype", "collection", "embedded-opentype", "svg", "woff2-variations", "woff-variations", "truetype-variations", "opentype-variations"];
const TECH: [&str; 11] = ["features-opentype", "features-aat", "features-graphite", "color-colrv0", "color-colrv1", "color-svg", "color-sbix", "color-cbdt", "variations", "palettes", "incremental"];

/// The face of a rule, if it has one. `sheet` is the place of its sheet.
pub fn parse(decls: &[Declaration<'_>], sheet: u32) -> Option<FontFace> {
    let mut f = blank();
    f.sheet = sheet;
    let (mut family, mut src) = (false, false);
    for d in decls.iter().filter(|d| !d.important) {
        if set(&mut f, &d.name, d.value) {
            match &*d.name {
                "font-family" => family = true,
                "src" => src = true,
                _ => {}
            }
        }
    }
    (family && src).then_some(f)
}

/// A face with the starting value of each descriptor, no family and no source.
pub fn blank() -> FontFace {
    FontFace { family: "".into(), style: Style::Normal, weight: (400.0, 400.0), stretch: (100.0, 100.0), ranges: Box::new([(0, 0x10FFFF)]), display: Display::Auto, ascent: None, descent: None, line_gap: None, size_adjust: 100.0, sources: Box::new([]), sheet: 0 }
}

/// Set one descriptor from its text: a rule does it for each declaration, and a script does it with the constructor and the setters of
/// `FontFace`. Gives false, and changes nothing, when the name is not a descriptor of the face or the value is not good.
pub fn set(f: &mut FontFace, name: &str, v: &str) -> bool {
    match name {
        "font-family" => one_name(v).map(|n| f.family = n).is_some(),
        "src" => sources(v).map(|s| f.sources = s).is_some(),
        "font-weight" => weight(v).map(|x| f.weight = x).is_some(),
        "font-style" => style(v).map(|x| f.style = x).is_some(),
        "font-stretch" | "font-width" => stretch(v).map(|x| f.stretch = x).is_some(),
        "unicode-range" => unicode_range(v).map(|x| f.ranges = x).is_some(),
        "font-display" => display(v).map(|x| f.display = x).is_some(),
        "ascent-override" => over(v).map(|x| f.ascent = x).is_some(),
        "descent-override" => over(v).map(|x| f.descent = x).is_some(),
        "line-gap-override" => over(v).map(|x| f.line_gap = x).is_some(),
        "size-adjust" => percent(v).map(|x| f.size_adjust = x).is_some(),
        _ => false,
    }
}

/// The family name that a script gives to `new FontFace(family, ...)`: Chrome does not check it. A name that is not good in a rule (a generic
/// word, an empty one, a list) is used as the text.
pub fn script_family(v: &str) -> Arc<str> {
    one_name(v).unwrap_or_else(|| v.trim().trim_matches(['"', '\'']).into())
}

/// Do the values of `font-variant`, `font-feature-settings` or `font-variation-settings` parse? A face keeps their text and does not read them yet.
pub fn extra_ok(name: &str, v: &str) -> bool {
    let t = words(v);
    let tag = |t: &Token| matches!(t, Token::String(s) if s.len() == 4 && s.bytes().all(|b| (0x20..=0x7e).contains(&b)));
    let normal = matches!(&t[..], [Token::Ident(w)] if w.eq_ignore_ascii_case("normal"));
    match name {
        "variant" => !t.is_empty() && t.iter().all(|t| matches!(t, Token::Ident(_) | Token::Function(_) | Token::CloseParen | Token::Comma | Token::Number { .. })),
        "featureSettings" => normal || (!t.is_empty() && t.split(|t| matches!(t, Token::Comma)).all(|g| matches!(g, [a] | [a, Token::Ident(_) | Token::Number { .. }] if tag(a)))),
        "variationSettings" => normal || (!t.is_empty() && t.split(|t| matches!(t, Token::Comma)).all(|g| matches!(g, [a, Token::Number { .. }] if tag(a)))),
        _ => false,
    }
}

/// The text of a descriptor as the getter of `FontFace` gives it (`weight`, `style`, `stretch`, `unicodeRange`, `display`, `ascentOverride`,
/// `descentOverride`, `lineGapOverride`, `sizeAdjust`). Chrome keeps the written words (`bold`); this gives the value (`700`).
pub fn describe(f: &FontFace, name: &str) -> String {
    let num = |x: f32| format!("{x}");
    let pair = |(a, b): (f32, f32), one: &dyn Fn(f32) -> String| if a == b { one(a) } else { format!("{} {}", one(a), one(b)) };
    let over = |o: Option<f32>| o.map_or("normal".into(), |p| format!("{}%", num(p)));
    match name {
        "weight" => if f.weight == (400.0, 400.0) { "normal".into() } else { pair(f.weight, &num) },
        "stretch" | "width" => if f.stretch == (100.0, 100.0) { "normal".into() } else { pair(f.stretch, &|p| format!("{}%", num(p))) },
        "style" => match f.style {
            Style::Normal => "normal".into(),
            Style::Italic => "italic".into(),
            Style::Oblique(a, b) if (a, b) == (14.0, 14.0) => "oblique".into(),
            Style::Oblique(a, b) => format!("oblique {}", pair((a, b), &|d| format!("{}deg", num(d)))),
        },
        "unicodeRange" => f.ranges.iter().map(|&(a, b)| if a == b { format!("U+{a:X}") } else { format!("U+{a:X}-{b:X}") }).collect::<Vec<_>>().join(", "),
        "display" => format!("{:?}", f.display).to_ascii_lowercase(),
        "ascentOverride" => over(f.ascent),
        "descentOverride" => over(f.descent),
        "lineGapOverride" => over(f.line_gap),
        "sizeAdjust" => format!("{}%", num(f.size_adjust)),
        _ => String::new(),
    }
}

/// The tokens of `v` with no white space.
fn words(v: &str) -> Vec<Token<'_>> {
    tokenize(v).filter(|t| !matches!(t, Token::Whitespace)).collect()
}

/// `font-family` of the rule: one name. A generic word with no quotes is not good, and so is a list.
fn one_name(v: &str) -> Option<Arc<str>> {
    match &families::list(tokenize(v))?[..] {
        [Name { text, generic: false }] => Some(text.clone()),
        _ => None,
    }
}

fn percent(v: &str) -> Option<f32> {
    match words(v)[..] {
        [Token::Percentage(p)] if p >= 0.0 => Some(p),
        _ => None,
    }
}

/// `normal` or a percent that is not below 0. `Some(None)` is `normal`.
fn over(v: &str) -> Option<Option<f32>> {
    match words(v)[..] {
        [Token::Ident(ref w)] if w.eq_ignore_ascii_case("normal") => Some(None),
        _ => percent(v).map(Some),
    }
}

fn display(v: &str) -> Option<Display> {
    Some(match v.trim().to_ascii_lowercase().as_str() {
        "auto" => Display::Auto,
        "block" => Display::Block,
        "swap" => Display::Swap,
        "fallback" => Display::Fallback,
        "optional" => Display::Optional,
        _ => return None,
    })
}

/// `normal`, `bold`, a number from 1 to 1000, or two of them. `auto` is `normal` here (to verify: how Chrome matches `auto` with a static font).
fn weight(v: &str) -> Option<(f32, f32)> {
    let one = |t: &Token| match t {
        Token::Ident(w) if w.eq_ignore_ascii_case("normal") || w.eq_ignore_ascii_case("auto") => Some(400.0),
        Token::Ident(w) if w.eq_ignore_ascii_case("bold") => Some(700.0),
        Token::Number { value, .. } if (1.0..=1000.0).contains(value) => Some(*value),
        _ => None,
    };
    match &words(v)[..] {
        [a] => one(a).map(|a| (a, a)),
        [a @ Token::Number { .. }, b @ Token::Number { .. }] => Some((one(a)?, one(b)?)),
        _ => None,
    }
}

fn stretch(v: &str) -> Option<(f32, f32)> {
    let one = |t: &Token| match t {
        Token::Percentage(p) if *p >= 0.0 => Some(*p),
        Token::Ident(w) => Some(match w.to_ascii_lowercase().as_str() {
            "ultra-condensed" => 50.0,
            "extra-condensed" => 62.5,
            "condensed" => 75.0,
            "semi-condensed" => 87.5,
            "normal" => 100.0,
            "semi-expanded" => 112.5,
            "expanded" => 125.0,
            "extra-expanded" => 150.0,
            "ultra-expanded" => 200.0,
            _ => return None,
        }),
        _ => None,
    };
    match &words(v)[..] {
        [a] => one(a).map(|a| (a, a)),
        [a @ Token::Percentage(_), b @ Token::Percentage(_)] => Some((one(a)?, one(b)?)),
        _ => None,
    }
}

fn style(v: &str) -> Option<Style> {
    let angle = |t: &Token| match t {
        Token::Dimension { value, unit, .. } if unit.eq_ignore_ascii_case("deg") && (-90.0..=90.0).contains(value) => Some(*value),
        _ => None,
    };
    match &words(v)[..] {
        [Token::Ident(w)] => match w.to_ascii_lowercase().as_str() {
            "normal" => Some(Style::Normal),
            "italic" => Some(Style::Italic),
            "oblique" => Some(Style::Oblique(14.0, 14.0)),
            _ => None,
        },
        [Token::Ident(w), a] if w.eq_ignore_ascii_case("oblique") => angle(a).map(|a| Style::Oblique(a, a)),
        [Token::Ident(w), a, b] if w.eq_ignore_ascii_case("oblique") => Some(Style::Oblique(angle(a)?, angle(b)?)),
        _ => None,
    }
}

/// `U+26`, `U+0-7F`, `U+4??`, in a list. One bad item makes the whole value not good.
fn unicode_range(v: &str) -> Option<Box<[(u32, u32)]>> {
    let mut out = Vec::new();
    for item in v.split(',') {
        let item = item.trim();
        let rest = item.get(..2).filter(|p| p.eq_ignore_ascii_case("u+")).map(|_| &item[2..])?;
        let hex = |s: &str| (!s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| u32::from_str_radix(s, 16).ok()).flatten();
        let (lo, hi) = if rest.contains('?') {
            let (a, b) = (rest.replace('?', "0"), rest.replace('?', "F"));
            if rest.trim_end_matches('?').contains('?') {
                return None;
            }
            (hex(&a)?, hex(&b)?)
        } else if let Some((a, b)) = rest.split_once('-') {
            (hex(a)?, hex(b)?)
        } else {
            let a = hex(rest)?;
            (a, a)
        };
        if hi > 0x10FFFF || lo > hi {
            return None;
        }
        out.push((lo, hi));
    }
    (!out.is_empty()).then(|| out.into())
}

/// `src`: a list of sources. A source that is not good is dropped. There must be one left.
fn sources(v: &str) -> Option<Box<[Source]>> {
    let t = words(v);
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for i in 0..=t.len() {
        match t.get(i) {
            Some(Token::Function(_) | Token::OpenParen) => depth += 1,
            Some(Token::CloseParen) => depth -= 1,
            Some(Token::Comma) if depth == 0 => {}
            Some(_) => continue,
            None => {}
        }
        if i == t.len() || matches!(t[i], Token::Comma) && depth == 0 {
            out.extend(source(&t[start..i]));
            start = i + 1;
        }
    }
    (!out.is_empty()).then(|| out.into())
}

fn source(t: &[Token<'_>]) -> Option<Source> {
    let func = |t: &Token| match t {
        Token::Function(n) => Some(n.to_ascii_lowercase()),
        _ => None,
    };
    let (first, mut rest) = t.split_first()?;
    let url = match first {
        Token::Url(u) => u.to_string(),
        _ => match (func(first)?.as_str(), rest) {
            ("url", [Token::String(u), Token::CloseParen, tail @ ..]) => {
                rest = tail;
                u.to_string()
            }
            ("local", _) => {
                let end = rest.iter().position(|t| matches!(t, Token::CloseParen))?;
                if end + 1 != rest.len() {
                    return None;
                }
                let mut name = String::new();
                for t in &rest[..end] {
                    match t {
                        Token::String(s) if end == 1 => name.push_str(s),
                        Token::Ident(w) => {
                            if !name.is_empty() {
                                name.push(' ');
                            }
                            name.push_str(w);
                        }
                        _ => return None,
                    }
                }
                return (!name.is_empty()).then(|| Source::Local(name.into()));
            }
            _ => return None,
        },
    };
    let (mut format, mut tech) = (None, None);
    while let Some((head, tail)) = rest.split_first() {
        let name = func(head)?;
        let end = tail.iter().position(|t| matches!(t, Token::CloseParen))?;
        let inner = &tail[..end];
        rest = &tail[end + 1..];
        match (name.as_str(), inner, &format, &tech) {
            ("format", [Token::String(f) | Token::Ident(f)], None, None) => {
                let f = f.to_ascii_lowercase();
                if !FORMATS.contains(&f.as_str()) {
                    return None;
                }
                format = Some(f.into());
            }
            ("tech", list, _, None) if !list.is_empty() => {
                let mut all = Vec::new();
                for (i, t) in list.iter().enumerate() {
                    match t {
                        Token::Ident(w) if i % 2 == 0 && TECH.contains(&w.to_ascii_lowercase().as_str()) => all.push(w.to_ascii_lowercase()),
                        Token::Comma if i % 2 == 1 && i + 1 < list.len() => {}
                        _ => return None,
                    }
                }
                tech = Some(all.join(",").into());
            }
            _ => return None,
        }
    }
    Some(Source::Url { url: url.into(), format, tech })
}
