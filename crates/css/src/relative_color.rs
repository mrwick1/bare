//! Color functions with math or with an origin color: `rgb(0 0 0 / calc(1 / 4))`, `oklch(from var(--c) calc(l - .1) c h / 50%)`
//! (CSS Color 5, "Relative colors"). `modern_color.rs` reads the origin color and gives the tokens of the rest.
//!
//! Gap: `none` is 0, so it does not take the value of the other color in a mix.

use crate::tokenizer::Token;
use color::{ColorSpaceTag as Space, DynamicColor};

/// The channels of a color function. Each one is worked out when the origin color is known.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Channels {
    space: Space,
    /// What the channels of the function are times to get the ones of `space`: 1/255 for `rgb()`.
    scale: f32,
    /// The last one is the alpha.
    values: [Option<Ex>; 4],
}

#[derive(Debug, Clone, PartialEq)]
enum Ex {
    Num(f32),
    /// A percent: of the full range of the channel, or a plain percent in a sum.
    Percent(f32),
    /// A channel of the origin color, 0 to 3.
    Channel(usize),
    Op(char, Box<[Ex; 2]>),
    /// `min()`, `max()`, `clamp()`.
    Pick(Pick, Vec<Ex>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Pick {
    Min,
    Max,
    Clamp,
}

const DEEP: u32 = 32;

/// The space, the scale, the names of the channels, and what 100% is of each.
type Kind = (Space, f32, [&'static str; 3], [f32; 3]);

fn kind(name: &str) -> Option<Kind> {
    Some(match name {
        "rgb" | "rgba" => (Space::Srgb, 1.0 / 255.0, ["r", "g", "b"], [255.0; 3]),
        "hsl" | "hsla" => (Space::Hsl, 1.0, ["h", "s", "l"], [f32::NAN, 100.0, 100.0]),
        "hwb" => (Space::Hwb, 1.0, ["h", "w", "b"], [f32::NAN, 100.0, 100.0]),
        "lab" => (Space::Lab, 1.0, ["l", "a", "b"], [100.0, 125.0, 125.0]),
        "lch" => (Space::Lch, 1.0, ["l", "c", "h"], [100.0, 150.0, f32::NAN]),
        "oklab" => (Space::Oklab, 1.0, ["l", "a", "b"], [1.0, 0.4, 0.4]),
        "oklch" => (Space::Oklch, 1.0, ["l", "c", "h"], [1.0, 0.4, f32::NAN]),
        _ => return None,
    })
}

/// Read the tokens of the function `name` after its origin color (`relative`), or all of them, without spaces and without the `)`.
pub(crate) fn read(name: &str, relative: bool, mut ts: &[(Token<'_>, usize, usize)]) -> Option<Channels> {
    let lower = name.to_ascii_lowercase();
    let (space, scale, names, full) = if lower == "color" {
        let (Token::Ident(space), rest) = (&ts.first()?.0, &ts[1..]) else { return None };
        ts = rest;
        let space = crate::modern_color::space(&space.to_ascii_lowercase())?;
        let xyz = matches!(space, Space::XyzD65 | Space::XyzD50);
        if matches!(space, Space::Lab | Space::Lch | Space::Oklab | Space::Oklch | Space::Hsl | Space::Hwb) {
            return None;
        }
        (space, 1.0, if xyz { ["x", "y", "z"] } else { ["r", "g", "b"] }, [1.0; 3])
    } else {
        kind(&lower)?
    };
    let mut p = Parser { ts, at: 0, names, relative };
    let mut values = [None, None, None, None];
    let commas = !relative && lower != "color" && ts.iter().any(|t| matches!(t.0, Token::Comma)) && p.legacy();
    for i in 0..4 {
        if i > 0 && p.at == ts.len() {
            break;
        }
        if commas {
            if i > 0 && !p.eat(&Token::Comma) {
                return None;
            }
        } else if i == 3 && !p.eat(&Token::Delim('/')) {
            return None;
        }
        let v = p.value(0)?;
        let of = if i == 3 { 1.0 } else { full[i] };
        // A hue has no percent.
        values[i] = Some(v.with(of).filter(|_| !(of.is_nan() && v.has_percent()))?);
    }
    (p.at == ts.len() && values[2].is_some()).then_some(Channels { space, scale, values })
}

impl Channels {
    /// The color, from the origin color. `None`: the numbers are not finite.
    pub(crate) fn color(&self, origin: Option<DynamicColor>) -> DynamicColor {
        let from = origin.map(|c| {
            let mut c = c.convert(self.space).components;
            c[..3].iter_mut().for_each(|v| *v /= self.scale);
            c
        });
        let from = from.unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let mut components = [0.0; 4];
        for (i, out) in components.iter_mut().enumerate() {
            let v = self.values[i].as_ref().map_or(from[i], |e| e.get(&from));
            let v = if v.is_finite() { v } else { 0.0 };
            *out = if i == 3 { v.clamp(0.0, 1.0) } else { v * self.scale };
        }
        // A size is not less than 0, and a lightness is in its range.
        let [a, b, c, _] = &mut components;
        match self.space {
            Space::Hsl => *b = b.max(0.0),
            Space::Lch | Space::Lab => *a = a.clamp(0.0, 100.0),
            Space::Oklch | Space::Oklab => *a = a.clamp(0.0, 1.0),
            Space::Srgb if self.scale != 1.0 && origin.is_none() => [a, b, c].into_iter().for_each(|v| *v = v.clamp(0.0, 1.0)),
            _ => {}
        }
        if matches!(self.space, Space::Lch | Space::Oklch) {
            *b = b.max(0.0);
        }
        DynamicColor { cs: self.space, flags: Default::default(), components }
    }
}

impl Ex {
    /// The same value with each percent as a number: `of` is 100%.
    fn with(&self, of: f32) -> Option<Ex> {
        Some(match self {
            Ex::Percent(p) => Ex::Num(p / 100.0 * of),
            Ex::Op(c, l) => Ex::Op(*c, Box::new([l[0].with(of)?, l[1].with(of)?])),
            Ex::Pick(k, l) => Ex::Pick(*k, l.iter().map(|e| e.with(of)).collect::<Option<_>>()?),
            e => e.clone(),
        })
    }

    fn has_percent(&self) -> bool {
        match self {
            Ex::Percent(_) => true,
            Ex::Op(_, l) => l.iter().any(Ex::has_percent),
            Ex::Pick(_, l) => l.iter().any(Ex::has_percent),
            _ => false,
        }
    }

    fn get(&self, from: &[f32; 4]) -> f32 {
        match self {
            Ex::Num(n) | Ex::Percent(n) => *n,
            Ex::Channel(i) => from[*i],
            Ex::Op(op, l) => {
                let (a, b) = (l[0].get(from), l[1].get(from));
                match op {
                    '+' => a + b,
                    '-' => a - b,
                    '*' => a * b,
                    _ => a / b,
                }
            }
            Ex::Pick(kind, l) => {
                let mut l = l.iter().map(|e| e.get(from));
                match kind {
                    Pick::Min => l.fold(f32::INFINITY, f32::min),
                    Pick::Max => l.fold(f32::NEG_INFINITY, f32::max),
                    Pick::Clamp => {
                        let mut next = || l.next().unwrap_or(0.0);
                        let (lo, v, hi) = (next(), next(), next());
                        v.min(hi).max(lo)
                    }
                }
            }
        }
    }
}

struct Parser<'a, 't> {
    ts: &'a [(Token<'t>, usize, usize)],
    at: usize,
    names: [&'static str; 3],
    relative: bool,
}

impl Parser<'_, '_> {
    fn eat(&mut self, t: &Token<'_>) -> bool {
        let ok = self.ts.get(self.at).is_some_and(|x| x.0 == *t);
        self.at += usize::from(ok);
        ok
    }

    /// Is there a comma outside of the functions inside?
    fn legacy(&self) -> bool {
        let mut depth = 0;
        self.ts.iter().any(|t| {
            match t.0 {
                Token::Function(_) | Token::OpenParen => depth += 1,
                Token::CloseParen => depth -= 1,
                Token::Comma => return depth == 0,
                _ => {}
            }
            false
        })
    }

    /// One number, percent, angle, channel or function.
    fn value(&mut self, depth: u32) -> Option<Ex> {
        if depth > DEEP {
            return None;
        }
        let t = &self.ts.get(self.at)?.0;
        self.at += 1;
        Some(match t {
            Token::Number { value, .. } => Ex::Num(*value),
            Token::Percentage(v) => Ex::Percent(*v),
            Token::Dimension { value, unit, .. } => Ex::Num(crate::color::angle_degrees(*value, unit)?),
            Token::Ident(w) => {
                let w = w.to_ascii_lowercase();
                match w.as_str() {
                    "none" if depth == 0 => Ex::Num(0.0),
                    "pi" if depth > 0 => Ex::Num(std::f32::consts::PI),
                    "alpha" if self.relative => Ex::Channel(3),
                    w if self.relative => Ex::Channel(self.names.iter().position(|n| *n == w)?),
                    _ => return None,
                }
            }
            Token::OpenParen if depth > 0 => self.sum(depth + 1).filter(|_| self.eat(&Token::CloseParen))?,
            Token::Function(f) => {
                let kind = match f.to_ascii_lowercase().as_str() {
                    "calc" => return self.sum(depth + 1).filter(|_| self.eat(&Token::CloseParen)),
                    "min" => Pick::Min,
                    "max" => Pick::Max,
                    "clamp" => Pick::Clamp,
                    _ => return None,
                };
                let mut l = vec![self.sum(depth + 1)?];
                while self.eat(&Token::Comma) {
                    l.push(self.sum(depth + 1)?);
                }
                if !self.eat(&Token::CloseParen) || (kind == Pick::Clamp && l.len() != 3) {
                    return None;
                }
                Ex::Pick(kind, l)
            }
            _ => return None,
        })
    }

    fn sum(&mut self, depth: u32) -> Option<Ex> {
        self.chain(depth, ['+', '-'], |p, d| p.chain(d, ['*', '/'], Self::value))
    }

    fn chain(&mut self, depth: u32, ops: [char; 2], next: impl Fn(&mut Self, u32) -> Option<Ex>) -> Option<Ex> {
        let (mut a, mut n) = (next(self, depth)?, 0);
        while let Some(op) = ops.into_iter().find(|&c| self.eat(&Token::Delim(c))) {
            // A long chain is a deep tree.
            n += 1;
            if n > DEEP {
                return None;
            }
            a = Ex::Op(op, Box::new([a, next(self, depth)?]));
        }
        Some(a)
    }
}
