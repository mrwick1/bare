//! `@container` (CSS Conditional 5): rules that apply when a box around the element has a size.
//!
//! Layout comes after the styles, so the sizes come from the layout before: `Document::set_containers` keeps them, and marks the
//! containers whose size moved (`Mark::Container`). The host styles what is inside those again and lays out again, until no size moves.
//! A condition is a test in the last compound of the selector (`Simple::Container`), so the index, the cache of styles and the restyle work as
//! for any rule. A page with no `container-type` never gets here.

use crate::tokenizer::{Token, tokenize};
use crate::values::Length;
use bare_html::dom::{ContainerBox, Document, NodeId};
use std::cmp::Ordering;

#[derive(Debug, PartialEq)]
pub struct Query {
    name: Option<Box<str>>,
    cond: Cond,
    /// The container must have a size on these sides: 1 for the width, 2 for the height.
    axes: u8,
}

#[derive(Debug, PartialEq)]
enum Cond {
    /// Something that we do not know: neither true nor false.
    Unknown,
    Not(Box<Cond>),
    All(Vec<Cond>),
    Any(Vec<Cond>),
    Test(Side, Op, Value),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Side {
    Width,
    Height,
    Ratio,
    /// `orientation: landscape` is `Value::Number(1)`, `portrait` is 0.
    Landscape,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Less,
    Most,
    Is,
    Least,
    More,
    /// `(width)`: not zero.
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    Length(Length),
    Number(f32),
}

impl Op {
    fn holds(self, o: Ordering) -> bool {
        match self {
            Op::Less => o.is_lt(),
            Op::Most => o.is_le(),
            Op::Is => o.is_eq(),
            Op::Least => o.is_ge(),
            Op::More => o.is_gt(),
            Op::Any => !o.is_eq(),
        }
    }

    /// `400px < width` is `width > 400px`.
    fn turned(self) -> Op {
        match self {
            Op::Less => Op::More,
            Op::Most => Op::Least,
            Op::Least => Op::Most,
            Op::More => Op::Less,
            o => o,
        }
    }
}

impl Cond {
    fn eval(&self, b: &ContainerBox) -> Option<bool> {
        match self {
            Cond::Unknown => None,
            Cond::Not(c) => c.eval(b).map(|x| !x),
            Cond::All(l) => l.iter().try_fold(Some(true), |a, c| match c.eval(b) {
                Some(false) => Err(()),
                x => Ok(a.and(x)),
            }).unwrap_or(Some(false)),
            Cond::Any(l) => l.iter().try_fold(Some(false), |a, c| match c.eval(b) {
                Some(true) => Err(()),
                x => Ok(a.and(x)),
            }).unwrap_or(Some(true)),
            Cond::Test(side, op, value) => {
                let have = match side {
                    Side::Width => b.w,
                    Side::Height => b.h,
                    Side::Ratio => b.w / b.h,
                    Side::Landscape => f32::from(b.w > b.h),
                };
                let want = match value {
                    Value::Number(n) => *n,
                    Value::Length(Length::Px(x)) => *x,
                    Value::Length(Length::Em(x)) => x * b.em,
                    // Not the font of the container: half an `em`.
                    Value::Length(Length::Ex(x) | Length::Ch(x)) => x * b.em * 0.5,
                    Value::Length(Length::Lh(x)) => x * b.em * 1.2,
                    Value::Length(Length::Rem(x)) => x * b.rem,
                    Value::Length(_) => return None,
                };
                have.partial_cmp(&want).map(|o| op.holds(o))
            }
        }
    }

    fn axes(&self) -> u8 {
        match self {
            Cond::Unknown => 0,
            Cond::Not(c) => c.axes(),
            Cond::All(l) | Cond::Any(l) => l.iter().fold(0, |a, c| a | c.axes()),
            Cond::Test(Side::Width, ..) => 1,
            Cond::Test(..) => 3,
        }
    }
}

impl Query {
    /// Read `name? (condition)`. `None` for a prelude that is not valid: its rules never apply.
    pub fn parse(prelude: &str) -> Option<Query> {
        let mut tokens: Vec<Token> = tokenize(prelude).filter(|t| *t != Token::Whitespace).collect();
        let name = match tokens.first() {
            Some(Token::Ident(n)) if !n.eq_ignore_ascii_case("not") => Some(Box::from(&**n)),
            _ => None,
        };
        if name.is_some() {
            tokens.remove(0);
        }
        let mut p = Parser { tokens: &tokens, at: 0, depth: 0 };
        let cond = p.condition()?;
        let axes = cond.axes();
        (p.at == tokens.len()).then_some(Query { name, cond, axes })
    }

    /// Is it true for the nearest container of `el` that has the name and the sides?
    pub fn matches(&self, doc: &Document, el: NodeId) -> bool {
        if self.axes == 0 || !doc.has_containers() {
            return false;
        }
        let mut up = doc.style_parent(el);
        while let Some(n) = up {
            if let Some(b) = doc.container(n)
                && b.axes & self.axes == self.axes
                && self.name.as_ref().is_none_or(|n| b.names.contains(n))
            {
                return self.cond.eval(b) == Some(true);
            }
            up = doc.style_parent(n);
        }
        false
    }
}

/// The sizes that `cqw` and `cqh` mean for `el`: the nearest container for each side, and the window with none.
pub fn units(doc: &Document, el: NodeId, window: (f32, f32)) -> (f32, f32) {
    let (mut w, mut h) = (None, None);
    let mut up = doc.style_parent(el);
    while let Some(n) = up
        && (w.is_none() || h.is_none())
    {
        if let Some(b) = doc.container(n) {
            w = w.or((b.axes & 1 != 0).then_some(b.w));
            h = h.or((b.axes & 2 != 0).then_some(b.h));
        }
        up = doc.style_parent(n);
    }
    (w.unwrap_or(window.0), h.unwrap_or(window.1))
}

struct Parser<'t, 'a> {
    tokens: &'t [Token<'a>],
    at: usize,
    depth: usize,
}

impl Parser<'_, '_> {
    fn word(&self, w: &str) -> bool {
        matches!(self.tokens.get(self.at), Some(Token::Ident(i)) if i.eq_ignore_ascii_case(w))
    }

    fn condition(&mut self) -> Option<Cond> {
        if self.word("not") {
            self.at += 1;
            return Some(Cond::Not(Box::new(self.term()?)));
        }
        let first = self.term()?;
        for (w, make) in [("and", Cond::All as fn(Vec<Cond>) -> Cond), ("or", Cond::Any)] {
            if self.word(w) {
                let mut list = vec![first];
                while self.word(w) {
                    self.at += 1;
                    list.push(self.term()?);
                }
                return Some(make(list));
            }
        }
        Some(first)
    }

    /// The place of the `)` that closes the one before `from`.
    fn close(&self, from: usize) -> Option<usize> {
        let mut open = 1;
        for (i, t) in self.tokens.iter().enumerate().skip(from) {
            match t {
                Token::OpenParen | Token::Function(_) => open += 1,
                Token::CloseParen => open -= 1,
                _ => {}
            }
            if open == 0 {
                return Some(i);
            }
        }
        None
    }

    fn term(&mut self) -> Option<Cond> {
        let function = matches!(self.tokens.get(self.at)?, Token::Function(_));
        if !function && self.tokens[self.at] != Token::OpenParen {
            return None;
        }
        let end = self.close(self.at + 1)?;
        let from = std::mem::replace(&mut self.at, end + 1) + 1;
        // `style(...)` and the like. Deep groups are not read: this keeps `((((...` from filling the stack.
        if function || self.depth > 32 {
            return Some(Cond::Unknown);
        }
        let inner = &self.tokens[from..end];
        if matches!(inner.first(), Some(Token::OpenParen | Token::Function(_))) || matches!(inner.first(), Some(Token::Ident(w)) if w.eq_ignore_ascii_case("not")) {
            let mut p = Parser { tokens: inner, at: 0, depth: self.depth + 1 };
            let c = p.condition()?;
            return (p.at == inner.len()).then_some(c);
        }
        Some(feature(inner).unwrap_or(Cond::Unknown))
    }
}

fn side(t: &Token) -> Option<(Side, Op)> {
    let Token::Ident(name) = t else { return None };
    let name = name.to_ascii_lowercase();
    let (name, op) = if let Some(n) = name.strip_prefix("min-") { (n, Op::Least) } else if let Some(n) = name.strip_prefix("max-") { (n, Op::Most) } else { (&*name, Op::Is) };
    Some((
        match name {
            "width" | "inline-size" => Side::Width,
            "height" | "block-size" => Side::Height,
            "aspect-ratio" => Side::Ratio,
            "orientation" if op == Op::Is => Side::Landscape,
            _ => return None,
        },
        op,
    ))
}

fn value(tokens: &[Token], side: Side) -> Option<Value> {
    Some(match (tokens, side) {
        ([Token::Dimension { value, unit, .. }], Side::Width | Side::Height) => Value::Length(crate::values::length(*value, unit)?),
        ([Token::Number { value: 0.0, .. }], Side::Width | Side::Height) => Value::Number(0.0),
        ([Token::Number { value, .. }], Side::Ratio) => Value::Number(*value),
        ([Token::Number { value: a, .. }, Token::Delim('/'), Token::Number { value: b, .. }], Side::Ratio) => Value::Number(a / b),
        ([Token::Ident(w)], Side::Landscape) if w.eq_ignore_ascii_case("landscape") => Value::Number(1.0),
        ([Token::Ident(w)], Side::Landscape) if w.eq_ignore_ascii_case("portrait") => Value::Number(0.0),
        _ => return None,
    })
}

/// `min-width: 400px`, `width > 400px`, `400px <= width < 700px`, `width`.
fn feature(tokens: &[Token]) -> Option<Cond> {
    if let [name] = tokens {
        let (s, op) = side(name)?;
        return (op == Op::Is).then_some(Cond::Test(s, Op::Any, Value::Number(0.0)));
    }
    if let [name, Token::Colon, rest @ ..] = tokens {
        let (s, op) = side(name)?;
        return Some(Cond::Test(s, op, value(rest, s)?));
    }
    // The comparisons: the place, the operator and its length in tokens.
    let mut ops = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let equal = tokens.get(i + 1) == Some(&Token::Delim('='));
        let op = match tokens[i] {
            Token::Delim('<') => if equal { Op::Most } else { Op::Less },
            Token::Delim('>') => if equal { Op::Least } else { Op::More },
            Token::Delim('=') => Op::Is,
            _ => {
                i += 1;
                continue;
            }
        };
        let len = if equal && op != Op::Is { 2 } else { 1 };
        ops.push((i, op, len));
        i += len;
    }
    let plain = |t: &[Token]| if let [name] = t { side(name).filter(|s| s.1 == Op::Is).map(|s| s.0) } else { None };
    match ops[..] {
        [(at, op, len)] => {
            let (a, b) = (&tokens[..at], &tokens[at + len..]);
            match plain(a) {
                Some(s) => Some(Cond::Test(s, op, value(b, s)?)),
                None => {
                    let s = plain(b)?;
                    Some(Cond::Test(s, op.turned(), value(a, s)?))
                }
            }
        }
        [(at, one, l1), (to, two, l2)] => {
            let s = plain(&tokens[at + l1..to])?;
            Some(Cond::All(vec![Cond::Test(s, one.turned(), value(&tokens[..at], s)?), Cond::Test(s, two, value(&tokens[to + l2..], s)?)]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(text: &str, w: f32, h: f32) -> Option<bool> {
        let q = Query::parse(text).unwrap_or_else(|| panic!("{text}"));
        q.cond.eval(&ContainerBox { w, h, axes: 3, em: 20.0, rem: 16.0, names: Box::default() })
    }

    #[test]
    fn conditions() {
        for (text, wide, narrow) in [
            ("(min-width: 400px)", true, false),
            ("(max-width: 400px)", false, true),
            ("card (width > 400px)", true, false),
            ("(400px <= width < 700px)", true, false),
            ("(inline-size >= 25em)", true, false),
            ("(width > 25rem)", true, false),
            ("not (min-width: 400px)", false, true),
            ("(min-width: 400px) and (max-width: 700px)", true, false),
            ("(max-width: 10px) or (height = 100px)", true, true),
            ("((min-width: 400px) or (min-height: 1000px))", true, false),
            ("(orientation: landscape)", true, false),
            ("(aspect-ratio > 2/1)", true, false),
            ("(width)", true, true),
        ] {
            assert_eq!((eval(text, 500.0, 100.0), eval(text, 90.0, 100.0)), (Some(wide), Some(narrow)), "{text}");
        }
        for text in ["style(--a: b)", "(color: red)", "not (hover)", "(min-width: 4)"] {
            assert_eq!(eval(text, 500.0, 100.0), None, "{text}");
        }
        assert_eq!(eval("(min-width: 1px) or (hover)", 500.0, 1.0), Some(true));
        for bad in ["", "card", "(width > 1px", "(width > 1px) and", "(width > 1px) or (width > 1px) and (width > 2px)"] {
            assert!(Query::parse(bad).is_none(), "{bad}");
        }
    }
}
