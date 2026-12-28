//! `linear-gradient()`, `radial-gradient()`, `conic-gradient()` and their `repeating-` forms (`docs/internal/design-css-gradients.md`).
//!
//! `read` makes a `Gradient` from the text of the function. It is kept as `grid::Grid::Gradient`. In a declared value the lengths have any
//! unit. `map_lengths` makes them pixels and percent for the computed value. Paint does the rest, because it needs the size of the box.

use crate::calc::{self, Linear};
use crate::color::{self, Color};
use crate::tokenizer::{Token, Tokens};
use crate::values::Length;
use ::color::{ColorSpaceTag as Space, HueDirection};
use std::hash::{Hash, Hasher};

/// `in oklch longer hue`.
pub type Mix = (Space, HueDirection);

/// Is it Oklab, or Oklch the shorter way (true)?
pub fn is_oklab(mix: Mix) -> Option<bool> {
    match mix {
        (Space::Oklab, _) => Some(false),
        (Space::Oklch, HueDirection::Shorter) => Some(true),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub form: Form,
    pub repeating: bool,
    /// The color space of the mix. `None`: sRGB.
    pub mix: Option<Mix>,
    /// Two or more colors, with the hints between them.
    pub stops: Vec<Stop>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Form {
    /// The direction in degrees: 0 is up, 90 is right.
    Linear(f32),
    /// `to top right` and the like: the angle depends on the shape of the box.
    Corner { right: bool, bottom: bool },
    Radial { circle: bool, size: Size, at: [Linear; 2] },
    /// `from` is in degrees.
    Conic { from: f32, at: [Linear; 2] },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
    /// The radius of a circle.
    Circle(Linear),
    Ellipse(Linear, Linear),
}

/// A color stop, or a hint (`hint`): the place where the color is half way between the stops around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    /// The place on the gradient line. In a conic gradient it is the percent of a turn. `None`: not set.
    pub at: Option<Linear>,
    /// `None` is `currentcolor`.
    pub color: Option<Color>,
    /// The color of a function before its rounding to bytes: sRGB and alpha, 0 to 1. Chrome mixes these. `None`: `color` is exact.
    pub fine: Option<[f32; 4]>,
    pub hint: bool,
}

// The numbers come from the parser and are finite, so `==` is a good equality.
impl Eq for Gradient {}

impl Hash for Gradient {
    fn hash<H: Hasher>(&self, h: &mut H) {
        let lin = |l: &Linear, h: &mut H| l.0.iter().for_each(|x| x.to_bits().hash(h));
        std::mem::discriminant(&self.form).hash(h);
        match &self.form {
            Form::Linear(a) => a.to_bits().hash(h),
            Form::Corner { right, bottom } => (right, bottom).hash(h),
            Form::Radial { circle, size, at } => {
                (circle, std::mem::discriminant(size)).hash(h);
                match size {
                    Size::Circle(r) => lin(r, h),
                    Size::Ellipse(x, y) => [x, y].into_iter().for_each(|l| lin(l, h)),
                    _ => {}
                }
                at.iter().for_each(|l| lin(l, h));
            }
            Form::Conic { from, at } => {
                from.to_bits().hash(h);
                at.iter().for_each(|l| lin(l, h));
            }
        }
        (self.repeating, self.mix.map(|m| (m.0 as u8, m.1 as u8))).hash(h);
        for s in &self.stops {
            (s.at.is_some(), s.color.map(|c| [c.r, c.g, c.b, c.a]), s.fine.map(|c| c.map(f32::to_bits)), s.hint).hash(h);
            if let Some(l) = &s.at {
                lin(l, h);
            }
        }
    }
}

/// The units of a `Linear`, in the order of its numbers. The percent is the last one and is not here.
const UNITS: [fn(f32) -> Length; calc::SLOTS - 1] = [Length::Px, Length::Em, Length::Rem, Length::Vw, Length::Vh, Length::Vmin, Length::Vmax, Length::Cqw, Length::Cqh, Length::Cqmin, Length::Cqmax, Length::Ex, Length::Ch, Length::Lh];

pub(crate) fn linear(l: Length) -> Linear {
    Linear::from_length(l)
}

fn percent(x: f32) -> Linear {
    linear(Length::Percent(x))
}

impl Gradient {
    /// Make every unit pixels with `f`. The percent stays.
    pub fn map_lengths(&mut self, f: &mut dyn FnMut(Length) -> Length) {
        let mut map = |l: &mut Linear| {
            let mut px = 0.0;
            for (i, unit) in UNITS.iter().enumerate() {
                if l.0[i] != 0.0
                    && let Length::Px(x) = f(unit(l.0[i]))
                {
                    px += x;
                }
                l.0[i] = 0.0;
            }
            l.0[0] = px;
        };
        match &mut self.form {
            Form::Linear(_) | Form::Corner { .. } => {}
            Form::Radial { size, at, .. } => {
                match size {
                    Size::Circle(r) => map(r),
                    Size::Ellipse(x, y) => {
                        map(x);
                        map(y);
                    }
                    _ => {}
                }
                at.iter_mut().for_each(&mut map);
            }
            Form::Conic { at, .. } => at.iter_mut().for_each(&mut map),
        }
        self.stops.iter_mut().filter_map(|s| s.at.as_mut()).for_each(map);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Linear,
    Radial,
    Conic,
}

/// One piece of an argument.
enum Atom {
    Word(String),
    Color(Option<Color>, Option<[f32; 4]>),
    /// A length or a percent.
    Pos(Linear),
    /// Degrees.
    Angle(f32),
    /// `0`: a length or an angle.
    Zero,
}

fn fine(c: [f32; 4]) -> Atom {
    let [r, g, b, a] = c.map(|v| (v * 255.0).round() as u8);
    // Whole bytes need no more.
    let whole = c == [r, g, b, a].map(|v| f32::from(v) / 255.0);
    Atom::Color(Some(Color { r, g, b, a }), (!whole).then_some(c))
}

/// Read the arguments after `name(`, up to and with the `)`. `None` when `name` is not a gradient that we draw, or the arguments are not
/// ones that we know. The tokens are read to the `)` in every case.
pub(crate) fn read(name: &str, tokens: &mut Tokens<'_>) -> Option<Gradient> {
    let lower = name.to_ascii_lowercase();
    // The old form of WebKit: a side is where the line starts, and an angle goes from the right, against the clock.
    let (old, lower) = lower.strip_prefix("-webkit-").map_or((false, lower.as_str()), |b| (true, b));
    let (repeating, base) = lower.strip_prefix("repeating-").map_or((false, lower), |b| (true, b));
    let kind = match base {
        "linear-gradient" => Some(Kind::Linear),
        "radial-gradient" if !old => Some(Kind::Radial),
        "conic-gradient" if !old => Some(Kind::Conic),
        _ => None,
    };
    let Some(kind) = kind else {
        crate::values::skip_block(tokens);
        return None;
    };
    let (mut args, mut arg, mut ok) = (Vec::<Vec<Atom>>::new(), Vec::new(), true);
    // With a modern color, the mix is in Oklab (CSS Color 4, 12.1).
    let mut mix = None;
    while let Some(token) = tokens.next() {
        let atom = match token {
            Token::Whitespace => continue,
            Token::CloseParen => break,
            Token::Comma => {
                args.push(std::mem::take(&mut arg));
                continue;
            }
            Token::Ident(word) => Some(match word.to_ascii_lowercase() {
                w if w == "currentcolor" => Atom::Color(None, None),
                w => Color::named(&w).map_or(Atom::Word(w), |c| Atom::Color(Some(c), None)),
            }),
            Token::Hash { value, .. } => Color::hex(&value).map(|c| Atom::Color(Some(c), None)),
            Token::Number { value: 0.0, .. } => Some(Atom::Zero),
            Token::Percentage(v) => Some(Atom::Pos(percent(v))),
            Token::Dimension { value, unit, .. } => match unit.to_ascii_lowercase().as_str() {
                "deg" => Some(Atom::Angle(value)),
                "grad" => Some(Atom::Angle(value * 0.9)),
                "rad" => Some(Atom::Angle(value.to_degrees())),
                "turn" => Some(Atom::Angle(value * 360.0)),
                _ => crate::values::length(value, &unit).map(|l| Atom::Pos(linear(l))),
            },
            Token::Function(f) if crate::modern_color::starts(&f, tokens.rest()) => {
                let modern = crate::modern_color::is_function(&f) && !f.eq_ignore_ascii_case("hwb");
                if modern {
                    mix = Some((Space::Oklab, HueDirection::Shorter));
                }
                // `rgb()` with commas has an alpha of one byte.
                let byte = color::is_rgb(&f) && color::has_commas(tokens);
                // A color that needs the element (`color-mix()` with `currentcolor`) is `currentcolor` (a gap, as in `box-shadow`).
                crate::modern_color::read(&f, tokens).map(|e| {
                    let mut c = e.fine(Color::BLACK);
                    if byte {
                        c[3] = (c[3] * 255.0).round() / 255.0;
                    }
                    if e.dependent() { Atom::Color(None, None) } else { fine(c) }
                })
            }
            Token::Function(f) if color::is_function(&f) => color::parse_fine(&f, tokens).map(fine),
            Token::Function(f) if calc::is_calc(&f) || calc::is_math(&f) => crate::values::read_linear(&f, tokens).map(Atom::Pos),
            Token::Function(_) | Token::OpenParen | Token::OpenSquare | Token::OpenCurly => {
                crate::values::skip_block(tokens);
                None
            }
            _ => None,
        };
        match atom {
            Some(a) => arg.push(a),
            None => ok = false,
        }
    }
    args.push(arg);
    if !ok {
        return None;
    }
    // The first argument is the direction or the shape when it has no color.
    let mut prelude = if args[0].iter().any(|a| matches!(a, Atom::Color(..))) { Vec::new() } else { args.remove(0) };
    if old {
        match &mut prelude[..] {
            [] => {}
            [Atom::Angle(a)] => *a = 90.0 - *a,
            [Atom::Zero] => prelude = vec![Atom::Angle(90.0)],
            sides => {
                for side in sides {
                    let Atom::Word(w) = side else { return None };
                    let to = match w.as_str() {
                        "left" => "right",
                        "right" => "left",
                        "top" => "bottom",
                        "bottom" => "top",
                        _ => return None,
                    };
                    *w = to.to_string();
                }
                prelude.insert(0, Atom::Word("to".to_string()));
            }
        }
    }
    mix = space(&mut prelude)?.or(mix).filter(|m| m.0 != Space::Srgb);
    let form = form(kind, prelude)?;
    let stops = stops(kind, &args)?;
    Some(Gradient { form, repeating, mix, stops })
}

/// Take `in oklab` or `in oklch longer hue` out of the prelude. The outer `None`: not valid.
fn space(atoms: &mut Vec<Atom>) -> Option<Option<Mix>> {
    let word = |a: Option<&Atom>| if let Some(Atom::Word(w)) = a { w.clone() } else { String::new() };
    let Some(i) = atoms.iter().position(|a| matches!(a, Atom::Word(w) if w == "in")) else { return Some(None) };
    let space = crate::modern_color::space(&word(atoms.get(i + 1)))?;
    let hue = match word(atoms.get(i + 2)).as_str() {
        "shorter" => Some(HueDirection::Shorter),
        "longer" => Some(HueDirection::Longer),
        "increasing" => Some(HueDirection::Increasing),
        "decreasing" => Some(HueDirection::Decreasing),
        _ => None,
    };
    if hue.is_some() && !(word(atoms.get(i + 3)) == "hue" && matches!(space, Space::Lch | Space::Oklch | Space::Hsl | Space::Hwb)) {
        return None;
    }
    atoms.drain(i..if hue.is_some() { i + 4 } else { i + 2 });
    Some(Some((space, hue.unwrap_or_default())))
}

fn form(kind: Kind, mut atoms: Vec<Atom>) -> Option<Form> {
    let word = |a: &Atom| if let Atom::Word(w) = a { Some(w.clone()) } else { None };
    let middle = [percent(50.0), percent(50.0)];
    // `at x y` ends the prelude of a radial and of a conic gradient.
    let mut at = middle;
    if let Some(i) = atoms.iter().position(|a| word(a).as_deref() == Some("at")) {
        if kind == Kind::Linear {
            return None;
        }
        at = position(&atoms[i + 1..])?;
        atoms.truncate(i);
    }
    match kind {
        Kind::Linear => match &atoms[..] {
            [] => Some(Form::Linear(180.0)),
            [Atom::Angle(a)] => Some(Form::Linear(*a)),
            [Atom::Zero] => Some(Form::Linear(0.0)),
            [to, sides @ ..] if word(to).as_deref() == Some("to") && (1..=2).contains(&sides.len()) => {
                let (mut x, mut y) = (None, None);
                for side in sides {
                    let slot = match word(side).as_deref() {
                        Some("left") => (&mut x, false),
                        Some("right") => (&mut x, true),
                        Some("top") => (&mut y, false),
                        Some("bottom") => (&mut y, true),
                        _ => return None,
                    };
                    if slot.0.replace(slot.1).is_some() {
                        return None;
                    }
                }
                Some(match (x, y) {
                    (Some(right), Some(bottom)) => Form::Corner { right, bottom },
                    (Some(right), None) => Form::Linear(if right { 90.0 } else { 270.0 }),
                    (None, bottom) => Form::Linear(if bottom == Some(true) { 180.0 } else { 0.0 }),
                })
            }
            _ => None,
        },
        Kind::Conic => match &atoms[..] {
            [] => Some(Form::Conic { from: 0.0, at }),
            [from, angle] if word(from).as_deref() == Some("from") => match angle {
                Atom::Angle(a) => Some(Form::Conic { from: *a, at }),
                Atom::Zero => Some(Form::Conic { from: 0.0, at }),
                _ => None,
            },
            _ => None,
        },
        Kind::Radial => {
            let (mut circle, mut keyword, mut radii) = (None, None, Vec::new());
            for atom in &atoms {
                match atom {
                    // A negative radius is not valid. A `calc()` with both signs is known only at the size of the box.
                    Atom::Pos(l) if l.0.iter().any(|&x| x > 0.0) || l.0.iter().all(|&x| x == 0.0) => radii.push(*l),
                    Atom::Zero => radii.push(Linear::default()),
                    Atom::Word(w) => match w.as_str() {
                        "circle" if circle.is_none() => circle = Some(true),
                        "ellipse" if circle.is_none() => circle = Some(false),
                        "closest-side" if keyword.is_none() => keyword = Some(Size::ClosestSide),
                        "closest-corner" if keyword.is_none() => keyword = Some(Size::ClosestCorner),
                        "farthest-side" if keyword.is_none() => keyword = Some(Size::FarthestSide),
                        "farthest-corner" if keyword.is_none() => keyword = Some(Size::FarthestCorner),
                        _ => return None,
                    },
                    _ => return None,
                }
            }
            let size = match (keyword, &radii[..]) {
                (k, []) => k.unwrap_or(Size::FarthestCorner),
                // One radius is a circle, and it has no percent.
                (None, &[r]) if circle != Some(false) && r.pct() == 0.0 => {
                    circle = Some(true);
                    Size::Circle(r)
                }
                (None, &[x, y]) if circle != Some(true) => Size::Ellipse(x, y),
                _ => return None,
            };
            Some(Form::Radial { circle: circle.unwrap_or(false), size, at })
        }
    }
}

/// One or two places: words and lengths. Edge offsets (`right 10px bottom 5px`) are not read.
fn position(atoms: &[Atom]) -> Option<[Linear; 2]> {
    // The value, and which axis it can be: 1 x only, 2 y only, 3 either.
    let place = |a: &Atom| match a {
        Atom::Pos(l) => Some((*l, 3)),
        Atom::Zero => Some((Linear::default(), 3)),
        Atom::Word(w) => match w.as_str() {
            "left" => Some((percent(0.0), 1)),
            "right" => Some((percent(100.0), 1)),
            "top" => Some((percent(0.0), 2)),
            "bottom" => Some((percent(100.0), 2)),
            "center" => Some((percent(50.0), 3)),
            _ => None,
        },
        _ => None,
    };
    let half = percent(50.0);
    match atoms {
        [a] => Some(match place(a)? {
            (v, 2) => [half, v],
            (v, _) => [v, half],
        }),
        [a, b] => {
            let ((x, xs), (y, ys)) = (place(a)?, place(b)?);
            match (xs, ys) {
                (1 | 3, 2 | 3) => Some([x, y]),
                (2 | 3, 1 | 3) => Some([y, x]),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The color stops and hints. A stop with two places is two stops.
fn stops(kind: Kind, args: &[Vec<Atom>]) -> Option<Vec<Stop>> {
    let mut out = Vec::with_capacity(args.len() * 2);
    for arg in args {
        let (mut color, mut at) = (None, [None; 2]);
        let mut n = 0;
        for (i, atom) in arg.iter().enumerate() {
            let place = match atom {
                // The color is before or after the places, not between them.
                Atom::Color(c, fine) if color.is_none() && (i == 0 || i == arg.len() - 1) => {
                    color = Some((*c, *fine));
                    continue;
                }
                Atom::Pos(l) if kind != Kind::Conic => *l,
                // In a conic gradient a place is an angle or a percent of a turn.
                Atom::Pos(l) if l.0.iter().take(7).all(|&x| x == 0.0) => *l,
                Atom::Angle(a) if kind == Kind::Conic => percent(a / 3.6),
                Atom::Zero => Linear::default(),
                _ => return None,
            };
            *at.get_mut(n)? = Some(place);
            n += 1;
        }
        match color {
            Some((color, fine)) => {
                out.push(Stop { at: at[0], color, fine, hint: false });
                if n == 2 {
                    out.push(Stop { at: at[1], color, fine, hint: false });
                }
            }
            // A hint is one place, between two colors.
            None if n == 1 && out.last().is_some_and(|s: &Stop| !s.hint) => out.push(Stop { at: at[0], color: None, fine: None, hint: true }),
            None => return None,
        }
    }
    (out.len() >= 2 && !out.last()?.hint).then_some(out)
}
