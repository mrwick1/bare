//! Counters (CSS Lists 3): the walk that gives each counter its value, and the text of a number in a counter style (CSS Counter Styles 3).
//!
//! `generated::sync` runs the walk before a layout, and only when the text of a box asks for a counter. It costs one step for each element.

use std::borrow::Cow;
use std::collections::HashMap;

use bare_html::dom::{Document, NodeId};

use crate::cascade::{ComputedStyle, Styles};
use crate::grid::Grid;
use crate::rare::{Atom, groups};
use crate::values::{Keyword, Property, Value};

/// The letters of the styles that count as `a`, `b`, .. `z`, `aa`.
fn letters(n: i64, set: &[char]) -> Option<String> {
    let k = set.len() as i64;
    let (mut n, mut out) = (n, Vec::new());
    while n > 0 {
        n -= 1;
        out.push(set[(n % k) as usize]);
        n /= k;
    }
    (!out.is_empty()).then(|| out.into_iter().rev().collect())
}

/// The styles that add up signs, from the largest.
fn additive(mut n: i64, max: i64, set: &[(i64, &str)]) -> Option<String> {
    if n < 1 || n > max {
        return None;
    }
    let mut out = String::new();
    for &(v, s) in set {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    Some(out)
}

const ROMAN: &[(i64, &str)] = &[(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];

/// The styles with ten digits, by their zero.
const DIGITS: &[(&str, char)] = &[
    ("arabic-indic", '\u{660}'),
    ("persian", '\u{6f0}'),
    ("devanagari", '\u{966}'),
    ("bengali", '\u{9e6}'),
    ("gurmukhi", '\u{a66}'),
    ("gujarati", '\u{ae6}'),
    ("oriya", '\u{b66}'),
    ("tamil", '\u{be6}'),
    ("telugu", '\u{c66}'),
    ("kannada", '\u{ce6}'),
    ("malayalam", '\u{d66}'),
    ("thai", '\u{e50}'),
    ("lao", '\u{ed0}'),
    ("tibetan", '\u{f20}'),
    ("myanmar", '\u{1040}'),
    ("khmer", '\u{17e0}'),
    ("cambodian", '\u{17e0}'),
    ("mongolian", '\u{1810}'),
];

/// Armenian and Georgian numbers: nine signs for each power of ten, from 1.
fn powers(n: i64, max: i64, set: &str) -> Option<String> {
    if n < 1 || n > max {
        return None;
    }
    let set: Vec<char> = set.chars().collect();
    let mut out = Vec::new();
    let (mut n, mut at) = (n, 0);
    while n > 0 {
        if n % 10 > 0 {
            out.push(*set.get(at + (n % 10) as usize - 1)?);
        }
        n /= 10;
        at += 9;
    }
    Some(out.into_iter().rev().collect())
}

/// The text of `n` in the style `name`, with no `. ` after it. A name that is not known counts in decimal.
pub fn format(name: &str, n: i32) -> String {
    let v = i64::from(n);
    let range = |a: char, b: char| (a..=b).collect::<Vec<_>>();
    let text = match name {
        "none" => Some(String::new()),
        "disc" => Some("\u{2022}".into()),
        "circle" => Some("\u{25e6}".into()),
        "square" => Some("\u{25aa}".into()),
        "disclosure-open" => Some("\u{25be}".into()),
        "disclosure-closed" => Some("\u{25b8}".into()),
        "decimal-leading-zero" => Some(if n < 0 { format!("-{:02}", -v) } else { format!("{v:02}") }),
        "lower-alpha" | "lower-latin" => letters(v, &range('a', 'z')),
        "upper-alpha" | "upper-latin" => letters(v, &range('A', 'Z')),
        "lower-greek" => letters(v, &range('\u{3b1}', '\u{3c9}').into_iter().filter(|&c| c != '\u{3c2}').collect::<Vec<_>>()),
        "lower-roman" => additive(v, 3999, ROMAN),
        "upper-roman" => additive(v, 3999, ROMAN).map(|t| t.to_uppercase()),
        "armenian" | "upper-armenian" => powers(v, 9999, "ԱԲԳԴԵԶԷԸԹԺԻԼԽԾԿՀՁՂՃՄՅՆՇՈՉՊՋՌՍՎՏՐՑՒՓՔ"),
        "lower-armenian" => powers(v, 9999, "աբգդեզէըթժիլխծկհձղճմյնշոչպջռսվտրցւփք"),
        "georgian" => powers(v, 9999, "აბგდევზჱთიკლმნჲოპჟრსტჳფქღყშჩცძწჭხჴჯ"),
        "hebrew" => hebrew(v),
        _ => DIGITS.iter().find(|d| d.0 == name).map(|&(_, zero)| v.to_string().chars().map(|c| c.to_digit(10).and_then(|d| char::from_u32(zero as u32 + d)).unwrap_or(c)).collect()),
    };
    text.unwrap_or_else(|| v.to_string())
}

fn hebrew(n: i64) -> Option<String> {
    // 15 and 16 are 9 + 6 and 9 + 7.
    const SET: &[(i64, &str)] = &[(400, "ת"), (300, "ש"), (200, "ר"), (100, "ק"), (90, "צ"), (80, "פ"), (70, "ע"), (60, "ס"), (50, "נ"), (40, "מ"), (30, "ל"), (20, "כ"), (16, "טז"), (15, "טו"), (10, "י"), (9, "ט"), (8, "ח"), (7, "ז"), (6, "ו"), (5, "ה"), (4, "ד"), (3, "ג"), (2, "ב"), (1, "א")];
    additive(n, 999, SET)
}

/// The name of the counter style of `list-style-type`, or the text itself of a string (`Err`).
pub fn style_name(styles: &Styles, v: Value) -> Result<Cow<'_, str>, &str> {
    match v {
        Value::Keyword(k) => Ok(k.name().into()),
        Value::Grid(g) => match styles.grid(g) {
            Grid::Rare(r) => match &r.0[..] {
                [Atom::Str(s)] => Err(s),
                [a] => Ok(a.word().to_ascii_lowercase().into()),
                _ => Ok("decimal".into()),
            },
            _ => Ok("decimal".into()),
        },
        _ => Ok("decimal".into()),
    }
}

/// The counters that are in scope during the walk: for each name, the values from the outer one to the inner one, each with the depth of its element.
#[derive(Default)]
pub(crate) struct Scopes {
    all: HashMap<Box<str>, Vec<(u32, i32)>>,
    /// The names that got a counter, with its depth, in order.
    made: Vec<(u32, Box<str>)>,
}

impl Scopes {
    fn make(&mut self, name: &str, depth: u32, v: i32) {
        let list = self.all.entry(name.into()).or_default();
        // A counter of a sibling before it ends here.
        if let Some(last) = list.last_mut().filter(|l| l.0 == depth) {
            last.1 = v;
            return;
        }
        list.push((depth, v));
        self.made.push((depth, name.into()));
    }

    fn change(&mut self, name: &str, depth: u32, f: impl Fn(i32) -> i32) {
        if !self.all.get(name).is_some_and(|l| !l.is_empty()) {
            self.make(name, depth, 0);
        }
        let last = self.all.get_mut(name).and_then(|l| l.last_mut()).expect("it was made");
        last.1 = f(last.1);
    }

    /// The counters of the elements at `depth` and deeper end.
    fn leave(&mut self, depth: u32) {
        while self.made.last().is_some_and(|m| m.0 >= depth) {
            let (_, name) = self.made.pop().expect("there is one");
            if let Some(l) = self.all.get_mut(&name) {
                l.pop();
            }
        }
    }

    /// The values of a counter, the outer one first.
    pub(crate) fn values(&self, name: &str) -> Vec<i32> {
        match self.all.get(name) {
            Some(l) if !l.is_empty() => l.iter().map(|v| v.1).collect(),
            _ => vec![0],
        }
    }

    /// `counter-reset`, `counter-increment` and `counter-set` of a style.
    pub(crate) fn apply(&mut self, styles: &Styles, style: &ComputedStyle, depth: u32, item: Option<i32>) {
        let mut counted = false;
        if style.has(groups::COUNT) {
            let set = style.pictures();
            for (p, start) in [(Property::CounterReset, 0), (Property::CounterIncrement, 1), (Property::CounterSet, 0)] {
                let Some(Value::Grid(g)) = set.find(p) else { continue };
                let Grid::Rare(r) = styles.grid(g) else { continue };
                for (i, a) in r.0.iter().enumerate() {
                    let Atom::Word(w) = a else { continue };
                    let v = match r.0.get(i + 1) {
                        Some(Atom::Num(n)) => *n as i32,
                        _ => start,
                    };
                    match p {
                        Property::CounterReset => self.make(w, depth, v),
                        Property::CounterIncrement => {
                            counted |= &**w == "list-item";
                            self.change(w, depth, |x| x.saturating_add(v));
                        }
                        _ => self.change(w, depth, |_| v),
                    }
                }
            }
        }
        if style.get(Property::Display) == Value::Keyword(Keyword::ListItem) {
            match item {
                Some(v) => self.change("list-item", depth, |_| v),
                None if !counted => self.change("list-item", depth, |x| x.saturating_add(1)),
                None => {}
            }
        }
    }
}

/// Walk the elements in tree order. `f` gets each `::before` and `::after` box that is in `styles`, with the counters at its place.
pub(crate) fn walk(doc: &Document, styles: &Styles, f: &mut dyn FnMut(NodeId, u8, &Scopes)) {
    let number = |n: NodeId, name: &str| doc.find_atom(name).and_then(|a| doc.attr(n, a)).and_then(|v| v.trim().parse::<i32>().ok());
    let is = |n: NodeId, names: &[&str]| matches!(doc.data(n), bare_html::dom::NodeData::Element { name, .. } if names.contains(&doc.atom_str(*name)));
    let mut scopes = Scopes::default();
    enum Step {
        Enter(NodeId, u32),
        Leave(NodeId, u32),
    }
    let mut stack = vec![Step::Enter(doc.root(), 0)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(n, depth) => {
                if n != doc.root() {
                    let Some(style) = styles.style(n) else { continue };
                    if style.get(Property::Display) == Value::Keyword(Keyword::None) {
                        continue;
                    }
                    if is(n, &["ol", "ul", "menu", "dir"]) {
                        scopes.make("list-item", depth, number(n, "start").filter(|_| is(n, &["ol"])).map_or(0, |v| v.saturating_sub(1)));
                    }
                    scopes.apply(styles, style, depth, number(n, "value").filter(|_| is(n, &["li"])));
                    if let Some(s) = styles.generated(n, crate::selector::BEFORE) {
                        scopes.apply(styles, s, depth + 1, None);
                        f(n, crate::selector::BEFORE, &scopes);
                    }
                }
                stack.push(Step::Leave(n, depth));
                // The pseudo nodes of the last layout can be in the flat tree: they are taken from the styles.
                let from = stack.len();
                stack.extend(doc.flat_children(n).filter(|&c| matches!(doc.data(c), bare_html::dom::NodeData::Element { .. }) && doc.pseudo_host(c).is_none()).map(|c| Step::Enter(c, depth + 1)));
                stack[from..].reverse();
            }
            Step::Leave(n, depth) => {
                if let Some(s) = styles.generated(n, crate::selector::AFTER) {
                    scopes.apply(styles, s, depth + 1, None);
                    f(n, crate::selector::AFTER, &scopes);
                }
                scopes.leave(depth + 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn numbers_in_the_counter_styles() {
        for (name, n, want) in [
            ("decimal", 12, "12"),
            ("decimal-leading-zero", 5, "05"),
            ("decimal-leading-zero", -5, "-05"),
            ("lower-roman", 1994, "mcmxciv"),
            ("upper-roman", 4, "IV"),
            ("upper-roman", 0, "0"),
            ("lower-alpha", 1, "a"),
            ("lower-alpha", 27, "aa"),
            ("upper-latin", 52, "AZ"),
            ("lower-greek", 24, "ω"),
            ("devanagari", 10, "१०"),
            ("hebrew", 15, "טו"),
            ("georgian", 11, "ია"),
            ("no-such-style", 3, "3"),
            ("none", 3, ""),
        ] {
            assert_eq!(format(name, n), want, "{name} {n}");
        }
    }
}
