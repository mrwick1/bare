//! The properties that few elements use (`outline`, `filter`, `clip-path`, `column-count`, `scroll-snap-type`, ...): one table with their grammar,
//! one reader and one writer.
//!
//! - They are picture properties (`Property::is_picture`): a style holds one number for all of them, so an element that uses none pays nothing.
//! - A value that is one keyword, number, length or color is a plain `Value`. Any other value is a list of `Atom` (`grid::Grid::Rare`).
//! - `SPECS` gives for each property its starting text, its grammar, whether a child inherits it, and whether only paint reads it.
//! - `NO_EFFECT` lists the properties that are read and have a computed value, and that change nothing on the page, with the reason.

use crate::calc::{self, Calc, Linear};
use crate::color::{self, Color};
use crate::gradient::Gradient;
use crate::grid::Grid;
use crate::modern_color::{self, Expression};
use crate::tokenizer::{Token, Tokens, tokenize};
use crate::values::{Declared, Deferred, Keyword, Length, Property, Side, Value, length, mirrors, parse_declaration};
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

/// One piece of a value.
#[derive(Debug, Clone, PartialEq)]
pub enum Atom {
    /// A word. In lowercase when the grammar knows it.
    Word(Box<str>),
    Str(Box<str>),
    Num(f32),
    /// `Px` or `Percent` after the cascade.
    Len(Length),
    /// A `calc()` with more than one unit, or a `min()`, `max()` or `clamp()` (`calc::encode`). After the cascade: one entry, pixels and percent.
    Calc(Vec<Linear>),
    /// Degrees.
    Angle(f32),
    /// `None` is `currentcolor`.
    Color(Option<Color>),
    /// A color that needs `currentcolor`. The cascade makes it a `Color`.
    Mix(Box<Expression>),
    /// The number of an address (`urls`).
    Url(u32),
    Image(Box<Gradient>),
    Func(Box<str>, Vec<Atom>),
    Comma,
    Slash,
}

/// A list of atoms: what `grid::Grid::Rare` holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Rare(pub Vec<Atom>);

// The numbers come from the parser and are finite, so `==` is a good equality.
impl Eq for Rare {}

impl Hash for Rare {
    fn hash<H: Hasher>(&self, h: &mut H) {
        // Few values come here, and each one once for each style that is made: the text is good enough.
        format!("{:?}", self.0).hash(h);
    }
}

impl Atom {
    pub fn word(&self) -> &str {
        match self {
            Atom::Word(w) => w,
            _ => "",
        }
    }

    fn is(&self, w: &str) -> bool {
        self.word().eq_ignore_ascii_case(w)
    }

    /// The length in pixels when `base` pixels is 100%. `None` for an atom that is not a length.
    pub fn px(&self, base: f32) -> Option<f32> {
        match self {
            Atom::Len(Length::Px(x)) => Some(*x),
            Atom::Len(Length::Percent(p)) => Some(p * base / 100.0),
            Atom::Calc(l) => l.first().map(|l| l.px() + l.pct() * base / 100.0),
            Atom::Num(0.0) => Some(0.0),
            _ => None,
        }
    }

    pub fn num(&self) -> Option<f32> {
        match self {
            Atom::Num(x) => Some(*x),
            Atom::Len(Length::Percent(p)) => Some(p / 100.0),
            _ => None,
        }
    }
}

impl Rare {
    /// Make the value a computed one: `f` turns a length with a font or window unit into pixels, `lin` does it for a sum of units (pixels and
    /// percent), and `current` is the color of the element.
    pub(crate) fn compute(&mut self, f: &dyn Fn(Length) -> Length, lin: &dyn Fn(&[Linear]) -> (f32, f32), current: Color) {
        fn walk(list: &mut [Atom], f: &dyn Fn(Length) -> Length, lin: &dyn Fn(&[Linear]) -> (f32, f32), current: Color) {
            for a in list {
                match a {
                    Atom::Len(l) => *l = f(*l),
                    Atom::Calc(l) => {
                        let (px, pct) = lin(l);
                        *a = match (px, pct) {
                            (px, 0.0) => Atom::Len(Length::Px(px)),
                            (0.0, pct) => Atom::Len(Length::Percent(pct)),
                            _ => Atom::Calc(vec![Linear::of(px, pct)]),
                        };
                    }
                    Atom::Mix(e) => *a = Atom::Color(Some(e.resolve(current))),
                    Atom::Image(g) => g.map_lengths(&mut |l| f(l)),
                    Atom::Func(_, inner) => walk(inner, f, lin, current),
                    _ => {}
                }
            }
        }
        walk(&mut self.0, f, lin, current);
    }
}

// ------------------------------------------------------------------------------------------------ reading

/// Deeper functions than this are not read.
const DEPTH: usize = 16;

/// The atoms of `text`. `names`: a color name is a plain word (a list of names). `None` for text that no property takes.
fn read(text: &str, names: bool) -> Option<Vec<Atom>> {
    let mut tokens = tokenize(text);
    let list = atoms(&mut tokens, names, 0)?;
    (!list.is_empty()).then_some(list)
}

fn atoms(tokens: &mut Tokens<'_>, names: bool, depth: usize) -> Option<Vec<Atom>> {
    let mut out = Vec::new();
    while let Some(token) = tokens.next() {
        out.push(match token {
            Token::Whitespace => continue,
            Token::CloseParen if depth > 0 => return Some(out),
            Token::Ident(w) => match (names, w.to_ascii_lowercase()) {
                (false, l) if l == "currentcolor" => Atom::Color(None),
                // The color in a light scheme. In a dark one Chrome has `#eee` (a gap).
                (false, l) if l == "-webkit-focus-ring-color" => Atom::Color(Color::hex("101010")),
                (false, l) if Color::named(&l).is_some() => Atom::Color(Color::named(&l)),
                _ => Atom::Word((*w).into()),
            },
            Token::String(s) => Atom::Str((*s).into()),
            Token::Hash { value, .. } => Atom::Color(Some(Color::hex(&value)?)),
            Token::Number { value, .. } => Atom::Num(value),
            Token::Percentage(v) => Atom::Len(Length::Percent(v)),
            Token::Dimension { value, unit, .. } => match unit.to_ascii_lowercase().as_str() {
                "deg" => Atom::Angle(value),
                "grad" => Atom::Angle(value * 0.9),
                "rad" => Atom::Angle(value.to_degrees()),
                "turn" => Atom::Angle(value * 360.0),
                // The resolution of a picture of `image-set()`.
                "x" | "dppx" => Atom::Num(value),
                "dpi" => Atom::Num(value / 96.0),
                _ => Atom::Len(length(value, &unit)?),
            },
            Token::Comma => Atom::Comma,
            Token::Delim('/') => Atom::Slash,
            Token::Url(u) => Atom::Url(crate::urls::intern(u.trim())),
            Token::Function(n) => function(&n, tokens, names, depth)?,
            _ => return None,
        });
    }
    (depth == 0).then_some(out)
}

fn function(name: &str, tokens: &mut Tokens<'_>, names: bool, depth: usize) -> Option<Atom> {
    if modern_color::starts(name, tokens.rest()) {
        let e = modern_color::read(name, tokens)?;
        return Some(if e.dependent() { Atom::Mix(Box::new(e)) } else { Atom::Color(Some(e.resolve(Color::BLACK))) });
    }
    if color::is_function(name) {
        return Some(Atom::Color(Some(color::parse_function(name, tokens)?)));
    }
    if calc::is_calc(name) || calc::is_math(name) {
        let (mut inner, mut open) = (Vec::new(), 1);
        for t in tokens.by_ref() {
            match t {
                Token::Function(_) | Token::OpenParen => open += 1,
                Token::CloseParen => open -= 1,
                _ => {}
            }
            if open == 0 {
                break;
            }
            inner.push(t);
        }
        return Some(match if calc::is_calc(name) { calc::parse(&inner, length) } else { calc::parse_fn(name, &inner, length) }? {
            Calc::Number(n) => Atom::Num(n),
            Calc::Length(l) => l.single().map_or_else(|| Atom::Calc(vec![l]), Atom::Len),
            Calc::Math(node) => {
                let mut list = Vec::new();
                calc::encode(&node, &mut list);
                Atom::Calc(list)
            }
        });
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with("gradient") {
        return Some(Atom::Image(Box::new(crate::gradient::read(name, tokens)?)));
    }
    if depth >= DEPTH {
        return None;
    }
    let inner = atoms(tokens, names, depth + 1)?;
    if lower == "image-set" || lower == "-webkit-image-set" {
        return image_set(&inner);
    }
    if lower == "url" {
        return match &inner[..] {
            [Atom::Str(s)] => Some(Atom::Url(crate::urls::intern(s.trim()))),
            _ => None,
        };
    }
    Some(Atom::Func(lower.into(), inner))
}

/// The picture of an `image-set()` for a screen with one dot for each pixel: the smallest resolution that is 1 or more, or the largest one.
fn image_set(list: &[Atom]) -> Option<Atom> {
    let mut best: Option<(f32, Atom)> = None;
    for option in list.split(|a| *a == Atom::Comma) {
        let picture = match option.first()? {
            Atom::Str(s) => Atom::Url(crate::urls::intern(s.trim())),
            a @ (Atom::Url(_) | Atom::Image(_)) => a.clone(),
            _ => return None,
        };
        let x = option[1..].iter().find_map(|a| if let Atom::Num(x) = a { Some(*x) } else { None }).unwrap_or(1.0);
        let better = best.as_ref().is_none_or(|(b, _)| if *b >= 1.0 { x >= 1.0 && x < *b } else { x > *b });
        if better {
            best = Some((x, picture));
        }
    }
    best.map(|b| b.1)
}

/// What a value of a property can be.
pub(crate) enum G {
    /// One of these words.
    W(&'static [&'static str]),
    /// One of the first words alone, or some of the second words, each at most once.
    Many(&'static [&'static str], &'static [&'static str]),
    /// One of these words, or a length. The flags: it can be negative, it can be a percent.
    L(&'static [&'static str], bool, bool),
    /// One of these words, or a number that is not less than this.
    N(&'static [&'static str], f32),
    /// A number from 0 to 1, or a percent.
    Share,
    /// One of these words, or a color.
    C(&'static [&'static str]),
    /// One of these words, or a list of names or strings (`false`: apart by spaces, `true`: by commas).
    Names(&'static [&'static str], bool),
    /// A comma list of one word each: the layers of `background` and `mask`.
    Layers(&'static [&'static str]),
    /// One of the words alone, or a value that the function takes.
    F(&'static [&'static str], fn(&[Atom]) -> bool),
}

fn known(list: &mut [Atom], words: &[&'static str]) -> bool {
    match list {
        [Atom::Word(w)] => match words.iter().find(|k| w.eq_ignore_ascii_case(k)) {
            Some(k) => {
                *w = (*k).into();
                true
            }
            None => false,
        },
        _ => false,
    }
}

fn is_length(a: &Atom, negative: bool, percent: bool) -> bool {
    match a {
        Atom::Num(n) => *n == 0.0,
        Atom::Len(Length::Percent(p)) => percent && (negative || *p >= 0.0),
        Atom::Len(l) => negative || crate::grid::len_value(*l) >= 0.0,
        Atom::Calc(l) => percent || l.iter().all(|l| calc::is_tree(*l) || l.pct() == 0.0),
        _ => false,
    }
}

fn is_color(a: &Atom) -> bool {
    matches!(a, Atom::Color(_) | Atom::Mix(_))
}

/// Is `list` good for `g`? Words that `g` knows become lowercase.
fn good(g: &G, list: &mut [Atom]) -> bool {
    match g {
        G::W(words) => known(list, words),
        G::Many(alone, words) => {
            if known(list, alone) {
                return true;
            }
            for i in 0..list.len() {
                if !known(&mut list[i..i + 1], words) || list[..i].contains(&list[i]) {
                    return false;
                }
            }
            true
        }
        G::L(words, negative, percent) => known(list, words) || matches!(list, [a] if is_length(a, *negative, *percent)),
        G::N(words, least) => known(list, words) || matches!(list, [Atom::Num(n)] if *n >= *least),
        G::Share => matches!(list, [Atom::Num(_) | Atom::Len(Length::Percent(_))]),
        G::C(words) => known(list, words) || matches!(list, [a] if is_color(a)),
        G::Names(words, commas) => {
            known(list, words)
                || if *commas {
                    list.split(|a| *a == Atom::Comma).all(|i| !i.is_empty() && i.iter().all(|a| matches!(a, Atom::Word(_) | Atom::Str(_) | Atom::Num(_))))
                } else {
                    list.iter().all(|a| matches!(a, Atom::Word(_) | Atom::Str(_)))
                }
        }
        G::Layers(words) => list.split_mut(|a| *a == Atom::Comma).all(|i| known(i, words)),
        G::F(words, f) => known(list, words) || f(list),
    }
}

/// The value of a list that is good: a plain `Value` when it is one simple atom.
fn value(mut list: Vec<Atom>, side: &mut Side) -> Value {
    if let [one] = &list[..] {
        match one {
            Atom::Word(w) => {
                if let Some(k) = Keyword::from_name(w).or_else(|| Keyword::from_rare_name(w)) {
                    return Value::Keyword(k);
                }
            }
            Atom::Num(n) => return Value::Number(*n),
            Atom::Len(l) => return Value::Length(*l),
            Atom::Color(Some(c)) => return Value::Color(*c),
            Atom::Color(None) => return Value::Keyword(Keyword::CurrentColor),
            Atom::Calc(l) if l.len() == 1 => {
                side.calcs.push(l[0]);
                return Value::Length(Length::Calc(side.calcs.len() as u32 - 1));
            }
            Atom::Mix(e) => {
                side.deferred.push(Deferred::Color((**e).clone()));
                return Value::ColorExpr(side.deferred.len() as u32 - 1);
            }
            Atom::Url(id) if *id == 0 => list = vec![Atom::Word("none".into())],
            _ => {}
        }
    }
    side.grids.push(Grid::Rare(Rare(list)));
    Value::Grid(side.grids.len() as u32 - 1)
}

/// Is the value of this property a list that a font reads? Layout picks the face of a letter from the style alone, with no table of lists, so
/// such a list is a text of the process (`urls::intern`), and `font_list` gives it back.
fn is_font_list(p: Property) -> bool {
    matches!(p, Property::FontFeatureSettings | Property::FontVariationSettings | Property::FontVariantAlternates | Property::FontVariantLigatures | Property::FontVariantNumeric)
}

/// The text of the value `v` of `p`, when `p` is a property with a list for the font and `v` is a list and no keyword.
pub fn font_list(p: Property, v: Value) -> Option<std::sync::Arc<str>> {
    match v {
        Value::Number(n) if is_font_list(p) => crate::urls::get(n as u32),
        _ => None,
    }
}

/// The value of `p`, a property of `SPECS`, from its atoms. `None` when they are not good.
fn single(p: Property, mut list: Vec<Atom>, side: &mut Side) -> Option<Value> {
    let s = spec(p)?;
    if list.is_empty() || !good(&s.grammar, &mut list) {
        return None;
    }
    // A `0` with no unit is a length where a length can be, and a percent of a share is a number.
    match (&s.grammar, &list[..]) {
        (G::L(..), [Atom::Num(0.0)]) => return Some(Value::Length(Length::Px(0.0))),
        (G::L(..), [Atom::Calc(l)]) if l.len() > 1 => {
            let at = side.calcs.len() as u32;
            side.calcs.extend(l);
            return Some(Value::Length(Length::Calc(at)));
        }
        (G::Share, [a]) => return a.num().map(|n| Value::Number(n.clamp(0.0, 1.0))),
        _ => {}
    }
    if is_font_list(p) && !matches!(&list[..], [Atom::Word(w)] if Keyword::from_name(w).or_else(|| Keyword::from_rare_name(w)).is_some()) {
        return Some(Value::Number(crate::urls::intern(&text(&list, None, &|_| String::new())) as f32));
    }
    Some(value(list, side))
}

/// Read a declaration that the fast path (`values::parse_known`) does not take: a property or a shorthand of this file, or a value of another
/// property that few pages use (two layers, a corner that is no circle, `text-decoration` with a style). `false`: the value is not good.
#[cold]
#[inline(never)]
pub(crate) fn declaration(name: &str, text: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> bool {
    let start = out.len();
    let done = known_name(name, text, important, side, out).is_some();
    if !done {
        out.truncate(start);
    }
    done
}

fn known_name(name: &str, text: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> Option<()> {
    if let Some(p) = Property::from_name(name)
        && let Some(s) = spec(p)
    {
        let v = single(p, read(text, matches!(s.grammar, G::Names(..)))?, side)?;
        out.push(Declared { property: p, value: v, important, mirror: 0 });
        return Some(());
    }
    if name == "font" || name == "grid" {
        return rewritten(name, text, important, side, out);
    }
    let mirror = mirrors(name);
    let mut emit = |property: Property, value: Value| out.push(Declared { property, value, important, mirror });
    if name.starts_with("background") || name.starts_with("mask") && name != "mask-type" {
        return layers(name, read(text, false)?, side, &mut emit);
    }
    if let Some(sides) = inset_sides(name) {
        return insets(sides, text, side, &mut emit);
    }
    if let Some(longs) = longhands(name) {
        return shorthand(name, longs, read(text, name == "container")?, side, &mut emit);
    }
    common(name, text, side, &mut emit)
}

/// `font` with a word that its fast path does not know, and `grid`: the same as a few other declarations.
fn rewritten(name: &str, text: &str, important: bool, side: &mut Side, out: &mut Vec<Declared>) -> Option<()> {
    let mut also = |name: &str, text: &str| parse_declaration(name, text, important, side, out).then_some(());
    if name == "font" {
        let lower = text.trim().to_ascii_lowercase();
        if matches!(&*lower, "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar") {
            return also("font", "13.3333px sans-serif");
        }
        let (mut rest, mut stretch, mut caps) = (text.trim(), None, false);
        let mut kept = String::new();
        while let Some((word, after)) = rest.split_once(char::is_whitespace) {
            let w = word.to_ascii_lowercase();
            if w == "small-caps" && !caps {
                caps = true;
            } else if stretch.is_none() && (w.ends_with("condensed") || w.ends_with("expanded")) {
                stretch = Some(w);
            } else if matches!(&*w, "normal" | "italic" | "oblique" | "bold" | "bolder" | "lighter") || w.parse::<f32>().is_ok() {
                kept.push_str(word);
                kept.push(' ');
            } else {
                break;
            }
            rest = after.trim_start();
        }
        if !caps && stretch.is_none() {
            return None;
        }
        also("font", &format!("{kept}{rest}"))?;
        also("font-variant-caps", if caps { "small-caps" } else { "normal" })?;
        return stretch.map_or(Some(()), |s| also("font-stretch", &s));
    }
    // `grid: rows / auto-flow columns`, `grid: auto-flow rows / columns`, or what `grid-template` takes.
    let cut = |s: &str| {
        let mut words: Vec<&str> = s.split_whitespace().collect();
        let n = words.len();
        words.retain(|w| !w.eq_ignore_ascii_case("auto-flow"));
        let flow = words.len() < n;
        let m = words.len();
        words.retain(|w| !flow || !w.eq_ignore_ascii_case("dense"));
        flow.then(|| (words.len() < m, if words.is_empty() { "auto".to_string() } else { words.join(" ") }))
    };
    let (rows, columns) = text.split_once('/').unwrap_or((text, ""));
    let (flow, auto_rows, auto_columns) = match (cut(rows), cut(columns)) {
        (Some((dense, auto)), None) => {
            also("grid-template-columns", columns)?;
            also("grid-template-rows", "none")?;
            also("grid-template-areas", "none")?;
            (if dense { "row dense" } else { "row" }, auto, "auto".to_string())
        }
        (None, Some((dense, auto))) => {
            also("grid-template-rows", rows)?;
            also("grid-template-columns", "none")?;
            also("grid-template-areas", "none")?;
            (if dense { "column dense" } else { "column" }, "auto".to_string(), auto)
        }
        (None, None) => {
            also("grid-template", text)?;
            ("row", "auto".to_string(), "auto".to_string())
        }
        _ => return None,
    };
    also("grid-auto-flow", flow)?;
    also("grid-auto-rows", &auto_rows)?;
    also("grid-auto-columns", &auto_columns)
}

/// The sides that `name` sets, for a value with `anchor()`.
fn inset_sides(name: &str) -> Option<&'static [Property]> {
    use Property::*;
    Some(match name {
        "left" | "inset-inline-start" => &[Left],
        "right" | "inset-inline-end" => &[Right],
        "top" | "inset-block-start" => &[Top],
        "bottom" | "inset-block-end" => &[Bottom],
        "inset-inline" => &[Left, Right],
        "inset-block" => &[Top, Bottom],
        "inset" => &[Top, Right, Bottom, Left],
        _ => return None,
    })
}

/// `left`, `inset` and the like with an `anchor()` (CSS Anchor Positioning 1): the fast path takes all their other values. The value is a list:
/// the `anchor()` and the lengths to add to it. Layout reads it (`block.rs`).
fn insets(sides: &[Property], text: &str, side: &mut Side, emit: &mut dyn FnMut(Property, Value)) -> Option<()> {
    if !text.to_ascii_lowercase().contains("anchor(") {
        return None;
    }
    let mut parts = Vec::new();
    let (mut depth, mut from) = (0, 0);
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => {
                if from < i {
                    parts.push(&text[from..i]);
                }
                from = i + 1;
            }
            _ => {}
        }
    }
    if parts.is_empty() || parts.len() > sides.len() {
        return None;
    }
    for (i, &p) in sides.iter().enumerate() {
        let part = parts.get(i).or(if i == 3 { parts.get(1) } else { None }).unwrap_or(&parts[0]);
        let mut read = Vec::new();
        if part.to_ascii_lowercase().contains("anchor(") {
            emit(p, value(anchored(part)?, side));
        } else if parse_declaration(p.name(), part, false, side, &mut read) && let [d] = read[..] {
            emit(p, d.value);
        } else {
            return None;
        }
    }
    Some(())
}

/// `anchor(...)`, or a `calc()` of one with lengths added or taken off.
fn anchored(text: &str) -> Option<Vec<Atom>> {
    let inner = text.get(..5).filter(|c| c.eq_ignore_ascii_case("calc(")).and_then(|_| text[5..].strip_suffix(')'));
    let mut out = Vec::new();
    let (mut depth, mut from, mut minus) = (0, 0, false);
    let text = inner.unwrap_or(text);
    for (i, c) in text.char_indices().chain([(text.len(), '+')]) {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            // An operator has spaces around it. The end of the text closes the last term.
            '+' | '-' if depth == 0 && (i == text.len() || text[..i].ends_with(char::is_whitespace) && text[i + 1..].starts_with(char::is_whitespace)) => {
                let [atom] = &mut read(&text[from..i], true)?[..] else { return None };
                match atom {
                    Atom::Func(n, args) if &**n == "anchor" && !minus => {
                        if !anchor_args(args) {
                            return None;
                        }
                    }
                    Atom::Len(l) if minus => {
                        let mut lin = crate::gradient::linear(*l);
                        lin.0 = lin.0.map(|x| -x);
                        *l = lin.single()?;
                    }
                    Atom::Len(_) => {}
                    _ => return None,
                }
                out.push(atom.clone());
                (from, minus) = (i + 1, c == '-');
            }
            _ => {}
        }
    }
    (out.iter().filter(|a| matches!(a, Atom::Func(..))).count() == 1).then_some(out)
}

/// `[--name]? && [a side or a percent]`, then a length or percent after a comma for when there is no anchor.
fn anchor_args(args: &mut [Atom]) -> bool {
    const SIDES: &[&str] = &["left", "right", "top", "bottom", "start", "end", "self-start", "self-end", "center", "inside", "outside"];
    let cut = args.iter().position(|a| *a == Atom::Comma).unwrap_or(args.len());
    let (place, rest) = args.split_at_mut(cut);
    let (names, sides): (Vec<_>, Vec<_>) = place.iter_mut().partition(|a| a.word().starts_with("--"));
    let mut sides = sides;
    let good = match &mut sides[..] {
        [a] => matches!(a, Atom::Len(Length::Percent(_))) || known(std::slice::from_mut(*a), SIDES),
        _ => false,
    };
    good && names.len() <= 1 && (rest.is_empty() || matches!(rest, [_, a] if is_length(a, true, true)))
}

/// The lines of `text-decoration-line`: one word, or a keyword for two or three of them.
fn lines(words: &[Atom]) -> Option<Keyword> {
    let has = |w: &str| words.iter().filter(|a| a.is(w)).count();
    let (under, over, through) = (has("underline"), has("overline"), has("line-through"));
    if under.max(over).max(through) > 1 || under + over + through + has("blink") != words.len() {
        return (words.len() == 1 && has("none") == 1).then_some(Keyword::None);
    }
    Some(match (under, over, through) {
        (1, 0, 0) => Keyword::Underline,
        (0, 1, 0) => Keyword::Overline,
        (0, 0, 1) => Keyword::LineThrough,
        (1, 1, 0) => Keyword::UnderlineOverline,
        (1, 0, 1) => Keyword::UnderlineLineThrough,
        (0, 1, 1) => Keyword::OverlineLineThrough,
        (1, 1, 1) => Keyword::UnderlineOverlineLineThrough,
        _ => Keyword::None,
    })
}

const CURSORS: &[&str] = &[
    "auto", "default", "none", "context-menu", "help", "pointer", "progress", "wait", "cell", "crosshair", "text", "vertical-text", "alias", "copy", "move", "no-drop", "not-allowed", "grab", "grabbing", "e-resize",
    "n-resize", "ne-resize", "nw-resize", "s-resize", "se-resize", "sw-resize", "w-resize", "ew-resize", "ns-resize", "nesw-resize", "nwse-resize", "col-resize", "row-resize", "all-scroll", "zoom-in", "zoom-out",
];

/// The values of a property that has a fast path, and that the fast path does not take.
fn common(name: &str, text: &str, side: &mut Side, emit: &mut dyn FnMut(Property, Value)) -> Option<()> {
    use Property::*;
    // The names below. A bad value of any other name (`color: nonsense`) is not read again.
    if !matches!(name, "text-decoration" | "text-decoration-line" | "list-style" | "list-style-type" | "cursor" | "display" | "font-style" | "word-break" | "backdrop-filter") && !(name.starts_with("border-") && name.ends_with("radius")) {
        return None;
    }
    let list = read(text, name.starts_with("list-style"))?;
    match name {
        "text-decoration" => {
            let line = |a: &Atom| ["none", "underline", "overline", "line-through", "blink"].iter().any(|w| a.is(w));
            let (words, rest): (Vec<Atom>, Vec<Atom>) = list.into_iter().partition(line);
            emit(TextDecoration, Value::Keyword(if words.is_empty() { Keyword::None } else { lines(&words)? }));
            parts(&[TextDecorationStyle, TextDecorationColor, TextDecorationThickness], rest, side, emit)?;
        }
        "text-decoration-line" => emit(TextDecoration, Value::Keyword(lines(&list)?)),
        "list-style" => {
            let (mut kind, mut image, mut place) = (Vec::new(), Vec::new(), Vec::new());
            let mut none = 0;
            for a in list {
                match &a {
                    a if a.is("none") => none += 1,
                    a if a.is("inside") || a.is("outside") => place.push(a.clone()),
                    Atom::Url(_) | Atom::Image(_) => image.push(a),
                    _ => kind.push(a),
                }
            }
            if kind.len() > 1 || image.len() > 1 || place.len() > 1 || none + kind.len() + image.len() > 2 || none == 2 && kind.len() + image.len() > 0 {
                return None;
            }
            // One `none` is for the type, unless the type is there: then it is for the picture.
            let kind = if kind.is_empty() { if none > 0 { vec![Atom::Word("none".into())] } else { vec![Atom::Word("disc".into())] } } else { kind };
            let kind = marker(kind, side)?;
            emit(ListStyleType, kind);
            emit(ListStyleImage, if image.is_empty() { Value::Initial } else { single(ListStyleImage, image, side)? });
            emit(ListStylePosition, if place.is_empty() { Value::Initial } else { single(ListStylePosition, place, side)? });
        }
        "list-style-type" => emit(ListStyleType, marker(list, side)?),
        "border-radius" => {
            let mut halves = list.split(|a| *a == Atom::Slash);
            let four = |l: &[Atom]| {
                Some(match l {
                    [a] => [a, a, a, a].map(Atom::clone),
                    [a, b] => [a, b, a, b].map(Atom::clone),
                    [a, b, c] => [a, b, c, b].map(Atom::clone),
                    [a, b, c, d] => [a, b, c, d].map(Atom::clone),
                    _ => return None,
                })
            };
            let h = four(halves.next()?)?;
            let v = halves.next().map_or_else(|| Some(h.clone()), four)?;
            if halves.next().is_some() {
                return None;
            }
            for ((p, h), v) in [BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius].into_iter().zip(h).zip(v) {
                emit(p, corner(h, v, side)?);
            }
        }
        "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius" | "border-bottom-left-radius" | "border-start-start-radius" | "border-start-end-radius" | "border-end-start-radius" | "border-end-end-radius" => {
            let [h, v] = &list[..] else { return None };
            let p = match name {
                "border-start-start-radius" => BorderTopLeftRadius,
                "border-start-end-radius" => BorderTopRightRadius,
                "border-end-start-radius" => BorderBottomLeftRadius,
                "border-end-end-radius" => BorderBottomRightRadius,
                n => Property::from_name(n)?,
            };
            emit(p, corner(h.clone(), v.clone(), side)?);
        }
        "cursor" => {
            // The pictures are read and not used: the word after them is the value.
            let last = list.rsplit(|a| *a == Atom::Comma).next()?;
            let [w] = last else { return None };
            let k = CURSORS.iter().find(|k| w.is(k))?;
            emit(Cursor, Value::Keyword(Keyword::from_name(k).or_else(|| Keyword::from_rare_name(k))?));
        }
        "display" => {
            use Keyword as K;
            let mut words: Vec<String> = list.iter().map(|a| a.word().to_ascii_lowercase()).collect();
            let item = words.iter().position(|w| w == "list-item").map(|i| words.remove(i)).is_some();
            let outer = words.iter().position(|w| w == "block" || w == "inline").map(|i| words.remove(i));
            let inner = if words.len() > 1 { return None } else { words.pop() };
            let inline = outer.as_deref() == Some("inline");
            emit(Display, Value::Keyword(match (item, inline, inner.as_deref()) {
                (true, _, None | Some("flow" | "flow-root")) => K::ListItem,
                (false, true, Some("flow-root")) => K::InlineBlock,
                (false, true, None | Some("flow")) => K::Inline,
                (false, true, Some("flex")) => K::InlineFlex,
                (false, true, Some("grid")) => K::InlineGrid,
                (false, true, Some("table")) => K::InlineTable,
                (false, false, None | Some("flow")) => K::Block,
                (false, false, Some("flow-root")) => K::FlowRoot,
                (false, false, Some("flex")) => K::Flex,
                (false, false, Some("grid")) => K::Grid,
                (false, false, Some("table")) => K::Table,
                (false, _, Some("ruby")) => K::Inline,
                _ => return None,
            }));
        }
        "font-style" => match &list[..] {
            [w, Atom::Angle(_)] if w.is("oblique") => emit(FontStyle, Value::Keyword(Keyword::Oblique)),
            _ => return None,
        },
        "word-break" => match &list[..] {
            [w] if w.is("keep-all") => emit(WordBreak, Value::Keyword(Keyword::KeepAll)),
            [w] if w.is("break-word") => {
                emit(WordBreak, Value::Keyword(Keyword::Normal));
                emit(OverflowWrap, Value::Keyword(Keyword::Anywhere));
            }
            _ => return None,
        },
        "backdrop-filter" => {
            if !filters(&list) {
                return None;
            }
            match &list[..] {
                [Atom::Func(n, v)] if &**n == "blur" => match v.first() {
                    Some(Atom::Len(l)) => emit(BackdropFilter, Value::Length(*l)),
                    _ => emit(BackdropFilter, Value::Keyword(Keyword::None)),
                },
                _ => emit(BackdropFilter, value(list, side)),
            }
        }
        _ => return None,
    }
    Some(())
}

/// A corner: one length for a circle, a list of the two for an ellipse.
fn corner(h: Atom, v: Atom, side: &mut Side) -> Option<Value> {
    if !is_length(&h, false, true) || !is_length(&v, false, true) {
        return None;
    }
    let zero = |a: Atom| if a == Atom::Num(0.0) { Atom::Len(Length::Px(0.0)) } else { a };
    let (h, v) = (zero(h), zero(v));
    Some(if h == v { value(vec![h], side) } else { value(vec![h, v], side) })
}

/// `list-style-type`: a word of `counter_text`, any other name (it counts as `decimal`), or a string.
fn marker(list: Vec<Atom>, side: &mut Side) -> Option<Value> {
    match &list[..] {
        [Atom::Word(w)] => {
            let lower = w.to_ascii_lowercase();
            Some(match Keyword::from_name(&lower).or_else(|| Keyword::from_rare_name(&lower)) {
                Some(k) => Value::Keyword(k),
                None => value(list, side),
            })
        }
        [Atom::Str(_)] => Some(value(list, side)),
        _ => None,
    }
}

/// Give each part to the first property that takes it and has none yet. A property with no part gets its starting value.
fn parts(longs: &[Property], list: Vec<Atom>, side: &mut Side, emit: &mut dyn FnMut(Property, Value)) -> Option<()> {
    let mut got: Vec<Vec<Atom>> = vec![Vec::new(); longs.len()];
    for a in list {
        let mut one = [a];
        // The style of `text-emphasis` is one or two words: they stay together.
        let k = longs.iter().enumerate().position(|(i, &p)| (got[i].is_empty() || p == Property::TextEmphasisStyle) && good(&spec(p).expect("in SPECS").grammar, &mut one))?;
        let [a] = one;
        got[k].push(a);
    }
    for (&p, l) in longs.iter().zip(got) {
        let v = if l.is_empty() { Value::Initial } else { single(p, l, side)? };
        emit(p, v);
    }
    Some(())
}

/// The longhands of `background` (the first list) and `mask`: image, position, size, repeat, origin, clip, and attachment or mode and composite.
const BACKGROUND: [Property; 9] = {
    use Property::*;
    [BackgroundImage, BackgroundPositionX, BackgroundPositionY, BackgroundSizeX, BackgroundSizeY, BackgroundRepeat, BackgroundOrigin, BackgroundClip, BackgroundAttachment]
};
const MASK: [Property; 10] = {
    use Property::*;
    [MaskImage, MaskPositionX, MaskPositionY, MaskSizeX, MaskSizeY, MaskRepeat, MaskOrigin, MaskClip, MaskMode, MaskComposite]
};

fn percent(x: f32) -> Atom {
    Atom::Len(Length::Percent(x))
}

/// The place across and down of a `<position>`: an offset from the right or the bottom is `100% - offset`.
fn places(l: &[Atom]) -> Option<[Atom; 2]> {
    let one = |(a, far): (Atom, bool)| {
        let a = if a == Atom::Num(0.0) { Atom::Len(Length::Px(0.0)) } else { a };
        if !far {
            return Some(a);
        }
        let mut lin = match &a {
            Atom::Len(l) => crate::gradient::linear(*l),
            Atom::Calc(l) if l.len() == 1 => l[0],
            _ => return None,
        };
        lin.0 = lin.0.map(|x| -x);
        lin.0[calc::SLOTS - 1] += 100.0;
        Some(lin.single().map_or_else(|| Atom::Calc(vec![lin]), Atom::Len))
    };
    let [x, y] = place(l)?;
    Some([one(x)?, one(y)?])
}

fn layer_size(l: &[Atom]) -> Option<[Atom; 2]> {
    let word = |w: &str| Atom::Word(w.into());
    let one = |a: &Atom| match a {
        a if a.is("auto") => Some(word("auto")),
        Atom::Num(0.0) => Some(Atom::Len(Length::Px(0.0))),
        a => is_length(a, false, true).then(|| a.clone()),
    };
    match l {
        [a] if a.is("cover") => Some([word("cover"), word("auto")]),
        [a] if a.is("contain") => Some([word("contain"), word("auto")]),
        [a] => Some([one(a)?, word("auto")]),
        [a, b] => Some([one(a)?, one(b)?]),
        _ => None,
    }
}

fn layer_repeat(l: &[Atom]) -> Option<Vec<Atom>> {
    const ONE: &[&str] = &["repeat", "no-repeat", "round", "space"];
    let find = |a: &Atom, words: &[&'static str]| words.iter().copied().find(|w| a.is(w));
    let w = |w: &str| vec![Atom::Word(w.into())];
    match l {
        [a] => find(a, &["repeat", "no-repeat", "round", "space", "repeat-x", "repeat-y"]).map(w),
        [a, b] => Some(match (find(a, ONE)?, find(b, ONE)?) {
            (a, b) if a == b => w(a),
            ("repeat", "no-repeat") => w("repeat-x"),
            ("no-repeat", "repeat") => w("repeat-y"),
            (a, b) => vec![Atom::Word(a.into()), Atom::Word(b.into())],
        }),
        _ => None,
    }
}

fn layer_image(l: &[Atom]) -> Option<Vec<Atom>> {
    match l {
        [a] if a.is("none") => Some(vec![Atom::Word("none".into())]),
        [Atom::Url(0)] => Some(vec![Atom::Word("none".into())]),
        [a @ (Atom::Url(_) | Atom::Image(_))] => Some(vec![a.clone()]),
        _ => None,
    }
}

/// The `background-*` and `mask-*` lists, and the two shorthands. One layer has the values of the fast path (`values::picture_expand`): a number for
/// an address, a `Grid::Gradient`, a keyword or a length. More layers are a list with commas.
fn layers(name: &str, list: Vec<Atom>, side: &mut Side, emit: &mut dyn FnMut(Property, Value)) -> Option<()> {
    let back = name.starts_with("background");
    let group: &[Property] = if back { &BACKGROUND } else { &MASK };
    let mut got: Vec<Vec<Atom>> = vec![Vec::new(); group.len()];
    let mut put = |k: usize, l: Vec<Atom>, first: bool| {
        if !first {
            got[k].push(Atom::Comma);
        }
        got[k].extend(l);
    };
    let count = list.split(|a| *a == Atom::Comma).count();
    let mut color = None;
    let shorthand = name == "background" || name == "mask";
    let which: &[usize] = match name.split_once('-').map_or("", |n| n.1) {
        "" => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        "image" => &[0],
        "position" => &[1, 2],
        "position-x" => &[1],
        "position-y" => &[2],
        "size" => &[3, 4],
        // Not CSS: the names of the two halves, which `cssText` and `item()` write.
        "size-x" => &[3],
        "size-y" => &[4],
        "repeat" => &[5],
        _ => return None,
    };
    for (i, l) in list.split(|a| *a == Atom::Comma).enumerate() {
        let first = i == 0;
        if !shorthand {
            match which {
                [0] => put(0, layer_image(l)?, first),
                [1, 2] => {
                    let [x, y] = places(l)?;
                    put(1, vec![x], first);
                    put(2, vec![y], first);
                }
                [k @ (1 | 2)] => {
                    // One axis: `right 10px` has two parts.
                    let across = *k == 1;
                    if l.iter().any(|a| if across { a.is("top") || a.is("bottom") } else { a.is("left") || a.is("right") }) {
                        return None;
                    }
                    let mut both = l.to_vec();
                    both.push(Atom::Word("center".into()));
                    let [x, y] = if l.len() == 1 && !across { places(&[Atom::Word("center".into()), l[0].clone()])? } else { places(&both)? };
                    put(*k, vec![if across { x } else { y }], first);
                }
                [3, 4] => {
                    let [x, y] = layer_size(l)?;
                    put(3, vec![x], first);
                    put(4, vec![y], first);
                }
                [k @ (3 | 4)] if l.len() == 1 => {
                    let [x, _] = layer_size(l)?;
                    put(*k, vec![x], first);
                }
                [5] => put(5, layer_repeat(l)?, first),
                _ => return None,
            }
            continue;
        }
        let (mut image, mut at, mut by, mut repeat, mut boxes, mut attach) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut mode, mut composite) = (Vec::new(), Vec::new());
        let mut slash = false;
        for a in l {
            let is = |words: &[&str]| words.iter().any(|w| a.is(w));
            match a {
                Atom::Slash if !slash && !at.is_empty() => slash = true,
                Atom::Url(_) | Atom::Image(_) => image.push(a.clone()),
                _ if is(&["none"]) => image.push(a.clone()),
                _ if is(&["repeat", "no-repeat", "repeat-x", "repeat-y", "round", "space"]) => repeat.push(a.clone()),
                _ if back && is(&["scroll", "fixed", "local"]) => attach.push(a.clone()),
                _ if is(&["border-box", "padding-box", "content-box"]) || back && is(&["text"]) || !back && is(&["fill-box", "stroke-box", "view-box", "no-clip"]) => boxes.push(a.clone()),
                _ if !back && is(&["alpha", "luminance", "match-source"]) => mode.push(a.clone()),
                _ if !back && is(&["add", "subtract", "intersect", "exclude"]) => composite.push(a.clone()),
                Atom::Color(_) | Atom::Mix(_) if back && i + 1 == count && color.is_none() => color = Some(a.clone()),
                // The size follows the slash, and nothing else is a length after it.
                _ if slash && by.len() < 2 && (is(&["auto", "cover", "contain"]) || is_length(a, false, true)) => by.push(a.clone()),
                _ if !slash && (is(&["left", "right", "top", "bottom", "center"]) || is_length(a, true, true)) => at.push(a.clone()),
                _ => return None,
            }
        }
        if image.len() > 1 || boxes.len() > 2 || attach.len() > 1 || mode.len() > 1 || composite.len() > 1 || slash && by.is_empty() {
            return None;
        }
        put(0, if image.is_empty() { vec![Atom::Word("none".into())] } else { layer_image(&image)? }, first);
        let [x, y] = if at.is_empty() { [percent(0.0), percent(0.0)] } else { places(&at)? };
        put(1, vec![x], first);
        put(2, vec![y], first);
        let [w, h] = if by.is_empty() { [Atom::Word("auto".into()), Atom::Word("auto".into())] } else { layer_size(&by)? };
        put(3, vec![w], first);
        put(4, vec![h], first);
        put(5, if repeat.is_empty() { vec![Atom::Word("repeat".into())] } else { layer_repeat(&repeat)? }, first);
        // One box is for both. `text` and `no-clip` are only a clip.
        let clip_only = |a: &Atom| a.is("text") || a.is("no-clip");
        let (origin, clip) = match &boxes[..] {
            [a] if clip_only(a) => (None, Some(a.clone())),
            [a] => (Some(a.clone()), Some(a.clone())),
            [a, b] if clip_only(a) => (Some(b.clone()), Some(a.clone())),
            [a, b] => (Some(a.clone()), Some(b.clone())),
            _ => (None, None),
        };
        let word = |a: Option<Atom>, w: &str| vec![Atom::Word(a.map_or(w.into(), |a| a.word().to_ascii_lowercase().into()))];
        put(6, word(origin, if back { "padding-box" } else { "border-box" }), first);
        put(7, word(clip, "border-box"), first);
        if back {
            put(8, word(attach.pop(), "scroll"), first);
        } else {
            put(8, word(mode.pop(), "match-source"), first);
            put(9, word(composite.pop(), "add"), first);
        }
    }
    if name == "background" {
        let v = color.map_or(Value::Color(Color::TRANSPARENT), |c| value(vec![c], side));
        emit(Property::BackgroundColor, v);
    }
    for (k, mut l) in got.into_iter().enumerate() {
        if l.is_empty() {
            continue;
        }
        let v = match (k, &l[..]) {
            (0, [Atom::Url(id)]) => Value::Number(*id as f32),
            (0, [Atom::Image(_)]) => {
                let Some(Atom::Image(g)) = l.pop() else { return None };
                side.grids.push(Grid::Gradient(g));
                Value::Grid(side.grids.len() as u32 - 1)
            }
            _ => value(l, side),
        };
        emit(group[k], v);
    }
    Some(())
}

/// The other names of properties, and the names that they stand for.
pub const ALIASES: &[(&str, &str)] = &[
    ("-webkit-transform", "transform"),
    ("-webkit-transform-origin", "transform-origin"),
    ("-webkit-transition", "transition"),
    ("-webkit-transition-property", "transition-property"),
    ("-webkit-transition-duration", "transition-duration"),
    ("-webkit-transition-delay", "transition-delay"),
    ("-webkit-transition-timing-function", "transition-timing-function"),
    ("-webkit-animation", "animation"),
    ("-webkit-animation-name", "animation-name"),
    ("-webkit-animation-duration", "animation-duration"),
    ("-webkit-animation-delay", "animation-delay"),
    ("-webkit-animation-iteration-count", "animation-iteration-count"),
    ("-webkit-animation-timing-function", "animation-timing-function"),
    ("-webkit-animation-direction", "animation-direction"),
    ("-webkit-animation-fill-mode", "animation-fill-mode"),
    ("-webkit-animation-play-state", "animation-play-state"),
    ("-webkit-box-shadow", "box-shadow"),
    ("-webkit-box-sizing", "box-sizing"),
    ("-webkit-opacity", "opacity"),
    ("-webkit-appearance", "appearance"),
    ("-webkit-background-size", "background-size"),
    ("-webkit-border-radius", "border-radius"),
    ("-webkit-border-top-left-radius", "border-top-left-radius"),
    ("-webkit-border-top-right-radius", "border-top-right-radius"),
    ("-webkit-border-bottom-left-radius", "border-bottom-left-radius"),
    ("-webkit-border-bottom-right-radius", "border-bottom-right-radius"),
    ("-webkit-flex", "flex"),
    ("-webkit-flex-flow", "flex-flow"),
    ("-webkit-flex-direction", "flex-direction"),
    ("-webkit-flex-wrap", "flex-wrap"),
    ("-webkit-flex-grow", "flex-grow"),
    ("-webkit-flex-shrink", "flex-shrink"),
    ("-webkit-flex-basis", "flex-basis"),
    ("-webkit-order", "order"),
    ("-webkit-align-items", "align-items"),
    ("-webkit-align-content", "align-content"),
    ("-webkit-align-self", "align-self"),
    ("-webkit-justify-content", "justify-content"),
    ("-webkit-background-clip", "background-clip"),
    ("-webkit-background-origin", "background-origin"),
    ("-webkit-filter", "filter"),
    ("-webkit-clip-path", "clip-path"),
    ("-webkit-column-count", "column-count"),
    ("-webkit-column-width", "column-width"),
    ("-webkit-column-gap", "column-gap"),
    ("-webkit-columns", "columns"),
    ("-webkit-perspective", "perspective"),
    ("-webkit-perspective-origin", "perspective-origin"),
    ("-webkit-backface-visibility", "backface-visibility"),
    ("-webkit-transform-style", "transform-style"),
    ("-webkit-writing-mode", "writing-mode"),
    ("-webkit-font-feature-settings", "font-feature-settings"),
    ("-webkit-hyphens", "hyphens"),
    ("-webkit-text-emphasis", "text-emphasis"),
    ("-webkit-shape-outside", "shape-outside"),
    ("-webkit-initial-letter", "initial-letter"),
    ("-moz-tab-size", "tab-size"),
    ("-webkit-print-color-adjust", "print-color-adjust"),
    ("-webkit-text-decoration-color", "text-decoration-color"),
    ("page-break-before", "break-before"),
    ("page-break-after", "break-after"),
    ("page-break-inside", "break-inside"),
];

/// What the code that draws and lays out asks a style (`ComputedStyle::has`), each group a bit of the number of its set.
pub mod groups {
    pub const FIRST: u32 = 1 << 20;
    /// The painting of a box: backgrounds, masks, effects, outlines, `text-overflow`.
    pub const BOX: u32 = FIRST;
    /// The painting of text.
    pub const TEXT: u32 = FIRST << 1;
    /// The lines of text: indent, small capitals, balance.
    pub const FLOW: u32 = FIRST << 2;
    /// `tab-size`: the reset sheets put it on `html`, and only a tab asks for it.
    pub const TAB: u32 = FIRST << 3;
    /// List markers.
    pub const LIST: u32 = FIRST << 4;
    /// The layout of a box: columns, containment, zoom, writing mode.
    pub const LAYOUT: u32 = FIRST << 5;
    /// The painting of SVG shapes.
    pub const SVG: u32 = FIRST << 6;
    /// Scrolling.
    pub const SCROLL: u32 = FIRST << 7;
    /// Transforms.
    pub const TURN: u32 = FIRST << 8;
    /// The times of animations.
    pub const MOTION: u32 = FIRST << 9;
    /// Counters.
    pub const COUNT: u32 = FIRST << 10;
    /// The element, or one around it, has a `zoom`.
    pub const ZOOM: u32 = FIRST << 11;
}

/// The group of a property. 0: nothing but a script reads it.
pub(crate) fn group(p: Property) -> u32 {
    use Property::*;
    match p {
        TextFillColor | TextStrokeColor | TextStrokeWidth | TextShadow | TextDecorationColor | TextDecorationStyle | TextDecorationThickness | TextUnderlineOffset | TextUnderlinePosition | TextEmphasisStyle | TextEmphasisColor
        | TextEmphasisPosition => groups::TEXT,
        TextIndent | TextAlignLast | TextWrapStyle | FontVariantCaps | FontVariantPosition => groups::FLOW,
        TabSize => groups::TAB,
        ListStyleImage | ListStylePosition => groups::LIST,
        WritingMode | ColumnCount | ColumnWidth | ColumnFill | ColumnSpan | Contain | ContainIntrinsicWidth | ContainIntrinsicHeight | ContentVisibility | ContainerType | ShapeOutside | ShapeMargin
        | ShapeImageThreshold | ColumnRuleWidth | ColumnRuleStyle | ColumnRuleColor => if p == Contain || p == ColumnRuleStyle { groups::LAYOUT | groups::BOX } else { groups::LAYOUT },
        ScrollBehavior | ScrollMarginTop | ScrollMarginRight | ScrollMarginBottom | ScrollMarginLeft | ScrollPaddingTop | ScrollPaddingRight | ScrollPaddingBottom | ScrollPaddingLeft | ScrollSnapAlign
        | ScrollSnapStop | ScrollSnapType | OverscrollBehaviorX | OverscrollBehaviorY => groups::SCROLL,
        Translate | Rotate | Scale | Perspective | OffsetPath => groups::TURN | groups::BOX,
        TransformOrigin | PerspectiveOrigin | TransformBox | TransformStyle | BackfaceVisibility | OffsetAnchor | OffsetDistance | OffsetPosition | OffsetRotate => groups::TURN,
        ClipRule | Cx | Cy | R | Rx | Ry | X | Y | DominantBaseline | FillOpacity | FillRule | MarkerStart | MarkerMid | MarkerEnd | PaintOrder | StopColor | StopOpacity | StrokeLinecap | StrokeLinejoin | StrokeMiterlimit
        | StrokeOpacity | StrokeWidth | Stroke | Fill | StrokeDasharray | StrokeDashoffset | ShapeRendering | TextAnchor | VectorEffect | MaskType => groups::SVG,
        TextWrapMode | WhiteSpaceCollapse | TextCombineUpright | TextOrientation | TextRendering | UnicodeBidi | Hyphens | HyphenateCharacter | LineBreak | Quotes | FontFeatureSettings | FontKerning | FontOpticalSizing
        | FontPalette | FontStretch | FontSynthesisWeight | FontSynthesisStyle | FontSynthesisSmallCaps | FontVariantAlternates | FontVariantEastAsian | FontVariantLigatures | FontVariantNumeric | FontVariationSettings
        | TextDecorationSkipInk | CaretColor | AccentColor | ColorScheme | MathStyle | ImageOrientation | ImageRendering | PrintColorAdjust | ScrollbarColor | Resize | TouchAction | ColorInterpolation
        | AnimationTimingFunction | AnimationDirection | AnimationFillMode | AnimationPlayState | AnimationComposition | ColorInterpolationFilters | FloodColor | FloodOpacity | LightingColor | Page | BreakAfter | BreakBefore | BreakInside | ContainerName => 0,
        // The few places that read them look at the set of the style: an anchored box, a control, a first letter.
        PositionAnchor | FieldSizing | InitialLetter => 0,
        CounterIncrement | CounterReset | CounterSet => groups::COUNT,
        Zoom | ZoomUsed => groups::ZOOM,
        _ => groups::BOX,
    }
}

/// The name of the property that `name` stands for: `name` itself for nearly all of them.
pub fn alias(name: &str) -> &str {
    if !name.starts_with('-') && !name.starts_with("page-") {
        return name;
    }
    ALIASES.iter().find(|a| a.0 == name).map_or(name, |a| a.1)
}

// ------------------------------------------------------------------------------------------------ shorthands

const fn sides(k: Property) -> [Property; 4] {
    let i = k as usize;
    [Property::ALL[i], Property::ALL[i + 1], Property::ALL[i + 2], Property::ALL[i + 3]]
}
const MARGIN: [Property; 4] = sides(Property::ScrollMarginTop);
const PADDING: [Property; 4] = sides(Property::ScrollPaddingTop);

/// The longhands of a shorthand of this file, or the physical property of a logical name of it.
pub fn longhands(name: &str) -> Option<&'static [Property]> {
    use Property::*;
    Some(match alias(name) {
        "outline" => &[OutlineColor, OutlineStyle, OutlineWidth],
        "column-rule" => &[ColumnRuleWidth, ColumnRuleStyle, ColumnRuleColor],
        "columns" => &[ColumnWidth, ColumnCount],
        "text-emphasis" => &[TextEmphasisStyle, TextEmphasisColor],
        "-webkit-text-stroke" => &[TextStrokeWidth, TextStrokeColor],
        "border-image" => &[BorderImageSource, BorderImageSlice, BorderImageWidth, BorderImageOutset, BorderImageRepeat],
        "container" => &[ContainerName, ContainerType],
        "contain-intrinsic-size" => &[ContainIntrinsicWidth, ContainIntrinsicHeight],
        "contain-intrinsic-inline-size" => &[ContainIntrinsicWidth],
        "contain-intrinsic-block-size" => &[ContainIntrinsicHeight],
        "offset" => &[OffsetPosition, OffsetPath, OffsetDistance, OffsetRotate, OffsetAnchor],
        "font-variant" => &[FontVariantLigatures, FontVariantCaps, FontVariantAlternates, FontVariantNumeric, FontVariantEastAsian, FontVariantPosition],
        "font-synthesis" => &[FontSynthesisWeight, FontSynthesisStyle, FontSynthesisSmallCaps],
        "marker" => &[MarkerStart, MarkerMid, MarkerEnd],
        "text-wrap" => &[TextWrapMode, TextWrapStyle],
        "scroll-margin" => &MARGIN,
        "scroll-margin-block" => &[ScrollMarginTop, ScrollMarginBottom],
        "scroll-margin-inline" => &[ScrollMarginLeft, ScrollMarginRight],
        "scroll-margin-block-start" => &[ScrollMarginTop],
        "scroll-margin-block-end" => &[ScrollMarginBottom],
        "scroll-margin-inline-start" => &[ScrollMarginLeft],
        "scroll-margin-inline-end" => &[ScrollMarginRight],
        "scroll-padding" => &PADDING,
        "scroll-padding-block" => &[ScrollPaddingTop, ScrollPaddingBottom],
        "scroll-padding-inline" => &[ScrollPaddingLeft, ScrollPaddingRight],
        "scroll-padding-block-start" => &[ScrollPaddingTop],
        "scroll-padding-block-end" => &[ScrollPaddingBottom],
        "scroll-padding-inline-start" => &[ScrollPaddingLeft],
        "scroll-padding-inline-end" => &[ScrollPaddingRight],
        "overscroll-behavior" => &[OverscrollBehaviorX, OverscrollBehaviorY],
        "grid" => &[GridTemplateRows, GridTemplateColumns, GridTemplateAreas, GridAutoRows, GridAutoColumns, GridAutoFlow],
        "all" => {
            static ALL: LazyLock<Vec<Property>> = LazyLock::new(|| Property::ALL.iter().copied().filter(|p| !matches!(p, Direction | UnicodeBidi)).collect());
            &ALL
        }
        _ => return None,
    })
}

/// Split the value of a shorthand into its longhands. `None` when it is not good.
fn shorthand(name: &str, longs: &'static [Property], list: Vec<Atom>, side: &mut Side, emit: &mut dyn FnMut(Property, Value)) -> Option<()> {
    use Property::*;
    if name == "outline" {
        // `auto` is a style first, also a color.
        return parts(&[OutlineStyle, OutlineColor, OutlineWidth], list, side, emit);
    }
    if matches!(name, "column-rule" | "columns" | "text-emphasis" | "-webkit-text-stroke" | "text-wrap") {
        return parts(longs, list, side, emit);
    }
    let mut set = |p: Property, l: Vec<Atom>| single(p, l, side).map(|v| emit(p, v));
    let start = |p: Property| read(spec(p).map_or("none", |s| s.initial), false).unwrap_or_default();
    match name {
        "scroll-margin" | "scroll-padding" => {
            let [a, b, c, d] = match &list[..] {
                [a] => [a, a, a, a],
                [a, b] => [a, b, a, b],
                [a, b, c] => [a, b, c, b],
                [a, b, c, d] => [a, b, c, d],
                _ => return None,
            };
            for (p, a) in longs.iter().zip([a, b, c, d]) {
                set(*p, vec![a.clone()])?;
            }
        }
        "border-image" => {
            let (mut source, mut repeat) = (Vec::new(), Vec::new());
            let mut parts: [Vec<Atom>; 3] = Default::default();
            let mut at = 0;
            for a in list {
                match a {
                    Atom::Slash if at < 2 => at += 1,
                    Atom::Url(_) | Atom::Image(_) => source.push(a),
                    Atom::Word(ref w) if w.eq_ignore_ascii_case("none") => source.push(a),
                    Atom::Word(ref w) if ["stretch", "repeat", "round", "space"].iter().any(|k| w.eq_ignore_ascii_case(k)) => repeat.push(a),
                    a => parts[at].push(a),
                }
            }
            let [slice, width, outset] = parts;
            for (p, l) in longs.iter().zip([source, slice, width, outset, repeat]) {
                set(*p, if l.is_empty() { start(*p) } else { l })?;
            }
        }
        "container" => {
            let mut parts = list.split(|a| *a == Atom::Slash);
            set(ContainerName, parts.next()?.to_vec())?;
            set(ContainerType, parts.next().map_or_else(|| start(ContainerType), <[Atom]>::to_vec))?;
            if parts.next().is_some() {
                return None;
            }
        }
        "contain-intrinsic-size" => {
            // `auto 100px` is one side.
            let mut parts: Vec<Vec<Atom>> = Vec::new();
            for a in list {
                match parts.last_mut() {
                    Some(l) if matches!(&l[..], [w] if w.is("auto")) => l.push(a),
                    _ => parts.push(vec![a]),
                }
            }
            let (w, h) = match &parts[..] {
                [a] => (a, a),
                [a, b] => (a, b),
                _ => return None,
            };
            set(ContainIntrinsicWidth, w.clone())?;
            set(ContainIntrinsicHeight, h.clone())?;
        }
        "offset" => {
            let mut parts = list.split(|a| *a == Atom::Slash);
            let main = parts.next()?;
            let anchor = parts.next().map_or_else(|| start(OffsetAnchor), <[Atom]>::to_vec);
            let (mut position, mut path, mut distance, mut rotate) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for a in main {
                match a {
                    Atom::Func(..) | Atom::Url(_) => path.push(a.clone()),
                    Atom::Word(_) if a.is("none") && path.is_empty() => path.push(a.clone()),
                    Atom::Angle(_) => rotate.push(a.clone()),
                    Atom::Word(_) if a.is("reverse") || a.is("auto") && !path.is_empty() => rotate.push(a.clone()),
                    a if path.is_empty() => position.push(a.clone()),
                    a => distance.push(a.clone()),
                }
            }
            for (p, l) in [(OffsetPosition, position), (OffsetPath, path), (OffsetDistance, distance), (OffsetRotate, rotate), (OffsetAnchor, anchor)] {
                set(p, if l.is_empty() { start(p) } else { l })?;
            }
        }
        "font-variant" => {
            let mut got: Vec<Vec<Atom>> = vec![Vec::new(); longs.len()];
            match &list[..] {
                [w] if w.is("normal") => {}
                [w] if w.is("none") => got[0].push(w.clone()),
                _ => {
                    for a in list {
                        let mut one = [a];
                        let k = longs.iter().position(|&p| !one[0].is("normal") && !one[0].is("none") && good(&spec(p).expect("in SPECS").grammar, &mut one))?;
                        let [a] = one;
                        got[k].push(a);
                    }
                }
            }
            for (p, l) in longs.iter().zip(got) {
                set(*p, if l.is_empty() { start(*p) } else { l })?;
            }
        }
        "font-synthesis" => {
            let words = ["weight", "style", "small-caps"];
            let none = matches!(&list[..], [w] if w.is("none"));
            if !none && !list.iter().all(|a| words.iter().any(|w| a.is(w))) {
                return None;
            }
            for (p, w) in longs.iter().zip(words) {
                let on = !none && list.iter().any(|a| a.is(w));
                set(*p, vec![Atom::Word(if on { "auto" } else { "none" }.into())])?;
            }
        }
        "all" => return None,
        // One value for all of them (`marker`), or a start and an end.
        _ => match (&list[..], longs) {
            ([a], _) => {
                for p in longs {
                    set(*p, vec![a.clone()])?;
                }
            }
            ([a, b], &[p, q]) => {
                set(p, vec![a.clone()])?;
                set(q, vec![b.clone()])?;
            }
            _ if longs.len() == 1 => set(longs[0], list)?,
            _ => return None,
        },
    }
    Some(())
}

// ------------------------------------------------------------------------------------------------ the table

pub(crate) struct Spec {
    pub property: Property,
    pub inherited: bool,
    /// Only paint reads the value: a change needs no layout.
    pub paint: bool,
    pub initial: &'static str,
    pub grammar: G,
}

const fn s(property: Property, inherited: bool, paint: bool, initial: &'static str, grammar: G) -> Spec {
    Spec { property, inherited, paint, initial, grammar }
}

const STYLES: &[&str] = &["none", "hidden", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset"];
const WIDTHS: &[&str] = &["thin", "medium", "thick"];
const BLENDS: &[&str] = &["normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity", "plus-lighter"];
const BREAKS: &[&str] = &["auto", "avoid", "always", "all", "avoid-page", "page", "left", "right", "recto", "verso", "avoid-column", "column"];
const RULES: &[&str] = &["nonzero", "evenodd"];

fn timings(l: &[Atom]) -> bool {
    l.split(|a| *a == Atom::Comma).all(|i| i.len() == 1 && crate::mix::Ease::read(&text(i, None, &|_| String::new())).is_some())
}

fn position(l: &[Atom]) -> bool {
    place(l).is_some()
}

/// A `<position>`: the place across and the place down, each a percent or a length from the left or the top. An offset from the right or the bottom
/// is `(the offset, true)`.
pub fn place(l: &[Atom]) -> Option<[(Atom, bool); 2]> {
    let pct = |p| Atom::Len(Length::Percent(p));
    // 1: across, 2: down, 3: either.
    let one = |a: &Atom| -> Option<(Atom, bool, u8)> {
        Some(match a.word().to_ascii_lowercase().as_str() {
            "left" => (pct(0.0), false, 1),
            "right" => (pct(100.0), false, 1),
            "top" => (pct(0.0), false, 2),
            "bottom" => (pct(100.0), false, 2),
            "center" => (pct(50.0), false, 3),
            _ if is_length(a, true, true) => (a.clone(), false, 3),
            _ => return None,
        })
    };
    let half = || (pct(50.0), false);
    match l {
        [a] => {
            let (v, e, k) = one(a)?;
            Some(if k == 2 { [half(), (v, e)] } else { [(v, e), half()] })
        }
        [a, b] => {
            let (a, b) = (one(a)?, one(b)?);
            match (a.2, b.2) {
                (1 | 3, 2 | 3) => Some([(a.0, a.1), (b.0, b.1)]),
                (2 | 3, 1 | 3) => Some([(b.0, b.1), (a.0, a.1)]),
                _ => None,
            }
        }
        // `right 10px bottom 5px`, `left 10px center`.
        [_, _, _] | [_, _, _, _] => {
            let (mut x, mut y, mut i) = (None, None, 0);
            while i < l.len() {
                let (v, _, k) = one(&l[i]).filter(|_| !l[i].word().is_empty())?;
                let far = matches!(l[i].word().to_ascii_lowercase().as_str(), "right" | "bottom");
                let next = l.get(i + 1).filter(|a| is_length(a, true, true) && k != 3);
                let got = next.map_or((v, false), |n| (n.clone(), far));
                i += 1 + usize::from(next.is_some());
                let slot = match k {
                    1 => &mut x,
                    2 => &mut y,
                    _ if x.is_none() => &mut x,
                    _ => &mut y,
                };
                if slot.replace(got).is_some() {
                    return None;
                }
            }
            Some([x.unwrap_or_else(half), y.unwrap_or_else(half)])
        }
        _ => None,
    }
}

fn filters(l: &[Atom]) -> bool {
    l.iter().all(|a| match a {
        Atom::Url(_) => true,
        Atom::Func(n, v) => match (&**n, &v[..]) {
            ("blur", []) => true,
            ("blur", [r]) => is_length(r, false, false),
            ("hue-rotate", [] | [Atom::Angle(_) | Atom::Num(0.0)]) => true,
            ("brightness" | "contrast" | "grayscale" | "invert" | "opacity" | "saturate" | "sepia", []) => true,
            ("brightness" | "contrast" | "grayscale" | "invert" | "opacity" | "saturate" | "sepia", [n]) => n.num().is_some_and(|n| n >= 0.0),
            ("drop-shadow", v) => {
                let lens = v.iter().filter(|a| is_length(a, true, false)).count();
                (2..=3).contains(&lens) && v.iter().filter(|a| is_color(a)).count() == v.len() - lens && v.len() - lens <= 1
            }
            _ => false,
        },
        _ => false,
    })
}

/// `x y [blur] [color]`, apart by commas.
fn text_shadows(l: &[Atom]) -> bool {
    l.split(|a| *a == Atom::Comma).all(|v| {
        let lens = v.iter().filter(|a| is_length(a, true, false)).count();
        (2..=3).contains(&lens) && v.len() - lens <= 1 && v.iter().filter(|a| is_color(a)).count() == v.len() - lens
    })
}

const BOXES: [&str; 8] = ["border-box", "padding-box", "content-box", "margin-box", "fill-box", "stroke-box", "view-box", "auto"];

/// The parts of `v` before and after the word `at`.
fn around_at(v: &[Atom]) -> (&[Atom], &[Atom]) {
    match v.iter().position(|a| a.is("at")) {
        Some(i) => (&v[..i], &v[i + 1..]),
        None => (v, &[]),
    }
}

fn shape(a: &Atom) -> bool {
    let Atom::Func(n, v) = a else { return false };
    let radius = |a: &Atom| is_length(a, false, true) || ["closest-side", "farthest-side", "closest-corner", "farthest-corner"].iter().any(|w| a.is(w));
    match &**n {
        "circle" | "ellipse" => {
            let (r, at) = around_at(v);
            let most = if &**n == "circle" { 1 } else { 2 };
            r.len() <= most && r.iter().all(radius) && (at.is_empty() && r.len() == v.len() || position(at))
        }
        "inset" | "rect" | "xywh" => {
            let cut = v.iter().position(|a| a.is("round")).unwrap_or(v.len());
            (1..=4).contains(&cut) && v[..cut].iter().all(|a| is_length(a, true, true) || a.is("auto")) && v[cut..].iter().skip(1).all(|a| *a == Atom::Slash || is_length(a, false, true)) && cut + 1 != v.len()
        }
        "polygon" => {
            let v = match v.split_first() {
                Some((a, rest)) if a.is("nonzero") || a.is("evenodd") => rest.strip_prefix(&[Atom::Comma]).unwrap_or(rest),
                _ => v,
            };
            v.split(|a| *a == Atom::Comma).all(|p| p.len() == 2 && p.iter().all(|a| is_length(a, true, true)))
        }
        "path" => matches!(&v[..], [Atom::Str(_)] | [Atom::Word(_), Atom::Comma, Atom::Str(_)]),
        "ray" => v.iter().any(|a| matches!(a, Atom::Angle(_) | Atom::Num(_))),
        _ => false,
    }
}

fn shape_and_box(l: &[Atom]) -> bool {
    let is_box = |a: &Atom| BOXES.iter().any(|b| a.is(b));
    match l {
        [Atom::Url(_)] => true,
        [a] => shape(a) || is_box(a),
        [a, b] => shape(a) && is_box(b) || is_box(a) && shape(b),
        _ => false,
    }
}

fn shape_or_image(l: &[Atom]) -> bool {
    matches!(l, [Atom::Image(_)]) || shape_and_box(l)
}

fn picture(l: &[Atom]) -> bool {
    matches!(l, [Atom::Url(_) | Atom::Image(_)])
}

fn counters(l: &[Atom]) -> bool {
    let mut name = false;
    l.iter().all(|a| match a {
        Atom::Word(w) => {
            name = true;
            !w.eq_ignore_ascii_case("none")
        }
        Atom::Num(n) => std::mem::take(&mut name) && n.fract() == 0.0,
        _ => false,
    })
}

fn slice(l: &[Atom]) -> bool {
    let n: Vec<_> = l.iter().filter(|a| !a.is("fill")).collect();
    (1..=4).contains(&n.len()) && l.len() - n.len() <= 1 && n.iter().all(|a| a.num().is_some_and(|n| n >= 0.0))
}

fn image_sides(l: &[Atom]) -> bool {
    (1..=4).contains(&l.len()) && l.iter().all(|a| a.is("auto") || matches!(a, Atom::Num(n) if *n >= 0.0) || is_length(a, false, true))
}

fn image_repeat(l: &[Atom]) -> bool {
    (1..=2).contains(&l.len()) && l.iter().all(|a| ["stretch", "repeat", "round", "space"].iter().any(|w| a.is(w)))
}

fn intrinsic(l: &[Atom]) -> bool {
    let l = if l.first().is_some_and(|a| a.is("auto")) { &l[1..] } else { l };
    matches!(l, [a] if a.is("none") || is_length(a, false, false))
}

/// `10px 50% 3px`: the z has no percent.
fn moves(l: &[Atom]) -> bool {
    (1..=3).contains(&l.len()) && l.iter().enumerate().all(|(i, a)| is_length(a, true, i < 2))
}

/// `45deg`, `x 45deg`, `1 1 0 45deg`: the axis first or last.
fn rotation(l: &[Atom]) -> bool {
    let angle = |a: &Atom| matches!(a, Atom::Angle(_) | Atom::Num(0.0));
    match l {
        [a] => angle(a),
        [a, b] => [(a, b), (b, a)].iter().any(|(w, n)| angle(n) && (w.is("x") || w.is("y") || w.is("z"))),
        [a, b, c, d] => {
            let nums = |l: [&Atom; 3]| l.iter().all(|a| matches!(a, Atom::Num(_)));
            angle(d) && nums([a, b, c]) || angle(a) && nums([b, c, d])
        }
        _ => false,
    }
}

fn scales(l: &[Atom]) -> bool {
    (1..=3).contains(&l.len()) && l.iter().all(|a| a.num().is_some())
}

fn offset_rotation(l: &[Atom]) -> bool {
    let angles = l.iter().filter(|a| matches!(a, Atom::Angle(_) | Atom::Num(0.0))).count();
    let words = l.iter().filter(|a| a.is("auto") || a.is("reverse")).count();
    !l.is_empty() && angles <= 1 && words <= 1 && angles + words == l.len()
}

fn emphasis(l: &[Atom]) -> bool {
    match l {
        [Atom::Str(_)] => true,
        _ => {
            let fill = l.iter().filter(|a| a.is("filled") || a.is("open")).count();
            let mark = l.iter().filter(|a| ["dot", "circle", "double-circle", "triangle", "sesame"].iter().any(|w| a.is(w))).count();
            !l.is_empty() && fill <= 1 && mark <= 1 && fill + mark == l.len()
        }
    }
}

fn snap_align(l: &[Atom]) -> bool {
    (1..=2).contains(&l.len()) && l.iter().all(|a| ["none", "start", "end", "center"].iter().any(|w| a.is(w)))
}

fn snap_type(l: &[Atom]) -> bool {
    let axis = |a: &Atom| ["x", "y", "block", "inline", "both"].iter().any(|w| a.is(w));
    match l {
        [a] => axis(a),
        [a, b] => axis(a) && (b.is("mandatory") || b.is("proximity")),
        _ => false,
    }
}

fn indent(l: &[Atom]) -> bool {
    l.iter().filter(|a| is_length(a, true, true)).count() == 1 && l.iter().all(|a| is_length(a, true, true) || a.is("hanging") || a.is("each-line"))
}

fn quotes(l: &[Atom]) -> bool {
    l.len() % 2 == 0 && l.iter().all(|a| matches!(a, Atom::Str(_)))
}

fn string(l: &[Atom]) -> bool {
    matches!(l, [Atom::Str(_)])
}

fn color_pair(l: &[Atom]) -> bool {
    l.len() == 2 && l.iter().all(is_color)
}

fn link(l: &[Atom]) -> bool {
    matches!(l, [Atom::Url(_)])
}

fn stretch(l: &[Atom]) -> bool {
    matches!(l, [Atom::Len(Length::Percent(p))] if *p >= 0.0)
}

fn function_or_word(l: &[Atom]) -> bool {
    l.iter().all(|a| matches!(a, Atom::Func(..) | Atom::Word(_)))
}

fn decoration_thickness(l: &[Atom]) -> bool {
    matches!(l, [a] if is_length(a, true, true))
}

fn paint(l: &[Atom]) -> bool {
    l.iter().enumerate().all(|(i, a)| ["fill", "stroke", "markers"].iter().any(|w| a.is(w)) && !l[..i].contains(a))
}

fn margin_or_percent(l: &[Atom]) -> bool {
    matches!(l, [a] if is_length(a, false, true) || matches!(a, Atom::Num(n) if *n >= 0.0))
}

pub(crate) static SPECS: &[Spec] = {
    use G::*;
    use Property::*;
    &[
        // Text and fonts.
        s(TextFillColor, true, true, "currentcolor", C(&[])),
        s(TextStrokeColor, true, true, "currentcolor", C(&[])),
        s(TextStrokeWidth, true, true, "0px", L(WIDTHS, false, false)),
        s(TextIndent, true, false, "0px", F(&[], indent)),
        s(TabSize, true, false, "8", F(&[], margin_or_percent)),
        s(TextAlignLast, true, false, "auto", W(&["auto", "start", "end", "left", "right", "center", "justify"])),
        s(TextShadow, true, true, "none", F(&["none"], text_shadows)),
        s(TextDecorationColor, false, true, "currentcolor", C(&[])),
        s(TextDecorationStyle, false, true, "solid", W(&["solid", "double", "dotted", "dashed", "wavy"])),
        s(TextDecorationThickness, false, true, "auto", F(&["auto", "from-font"], decoration_thickness)),
        s(TextDecorationSkipInk, true, true, "auto", W(&["auto", "none", "all"])),
        s(TextUnderlineOffset, true, true, "auto", L(&["auto"], true, true)),
        s(TextUnderlinePosition, true, true, "auto", Many(&["auto"], &["from-font", "under", "left", "right"])),
        s(TextEmphasisStyle, true, false, "none", F(&["none"], emphasis)),
        s(TextEmphasisColor, true, true, "currentcolor", C(&[])),
        s(TextEmphasisPosition, true, true, "over", Many(&[], &["over", "under", "left", "right"])),
        s(TextWrapMode, true, false, "wrap", W(&["wrap", "nowrap"])),
        s(TextWrapStyle, true, false, "auto", W(&["auto", "balance", "pretty", "stable"])),
        s(WhiteSpaceCollapse, true, false, "collapse", W(&["collapse", "preserve", "preserve-breaks", "preserve-spaces", "break-spaces"])),
        s(TextCombineUpright, true, false, "none", W(&["none", "all"])),
        s(TextOrientation, true, false, "mixed", W(&["mixed", "upright", "sideways"])),
        s(TextRendering, true, true, "auto", W(&["auto", "optimizespeed", "optimizelegibility", "geometricprecision"])),
        s(WritingMode, true, false, "horizontal-tb", W(&["horizontal-tb", "vertical-rl", "vertical-lr", "sideways-rl", "sideways-lr"])),
        s(UnicodeBidi, false, false, "normal", W(&["normal", "embed", "isolate", "bidi-override", "isolate-override", "plaintext"])),
        s(Hyphens, true, false, "manual", W(&["none", "manual", "auto"])),
        s(HyphenateCharacter, true, false, "auto", F(&["auto"], string)),
        s(LineBreak, true, false, "auto", W(&["auto", "loose", "normal", "strict", "anywhere"])),
        s(ListStyleImage, true, false, "none", F(&["none"], picture)),
        s(ListStylePosition, true, false, "outside", W(&["outside", "inside"])),
        s(Quotes, true, false, "auto", F(&["auto", "none"], quotes)),
        s(FontFeatureSettings, true, false, "normal", Names(&["normal"], true)),
        s(FontKerning, true, false, "auto", W(&["auto", "normal", "none"])),
        s(FontOpticalSizing, true, false, "auto", W(&["auto", "none"])),
        s(FontPalette, true, true, "normal", Names(&["normal", "light", "dark"], false)),
        s(FontStretch, true, false, "100%", F(&["normal", "ultra-condensed", "extra-condensed", "condensed", "semi-condensed", "semi-expanded", "expanded", "extra-expanded", "ultra-expanded"], stretch)),
        s(FontSynthesisWeight, true, false, "auto", W(&["auto", "none"])),
        s(FontSynthesisStyle, true, false, "auto", W(&["auto", "none"])),
        s(FontSynthesisSmallCaps, true, false, "auto", W(&["auto", "none"])),
        s(FontVariantAlternates, true, false, "normal", F(&["normal", "historical-forms"], function_or_word)),
        s(FontVariantCaps, true, false, "normal", W(&["normal", "small-caps", "all-small-caps", "petite-caps", "all-petite-caps", "unicase", "titling-caps"])),
        s(FontVariantEastAsian, true, false, "normal", Many(&["normal"], &["jis78", "jis83", "jis90", "jis04", "simplified", "traditional", "full-width", "proportional-width", "ruby"])),
        s(FontVariantLigatures, true, false, "normal", Many(&["normal", "none"], &["common-ligatures", "no-common-ligatures", "discretionary-ligatures", "no-discretionary-ligatures", "historical-ligatures", "no-historical-ligatures", "contextual", "no-contextual"])),
        s(FontVariantNumeric, true, false, "normal", Many(&["normal"], &["lining-nums", "oldstyle-nums", "proportional-nums", "tabular-nums", "diagonal-fractions", "stacked-fractions", "ordinal", "slashed-zero"])),
        s(FontVariantPosition, true, false, "normal", W(&["normal", "sub", "super"])),
        s(FontVariationSettings, true, false, "normal", Names(&["normal"], true)),
        s(CaretColor, true, true, "auto", C(&["auto"])),
        s(AccentColor, true, true, "auto", C(&["auto"])),
        s(ColorScheme, true, true, "normal", Names(&["normal"], false)),
        s(MathStyle, true, false, "normal", W(&["normal", "compact"])),
        // Boxes and paint.
        s(BackgroundAttachment, false, true, "scroll", Layers(&["scroll", "fixed", "local"])),
        s(BackgroundBlendMode, false, true, "normal", Layers(BLENDS)),
        s(BackgroundClip, false, true, "border-box", Layers(&["border-box", "padding-box", "content-box", "text", "border-area"])),
        s(BackgroundOrigin, false, true, "padding-box", Layers(&["border-box", "padding-box", "content-box"])),
        s(BorderImageSource, false, true, "none", F(&["none"], picture)),
        s(BorderImageSlice, false, true, "100%", F(&[], slice)),
        s(BorderImageWidth, false, true, "1", F(&[], image_sides)),
        s(BorderImageOutset, false, true, "0", F(&[], image_sides)),
        s(BorderImageRepeat, false, true, "stretch", F(&[], image_repeat)),
        s(OutlineColor, false, true, "currentcolor", C(&["auto"])),
        s(OutlineStyle, false, true, "none", W(&["auto", "none", "dotted", "dashed", "solid", "double", "groove", "ridge", "inset", "outset"])),
        s(OutlineWidth, false, true, "3px", L(WIDTHS, false, false)),
        s(OutlineOffset, false, true, "0px", L(&[], true, false)),
        s(ClipPath, false, true, "none", F(&["none"], shape_and_box)),
        s(Filter, false, true, "none", F(&["none"], filters)),
        s(MixBlendMode, false, true, "normal", W(BLENDS)),
        s(MaskClip, false, true, "border-box", Layers(&["border-box", "padding-box", "content-box", "fill-box", "stroke-box", "view-box", "no-clip", "text"])),
        s(MaskComposite, false, true, "add", Layers(&["add", "subtract", "intersect", "exclude"])),
        s(MaskMode, false, true, "match-source", Layers(&["match-source", "alpha", "luminance"])),
        s(MaskOrigin, false, true, "border-box", Layers(&["border-box", "padding-box", "content-box", "fill-box", "stroke-box", "view-box"])),
        s(MaskType, false, true, "luminance", W(&["luminance", "alpha"])),
        s(ObjectPosition, false, true, "50% 50%", F(&[], position)),
        s(ImageOrientation, true, false, "from-image", W(&["from-image", "none"])),
        s(ImageRendering, true, true, "auto", W(&["auto", "smooth", "crisp-edges", "pixelated", "-webkit-optimize-contrast"])),
        s(EmptyCells, true, true, "show", W(&["show", "hide"])),
        s(PrintColorAdjust, true, true, "economy", W(&["economy", "exact"])),
        // Read by the host (`browser_motion.rs`): one word or timing function for each name of `animation-name`.
        s(AnimationTimingFunction, false, true, "ease", F(&[], timings)),
        s(AnimationDirection, false, true, "normal", Layers(&["normal", "reverse", "alternate", "alternate-reverse"])),
        s(AnimationFillMode, false, true, "none", Layers(&["none", "forwards", "backwards", "both"])),
        s(AnimationPlayState, false, true, "running", Layers(&["running", "paused"])),
        s(AnimationComposition, false, true, "replace", Layers(&["replace", "add", "accumulate"])),
        s(Resize, false, true, "none", W(&["none", "both", "horizontal", "vertical", "block", "inline"])),
        s(ScrollbarColor, true, true, "auto", F(&["auto"], color_pair)),
        s(WillChange, false, true, "auto", Names(&["auto"], true)),
        // The next four are read by the turns of layout (`turns.rs`): a change of them needs a new layout.
        s(Perspective, false, false, "none", L(&["none"], false, false)),
        s(PerspectiveOrigin, false, false, "50% 50%", F(&[], position)),
        s(BackfaceVisibility, false, false, "visible", W(&["visible", "hidden"])),
        s(TransformBox, false, false, "view-box", W(&["content-box", "border-box", "fill-box", "stroke-box", "view-box"])),
        s(TransformStyle, false, false, "flat", W(&["flat", "preserve-3d"])),
        s(Translate, false, false, "none", F(&["none"], moves)),
        s(Rotate, false, false, "none", F(&["none"], rotation)),
        s(Scale, false, false, "none", F(&["none"], scales)),
        s(OffsetAnchor, false, false, "auto", F(&["auto"], position)),
        s(OffsetDistance, false, false, "0px", L(&[], true, true)),
        s(OffsetPath, false, false, "none", F(&["none"], shape_and_box)),
        s(OffsetPosition, false, false, "normal", F(&["normal", "auto"], position)),
        s(OffsetRotate, false, false, "auto", F(&[], offset_rotation)),
        // Layout.
        s(BreakAfter, false, false, "auto", W(BREAKS)),
        s(BreakBefore, false, false, "auto", W(BREAKS)),
        s(BreakInside, false, false, "auto", W(&["auto", "avoid", "avoid-page", "avoid-column"])),
        s(ColumnCount, false, false, "auto", N(&["auto"], 1.0)),
        s(ColumnWidth, false, false, "auto", L(&["auto"], false, false)),
        s(ColumnFill, false, false, "balance", W(&["auto", "balance"])),
        s(ColumnSpan, false, false, "none", W(&["none", "all"])),
        s(ColumnRuleWidth, false, true, "3px", L(WIDTHS, false, false)),
        s(ColumnRuleStyle, false, true, "none", W(STYLES)),
        s(ColumnRuleColor, false, true, "currentcolor", C(&[])),
        s(Contain, false, false, "none", Many(&["none", "strict", "content"], &["size", "inline-size", "layout", "style", "paint"])),
        s(ContainIntrinsicWidth, false, false, "none", F(&["none"], intrinsic)),
        s(ContainIntrinsicHeight, false, false, "none", F(&["none"], intrinsic)),
        s(ContentVisibility, false, false, "visible", W(&["visible", "auto", "hidden"])),
        s(ContainerName, false, false, "none", Names(&["none"], false)),
        s(ContainerType, false, false, "normal", Many(&["normal"], &["size", "inline-size", "scroll-state"])),
        s(CounterIncrement, false, false, "none", F(&["none"], counters)),
        s(CounterReset, false, false, "none", F(&["none"], counters)),
        s(CounterSet, false, false, "none", F(&["none"], counters)),
        s(Page, false, true, "auto", Names(&["auto"], false)),
        s(ShapeImageThreshold, false, false, "0", Share),
        s(ShapeMargin, false, false, "0px", L(&[], false, true)),
        s(ShapeOutside, false, false, "none", F(&["none"], shape_or_image)),
        s(AnchorName, false, false, "none", F(&["none"], anchor_names)),
        s(PositionAnchor, false, false, "normal", F(&["normal", "auto", "none"], anchor_name)),
        s(FieldSizing, false, false, "fixed", W(&["fixed", "content"])),
        s(InitialLetter, false, false, "normal", F(&["normal"], initial_letter)),
        s(Zoom, false, false, "1", F(&["normal"], margin_or_percent)),
        s(ZoomUsed, true, false, "1", N(&[], 0.0)),
        // Scrolling and input.
        s(OverscrollBehaviorX, false, true, "auto", W(&["auto", "contain", "none"])),
        s(OverscrollBehaviorY, false, true, "auto", W(&["auto", "contain", "none"])),
        s(ScrollBehavior, false, true, "auto", W(&["auto", "smooth"])),
        s(ScrollMarginTop, false, true, "0px", L(&[], true, false)),
        s(ScrollMarginRight, false, true, "0px", L(&[], true, false)),
        s(ScrollMarginBottom, false, true, "0px", L(&[], true, false)),
        s(ScrollMarginLeft, false, true, "0px", L(&[], true, false)),
        s(ScrollPaddingTop, false, true, "auto", L(&["auto"], false, true)),
        s(ScrollPaddingRight, false, true, "auto", L(&["auto"], false, true)),
        s(ScrollPaddingBottom, false, true, "auto", L(&["auto"], false, true)),
        s(ScrollPaddingLeft, false, true, "auto", L(&["auto"], false, true)),
        s(ScrollSnapAlign, false, true, "none", F(&[], snap_align)),
        s(ScrollSnapStop, false, true, "normal", W(&["normal", "always"])),
        s(ScrollSnapType, false, true, "none", F(&["none"], snap_type)),
        s(TouchAction, false, true, "auto", Many(&["auto", "none", "manipulation"], &["pan-x", "pan-y", "pan-left", "pan-right", "pan-up", "pan-down", "pinch-zoom"])),
        // SVG.
        s(ClipRule, true, true, "nonzero", W(RULES)),
        s(ColorInterpolation, true, true, "srgb", W(&["auto", "srgb", "linearrgb"])),
        s(ColorInterpolationFilters, true, true, "linearrgb", W(&["auto", "srgb", "linearrgb"])),
        s(Cx, false, true, "0px", L(&[], true, true)),
        s(Cy, false, true, "0px", L(&[], true, true)),
        s(R, false, true, "0px", L(&[], false, true)),
        s(Rx, false, true, "auto", L(&["auto"], false, true)),
        s(Ry, false, true, "auto", L(&["auto"], false, true)),
        s(X, false, true, "0px", L(&[], true, true)),
        s(Y, false, true, "0px", L(&[], true, true)),
        s(DominantBaseline, true, true, "auto", W(&["auto", "alphabetic", "central", "hanging", "ideographic", "mathematical", "middle", "text-after-edge", "text-before-edge", "text-bottom", "text-top"])),
        s(FillOpacity, true, true, "1", Share),
        s(FillRule, true, true, "nonzero", W(RULES)),
        s(FloodColor, false, true, "rgb(0, 0, 0)", C(&[])),
        s(FloodOpacity, false, true, "1", Share),
        s(LightingColor, false, true, "rgb(255, 255, 255)", C(&[])),
        s(MarkerStart, true, true, "none", F(&["none"], link)),
        s(MarkerMid, true, true, "none", F(&["none"], link)),
        s(MarkerEnd, true, true, "none", F(&["none"], link)),
        s(PaintOrder, true, true, "normal", F(&["normal"], paint)),
        s(ShapeRendering, true, true, "auto", W(&["auto", "optimizespeed", "crispedges", "geometricprecision"])),
        s(StopColor, false, true, "rgb(0, 0, 0)", C(&[])),
        s(StopOpacity, false, true, "1", Share),
        s(StrokeLinecap, true, true, "butt", W(&["butt", "round", "square"])),
        s(StrokeLinejoin, true, true, "miter", W(&["miter", "round", "bevel"])),
        s(StrokeMiterlimit, true, true, "4", N(&[], 1.0)),
        s(StrokeOpacity, true, true, "1", Share),
        s(StrokeWidth, true, true, "1px", F(&[], margin_or_percent)),
        s(TextAnchor, true, true, "start", W(&["start", "middle", "end"])),
        s(VectorEffect, false, true, "none", W(&["none", "non-scaling-stroke"])),
    ]
};

/// The properties that are read and have a computed value, and that change nothing here.
pub const NO_EFFECT: &[(&str, &str)] = &[
    ("break-after, break-before, break-inside, page", "there are no pages; columns read `break-inside: avoid` and `break-before: column`"),
    ("color-interpolation, color-interpolation-filters, flood-color, flood-opacity, lighting-color", "SVG filters are not built"),
    ("content-visibility: auto", "all of the page is laid out"),
    ("font-palette, font-variant-alternates, font-variant-east-asian, font-variant-position", "the built-in fonts have no feature tables, and web fonts do not read them yet"),
    ("font-feature-settings, font-kerning, font-optical-sizing, font-variant-ligatures, font-variant-numeric, font-variation-settings, font-stretch on a built-in font", "the built-in fonts have one width, no axis and no feature tables"),
    ("line-break", "the line breaker has one set of rules"),
    ("math-style", "MathML is not laid out"),
    ("overscroll-behavior, touch-action", "there is no overscroll effect and no touch panning to stop"),
    ("print-color-adjust", "there is no print"),
    ("text-rendering, shape-rendering", "one quality of drawing"),
    ("unicode-bidi", "the bidi rules of the text are used"),
    ("will-change", "it is a hint"),
];

pub(crate) fn spec(p: Property) -> Option<&'static Spec> {
    // The place of each property in `SPECS`.
    static AT: LazyLock<Vec<u16>> = LazyLock::new(|| {
        let mut at = vec![u16::MAX; Property::COUNT];
        for (i, s) in SPECS.iter().enumerate() {
            at[s.property as usize] = i as u16;
        }
        at
    });
    SPECS.get(usize::from(AT[p as usize]))
}

/// The starting value of a property of `SPECS`. `Value::Initial` when it is not one simple value: `initial_text` has its text.
pub(crate) fn initial(p: Property) -> Value {
    static ALL: LazyLock<Vec<Value>> = LazyLock::new(|| {
        let mut all = vec![Value::Initial; Property::COUNT];
        for s in SPECS {
            let mut side = Side::default();
            let v = read(s.initial, false).and_then(|l| single(s.property, l, &mut side));
            all[s.property as usize] = v.filter(|v| !matches!(v, Value::Grid(_))).unwrap_or(Value::Initial);
        }
        all
    });
    ALL[p as usize]
}

pub fn initial_text(p: Property) -> Option<&'static str> {
    spec(p).map(|s| s.initial)
}

/// Does only paint read the picture property `p`? The rule is closed: a property that is not named here and has no `paint` flag
/// in `SPECS` makes a layout. An inline box that has no paint is left out of its line (`layout::inline::decorated`): on a `display: inline`
/// element that gets or loses `p` (`inline`), the properties that make it count as painted also make a layout.
pub(crate) fn paint_only(p: Property, inline: bool) -> bool {
    use Property::*;
    if inline && matches!(p, BoxShadow | OutlineStyle | BackgroundImage | MaskImage | Filter | BackdropFilter | ClipPath | MixBlendMode | Isolation | AnchorName) {
        return false;
    }
    match spec(p) {
        Some(s) => s.paint,
        None => matches!(p, BackgroundSizeX | BackgroundSizeY | BackgroundPositionX | BackgroundPositionY | BackgroundRepeat | BackgroundImage | MaskImage | MaskSizeX | MaskSizeY | MaskPositionX | MaskPositionY | MaskRepeat | BackdropFilter | BoxShadow | Isolation | StrokeDasharray | StrokeDashoffset),
    }
}

fn anchor_name(l: &[Atom]) -> bool {
    matches!(l, [a] if a.word().starts_with("--"))
}

fn anchor_names(l: &[Atom]) -> bool {
    l.split(|a| *a == Atom::Comma).all(anchor_name)
}

/// `initial-letter: <number> [<integer> | drop | raise]?`: how many lines the letter is tall, and how many it sinks.
fn initial_letter(l: &[Atom]) -> bool {
    let size = |a: &Atom| matches!(a, Atom::Num(n) if *n >= 1.0);
    match l {
        [a] => size(a),
        [a, Atom::Num(n)] => size(a) && *n >= 1.0 && n.fract() == 0.0,
        [a, b] => size(a) && (b.is("drop") || b.is("raise")),
        _ => false,
    }
}

// ------------------------------------------------------------------------------------------------ writing

/// A number with at most 6 digits, as Chrome writes it.
fn n(x: f32) -> String {
    crate::transform::num(x)
}

fn color_text(c: Color) -> String {
    let c = crate::wide::plain(c);
    if c.a == 255 { format!("rgb({}, {}, {})", c.r, c.g, c.b) } else { format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, n((c.a as f32 / 255.0 * 1000.0).round() / 1000.0)) }
}

/// The text of a list. `current` is written for `currentcolor`; `None` writes the word. `gradient` writes a gradient.
pub fn text(list: &[Atom], current: Option<Color>, gradient: &dyn Fn(&Gradient) -> String) -> String {
    let mut out = String::new();
    for (i, a) in list.iter().enumerate() {
        if i > 0 && *a != Atom::Comma {
            out.push(' ');
        }
        match a {
            Atom::Word(w) => out.push_str(w),
            Atom::Str(s) => out.push_str(&format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))),
            Atom::Num(x) => out.push_str(&n(*x)),
            Atom::Len(l) => {
                let unit = match l {
                    Length::Px(_) => "px",
                    Length::Em(_) => "em",
                    Length::Rem(_) => "rem",
                    Length::Percent(_) => "%",
                    Length::Vw(_) => "vw",
                    Length::Vh(_) => "vh",
                    Length::Vmin(_) => "vmin",
                    Length::Vmax(_) => "vmax",
                    Length::Cqw(_) => "cqw",
                    Length::Cqh(_) => "cqh",
                    Length::Cqmin(_) => "cqmin",
                    Length::Cqmax(_) => "cqmax",
                    Length::Ex(_) => "ex",
                    Length::Ch(_) => "ch",
                    Length::Lh(_) => "lh",
                    Length::Calc(_) => "",
                };
                out.push_str(&n(crate::grid::len_value(*l)));
                out.push_str(unit);
            }
            Atom::Calc(l) => {
                let l = l.first().copied().unwrap_or_default();
                out.push_str(&format!("calc({}% {} {}px)", n(l.pct()), if l.px() < 0.0 { '-' } else { '+' }, n(l.px().abs())));
            }
            Atom::Angle(x) => out.push_str(&format!("{}deg", n(*x))),
            Atom::Color(c) => match c.or(current) {
                Some(c) => out.push_str(&color_text(c)),
                None => out.push_str("currentcolor"),
            },
            Atom::Mix(e) => out.push_str(e.text()),
            Atom::Url(id) => out.push_str(&crate::urls::get(*id).map_or("none".to_string(), |u| format!("url(\"{u}\")"))),
            Atom::Image(g) => out.push_str(&gradient(g)),
            Atom::Func(name, inner) => out.push_str(&format!("{name}({})", text(inner, current, gradient))),
            Atom::Comma => out.push(','),
            Atom::Slash => out.push('/'),
        }
    }
    out
}

/// Split at the commas that are not inside a function: the layers of a list.
fn split_layers(t: &str) -> Vec<&str> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, 0);
    for (i, c) in t.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(t[from..i].trim());
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(t[from..].trim());
    out
}

/// Does `join` write the shorthand `name`?
pub fn joins(name: &str) -> bool {
    let known = longhands(name).is_some() && name != "grid" && name != "all";
    known || matches!(name, "background" | "mask" | "background-size" | "mask-size" | "background-position" | "mask-position" | "list-style" | "text-decoration")
}

/// The computed text of a shorthand from the texts of its longhands (`values::all_longhands`, in that order), the way Chrome writes it. `None` for a
/// shorthand that the declaration block writes (`browser_style_block.rs`).
pub fn join(name: &str, t: &[String]) -> Option<String> {
    let at = |i: usize| t[i].as_str();
    // The parts that are not at the starting value; the first starting value when there is none.
    let changed = |starts: &[&str]| {
        let list: Vec<&str> = t.iter().zip(starts).filter(|(t, s)| t != s).map(|(t, _)| t.as_str()).collect();
        if list.is_empty() { starts[0].to_string() } else { list.join(" ") }
    };
    let pair = |a: &str, b: &str| if a == b { a.to_string() } else { format!("{a} {b}") };
    Some(match alias(name) {
        "outline" | "column-rule" | "-webkit-text-stroke" => t.join(" "),
        "columns" => changed(&["auto", "auto"]),
        "text-wrap" => changed(&["wrap", "auto"]),
        "text-emphasis" => t.join(" "),
        "font-variant" => match at(0) {
            "none" => "none".into(),
            _ => changed(&["normal"; 6]),
        },
        "font-synthesis" => {
            let on: Vec<&str> = ["weight", "style", "small-caps"].into_iter().zip(t).filter(|(_, t)| *t == "auto").map(|(w, _)| w).collect();
            if on.is_empty() { "none".into() } else { on.join(" ") }
        }
        "marker" => if t.iter().all(|x| x == at(0)) { at(0).into() } else { String::new() },
        "text-decoration" => match (at(1), at(3)) {
            ("solid", "auto") => at(0).into(),
            _ => t.iter().zip(["", "solid", "", "auto"]).filter(|(t, s)| t != s).map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(" "),
        },
        "list-style" => format!("{} {} {}", at(2), at(1), at(0)),
        "container" => if at(1) == "normal" { at(0).into() } else { format!("{} / {}", at(0), at(1)) },
        "contain-intrinsic-size" | "overscroll-behavior" | "scroll-margin-block" | "scroll-margin-inline" | "scroll-padding-block" | "scroll-padding-inline" => pair(at(0), at(1)),
        "scroll-margin" | "scroll-padding" => match (at(0) == at(2), at(1) == at(3)) {
            (true, true) => pair(at(0), at(1)),
            (false, true) => format!("{} {} {}", at(0), at(1), at(2)),
            _ => t.join(" "),
        },
        "border-image" => match at(0) {
            "none" => "none".into(),
            _ => format!("{} {} / {} / {} {}", at(0), at(1), at(2), at(3), at(4)),
        },
        "offset" => match at(1) {
            "none" => format!("none {} {}", at(2), at(3)),
            _ => format!("{} {} {}", at(1), at(2), at(3)),
        },
        "background-size" | "mask-size" | "background-position" | "mask-position" => {
            let (x, y) = (split_layers(at(0)), split_layers(at(1)));
            let size = name.ends_with("size");
            x.iter().enumerate().map(|(i, x)| match y.get(i % y.len()) {
                Some(&y) if !size || y != "auto" => format!("{x} {y}"),
                _ => x.to_string(),
            }).collect::<Vec<_>>().join(", ")
        }
        "background" | "mask" => {
            let back = name == "background";
            let (color, t) = if back { (at(0), &t[1..]) } else { ("", t) };
            let l: Vec<Vec<&str>> = t.iter().map(|t| split_layers(t)).collect();
            let n = l[0].len();
            (0..n)
                .map(|i| {
                    let g = |k: usize| l[k][i % l[k].len()];
                    // The list is image, size (2), position (2), repeat, origin, clip, attachment.
                    let size = if g(2) == "auto" { g(1).to_string() } else { format!("{} {}", g(1), g(2)) };
                    let mut out = String::new();
                    if back && i + 1 == n {
                        out.push_str(color);
                        out.push(' ');
                    }
                    out.push_str(&if back { format!("{} {} {} {} {} / {size} {} {}", g(0), g(5), g(8), g(3), g(4), g(6), g(7)) } else { format!("{} {} {} / {size} {}", g(0), g(3), g(4), g(5)) });
                    out
                })
                .collect::<Vec<_>>()
                .join(", ")
        }
        _ => return None,
    })
}
