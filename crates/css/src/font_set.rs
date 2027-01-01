//! The faces of a document and the CSS Fonts 4 choice among them (section 5.2). No file is read here: the loader in `bare` fills the state.
//!
//! A page with no `@font-face` has an empty set (`is_empty`): one empty vector and one empty map, and no lookup. A family name that no rule
//! names has no entry. The checks of the choice ran in Chrome 159 (`font_set_tests.rs`).
//!
//! The choice, for one family and one request (weight, style, stretch):
//! 1. The faces of the family that have the same three descriptors form one candidate. They differ only in `unicode-range`.
//! 2. The candidates are narrowed in order: stretch, then style, then weight. At each step the candidates with the best distance stay.
//! 3. If more than one candidate stays, the last one in the sheets wins. Chrome keeps its candidates in a hash map, so this order is a
//!    hypothesis. No page should rely on it.
//! 4. The faces of the winner are the segmented face. For one character the last face of the sheets whose range holds it draws it.
//!    A character that no face of the winner holds goes on to the next family of the list: the other candidates are not tried.
//!
//! Style follows Chrome: `normal` is the slope 0, `italic` is the slope 14 (the same as `oblique` with no angle), and an oblique range is
//! its angles. A request of 14 or more prefers the greater slope first (ascending), then the lesser (descending). A smaller request prefers
//! the lesser first. This gives the order of the standard, and it puts `italic` before `oblique 20deg` for `normal`, as Chrome does.

use crate::families::{self, Name};
use crate::font_face::{FontFace, Style};
use crate::parser::{AtBody, AtRule, Rule};
use crate::tokenizer::tokenize;
use std::collections::HashMap;
use std::sync::Arc;

/// What a request asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub weight: f32,
    /// `Normal`, `Italic`, or `Oblique(a, a)`.
    pub style: Style,
    /// Percent of normal width.
    pub stretch: f32,
}

/// Where a face is in its life.
#[derive(Clone, Debug)]
pub enum State {
    Unloaded,
    Loading,
    /// The decoded file (TrueType or OpenType). The bytes are held once.
    Loaded(Arc<[u8]>),
    /// The file of an installed font: its bytes live as long as the process. The number is the place of the face in a collection.
    Installed(&'static [u8], u32),
    Failed,
}

impl State {
    /// The file of a face that is loaded, and the place of the face in it.
    pub fn file(&self) -> Option<(&[u8], u32)> {
        match self {
            State::Loaded(b) => Some((b, 0)),
            State::Installed(b, i) => Some((b, *i)),
            _ => None,
        }
    }

    /// Has the load ended, with a file or without one?
    pub fn ended(&self) -> bool {
        matches!(self, State::Loaded(_) | State::Installed(..) | State::Failed)
    }
}

#[derive(Clone, Debug)]
pub struct WebFace {
    pub face: FontFace,
    pub state: State,
    /// Does the face take part in matching? A rule face always does. A face of a script does after `document.fonts.add()`.
    pub member: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FontSet {
    faces: Vec<WebFace>,
    /// The face numbers of a family, by its lowercase name, in the order of the sheets.
    by_family: HashMap<Box<str>, Vec<u16>>,
    shapes: Box<[Shapes]>,
    /// Goes up when a face loads or fails, and when a script face joins or leaves the matching or changes its descriptors.
    pub version: u32,
    /// The faces `0..rules` are the faces of the rules. The ones after them were made by a script (`push_script`).
    rules: u16,
}

/// A line of `@font-feature-values`: the numbers of the shapes that a name stands for, for some families.
#[derive(Clone, Debug, PartialEq)]
pub struct Shapes {
    /// In lowercase.
    families: Box<[Box<str>]>,
    /// `styleset`, `swash` and so on.
    kind: Box<str>,
    name: Box<str>,
    numbers: Box<[u32]>,
}

/// The lines of an `@font-feature-values` rule. A line with a value that is not good is left out.
pub(crate) fn shapes(prelude: &str, kinds: &[Rule<'_>]) -> Vec<Shapes> {
    let families: Option<Box<[Box<str>]>> = families::list(tokenize(prelude)).map(|l| l.iter().map(|n| n.text.to_ascii_lowercase().into()).collect());
    let (Some(families), mut out) = (families, Vec::new()) else { return Vec::new() };
    for kind in kinds {
        let Rule::At(AtRule { name: kind, body: AtBody::Declarations(ds), .. }) = kind else { continue };
        for d in ds {
            let numbers: Result<Box<[u32]>, _> = d.value.split_ascii_whitespace().map(str::parse).collect();
            if let Ok(numbers) = numbers {
                out.push(Shapes { families: families.clone(), kind: (&**kind).into(), name: (&*d.name).into(), numbers });
            }
        }
    }
    out
}

/// The most faces a set holds. A page with more has the first ones.
pub const MAX_FACES: usize = 4096;

fn slope(s: Style) -> (f32, f32) {
    match s {
        Style::Normal => (0.0, 0.0),
        Style::Italic => (14.0, 14.0),
        Style::Oblique(lo, hi) => (lo.min(hi), lo.max(hi)),
    }
}

/// The part of a distance that tells which kind of candidate it is. A kind with a smaller number is better.
const KIND: f32 = 1.0e6;

/// Distance of the range `(lo, hi)` from the wish `r`, with the order of the standard: smaller is better.
fn side(lo: f32, hi: f32, r: f32, lesser_first: bool) -> f32 {
    if lo <= r && r <= hi {
        0.0
    } else if hi < r {
        (r - hi) + if lesser_first { 0.0 } else { KIND }
    } else {
        (lo - r) + if lesser_first { KIND } else { 0.0 }
    }
}

fn stretch_distance(r: (f32, f32), want: f32) -> f32 {
    side(r.0, r.1, want, want <= 100.0)
}

fn style_distance(s: Style, want: Style) -> f32 {
    let (lo, hi) = slope(s);
    let w = slope(want).0;
    // From 14 degrees up the greater slopes come first. The standard says 11, Chrome 159 says 14 (ran at 13.5 and 14).
    side(lo, hi, w, w < 14.0)
}

fn weight_distance(r: (f32, f32), want: f32) -> f32 {
    let (lo, hi) = (r.0.min(r.1), r.0.max(r.1));
    if lo <= want && want <= hi {
        0.0
    } else if want < 400.0 {
        side(lo, hi, want, true)
    } else if want > 500.0 {
        side(lo, hi, want, false)
    } else if lo > want {
        // From 400 to 500: the weights up to 500 first, then the lesser ones, then the heavier than 500.
        if lo <= 500.0 { lo - want } else { 2.0 * KIND + (lo - want) }
    } else {
        KIND + (want - hi)
    }
}

impl FontSet {
    /// The set of the faces of a rule set. The names are matched without regard to case.
    pub fn new(faces: &[FontFace]) -> FontSet {
        let mut set = FontSet::default();
        for f in faces.iter().take(MAX_FACES) {
            set.by_family.entry(f.family.to_ascii_lowercase().into()).or_default().push(set.faces.len() as u16);
            // Two rule sets number their sheets differently: the same rule is the same face in both.
            set.faces.push(WebFace { face: FontFace { sheet: 0, ..f.clone() }, state: State::Unloaded, member: true });
        }
        set.rules = set.faces.len() as u16;
        set
    }

    pub fn name_shapes(&mut self, shapes: &[Shapes]) {
        self.shapes = shapes.into();
    }

    pub fn shapes(&self) -> &[Shapes] {
        &self.shapes
    }

    /// The font features of a value of `font-variant-alternates` for a family: `styleset(a)` with `a: 2` gives `ss02`.
    pub fn features_of(&self, alternates: &str, family: &str) -> Vec<([u8; 4], u32)> {
        let mut out = Vec::new();
        for item in alternates.split(')') {
            let (words, names) = item.split_once('(').unwrap_or((item, ""));
            let kind = words.split_ascii_whitespace().next_back().unwrap_or("");
            if words.split_ascii_whitespace().any(|w| w.eq_ignore_ascii_case("historical-forms")) {
                out.push((*b"hist", 1));
            }
            for name in names.split(',') {
                // The parser gives the names of declarations in lowercase, so case does not count here.
                let line = self.shapes.iter().rev().find(|s| s.kind.eq_ignore_ascii_case(kind) && s.name.eq_ignore_ascii_case(name.trim()) && s.families.iter().any(|f| f.eq_ignore_ascii_case(family)));
                let Some(numbers) = line.map(|l| &*l.numbers) else { continue };
                let pair = |a: u8, b: u8, n: u32| [a, b, b'0' + (n / 10) as u8, b'0' + (n % 10) as u8];
                match (&*kind.to_ascii_lowercase(), numbers) {
                    ("styleset", l) => out.extend(l.iter().filter(|n| (1..=20).contains(*n)).map(|&n| (pair(b's', b's', n), 1))),
                    ("character-variant", &[n, ref v @ ..]) if (1..=99).contains(&n) && v.len() < 2 => out.push((pair(b'c', b'v', n), v.first().copied().unwrap_or(1))),
                    ("stylistic", &[n]) => out.push((*b"salt", n)),
                    ("swash", &[n]) => out.extend([(*b"swsh", n), (*b"cswh", n)]),
                    ("ornaments", &[n]) => out.push((*b"ornm", n)),
                    ("annotation", &[n]) => out.push((*b"nalt", n)),
                    _ => {}
                }
            }
        }
        out
    }

    /// How many faces come from rules. They are the first ones.
    pub fn rules(&self) -> usize {
        self.rules as usize
    }

    /// Add a face that a script made. It is not a member yet, so no text uses it (`set_member`). Gives its number, or `None` when the set is full.
    pub fn push_script(&mut self, face: FontFace, state: State) -> Option<u16> {
        if self.faces.len() >= MAX_FACES {
            return None;
        }
        self.faces.push(WebFace { face, state, member: false });
        Some(self.faces.len() as u16 - 1)
    }

    /// Let the face of a script take part in matching, or not. A member goes to the end of the order of its family. A rule face stays a member.
    pub fn set_member(&mut self, i: u16, member: bool) {
        let Some(f) = self.faces.get_mut(i as usize).filter(|f| f.member != member && i >= self.rules) else { return };
        f.member = member;
        let list = self.by_family.entry(f.face.family.to_ascii_lowercase().into()).or_default();
        if member {
            list.push(i);
        } else {
            list.retain(|&j| j != i);
        }
        self.version = self.version.wrapping_add(1);
    }

    /// Change the descriptors of a face of a script.
    pub fn replace(&mut self, i: u16, face: FontFace) {
        if i < self.rules || self.faces.get(i as usize).is_none() {
            return;
        }
        let member = self.faces[i as usize].member;
        self.set_member(i, false);
        self.faces[i as usize].face = face;
        self.set_member(i, member);
    }

    /// The faces of the best candidate of each family of `names` that hold a letter of `text` (a space for no text): what `check()` and
    /// `load()` of `document.fonts` work on. A generic family has none.
    pub fn matching(&self, names: &[Name], req: &Request, text: &str) -> Vec<u16> {
        let text = if text.is_empty() { " " } else { text };
        let mut out = Vec::new();
        for n in names.iter().filter(|n| !n.generic) {
            for i in self.group(&n.text, req) {
                if text.chars().any(|c| covers(&self.faces[i as usize].face, c)) && !out.contains(&i) {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Does the set hold no face? Layout asks first, and a page with no `@font-face` does no lookup.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn face(&self, i: u16) -> Option<&WebFace> {
        self.faces.get(i as usize)
    }

    pub fn faces(&self) -> &[WebFace] {
        &self.faces
    }

    /// Change the state of a face. `version` goes up when the face ends (loaded or failed).
    pub fn set_state(&mut self, i: u16, state: State) {
        if let Some(f) = self.faces.get_mut(i as usize) {
            if state.ended() && !f.state.ended() {
                self.version = self.version.wrapping_add(1);
            }
            f.state = state;
        }
    }

    /// The segmented face for `family`: the faces of the best candidate, in the order of the sheets. Empty when the family has no face.
    pub fn group(&self, family: &str, req: &Request) -> Vec<u16> {
        let Some(all) = self.by_family.get(&*family.to_ascii_lowercase()) else { return Vec::new() };
        // The candidates: the first face of each distinct (stretch, style, weight).
        let key = |i: u16| {
            let f = &self.faces[i as usize].face;
            (f.stretch, slope(f.style), f.weight)
        };
        let mut cands: Vec<u16> = Vec::new();
        for &i in all {
            if !cands.iter().any(|&c| key(c) == key(i)) {
                cands.push(i);
            }
        }
        for step in 0..3 {
            let dist = |i: u16| {
                let f = &self.faces[i as usize].face;
                match step {
                    0 => stretch_distance(f.stretch, req.stretch),
                    1 => style_distance(f.style, req.style),
                    _ => weight_distance(f.weight, req.weight),
                }
            };
            // The last candidate with the least distance: a later rule wins a tie.
            let best = cands.iter().map(|&i| dist(i)).fold(f32::INFINITY, f32::min);
            cands.retain(|&i| dist(i) == best);
            if cands.len() > 1 && step == 2 {
                let last = *cands.last().unwrap_or(&0);
                cands = vec![last];
            }
        }
        // The stretch and the style steps keep every candidate with the best distance. The weight step ends with one.
        let Some(&win) = cands.last() else { return Vec::new() };
        all.iter().copied().filter(|&i| key(i) == key(win)).collect()
    }

    /// The face that draws `ch` for a family list: the first family that has a face with `ch` in its range, in the order of the list. `None`
    /// when no web face has it, or a generic family comes first: the built-in face of the generic family draws it then.
    pub fn face_for(&self, names: &[Name], req: &Request, ch: char) -> Option<u16> {
        for n in names {
            if n.generic {
                return None;
            }
            let g = self.group(&n.text, req);
            // The last face of the sheets that holds the character.
            if let Some(&i) = g.iter().rev().find(|&&i| covers(&self.faces[i as usize].face, ch)) {
                return Some(i);
            }
        }
        None
    }
}

/// Does a range of `unicode-range` of the face hold `ch`?
pub fn covers(f: &FontFace, ch: char) -> bool {
    let c = ch as u32;
    f.ranges.iter().any(|&(lo, hi)| lo <= c && c <= hi)
}

/// The family list and the request of the `font` shorthand that `document.fonts.check()` and `load()` take (`12px "A B", serif`). `None`
/// when it is not good: the caller throws a `SyntaxError`. Only the words of the `font` property count: no `font-stretch` word.
pub fn query(font: &str) -> Option<(Request, Box<[Name]>)> {
    use crate::values::{parse_declaration, Keyword, Property, Side, Value};
    let mut out = Vec::new();
    if !parse_declaration("font", font.trim(), false, &mut Side::default(), &mut out) {
        return None;
    }
    let get = |p: Property| out.iter().find(|d| d.property == p).map(|d| d.value);
    let weight = match get(Property::FontWeight) {
        Some(Value::Number(w)) => w,
        _ => 400.0,
    };
    let style = match get(Property::FontStyle) {
        Some(Value::Keyword(Keyword::Italic)) => Style::Italic,
        Some(Value::Keyword(Keyword::Oblique)) => Style::Oblique(14.0, 14.0),
        _ => Style::Normal,
    };
    let names = crate::families::names(get(Property::FontFamily)?)?;
    Some((Request { weight, style, stretch: 100.0 }, names))
}
