//! Modern colors use floats until the final sRGB paint value. Deferred expressions own
//! their postorder nodes, so moving a Side needs only one root-index relocation.
use crate::{
    color::Color,
    tokenizer::{Token, Tokens, tokenize},
};
use crate::relative_color::{self, Channels};
use color::{ColorSpaceTag as Space, DynamicColor, HueDirection};

#[derive(Debug, Clone, PartialEq)]
pub struct Expression {
    nodes: Vec<Node>,
    text: String,
    dependent: bool,
}
#[derive(Debug, Clone, PartialEq)]
enum Node {
    Absolute(DynamicColor),
    Current,
    Mix { left: usize, right: usize, space: Space, hue: HueDirection, t: f32, alpha: f32 },
    /// A color function with math in it. `from`: its origin color.
    Channels { from: Option<usize>, channels: Channels },
}

const SPACES: [(&str, Space); 15] = [
    ("srgb", Space::Srgb),
    ("srgb-linear", Space::LinearSrgb),
    ("lab", Space::Lab),
    ("lch", Space::Lch),
    ("oklab", Space::Oklab),
    ("oklch", Space::Oklch),
    ("hsl", Space::Hsl),
    ("hwb", Space::Hwb),
    ("display-p3", Space::DisplayP3),
    ("a98-rgb", Space::A98Rgb),
    ("prophoto-rgb", Space::ProphotoRgb),
    ("rec2020", Space::Rec2020),
    ("xyz-d65", Space::XyzD65),
    ("xyz", Space::XyzD65),
    ("xyz-d50", Space::XyzD50),
];

/// The color space with this name in lowercase.
pub(crate) fn space(name: &str) -> Option<Space> {
    SPACES.iter().find(|s| s.0 == name).map(|s| s.1)
}

pub fn name(space: Space) -> &'static str {
    SPACES.iter().find(|s| s.1 == space).map_or("srgb", |s| s.0)
}

/// Is `name(` the start of a color that this file reads? `rest`: the text after the `(`. An `rgb()` or `hsl()` is one only with an origin
/// color or with math in it.
pub fn starts(name: &str, rest: &str) -> bool {
    is_function(name) || (crate::color::is_function(name) && !plain(rest))
}

/// Are the arguments of a color function only numbers: no origin color and no math?
pub(crate) fn plain(rest: &str) -> bool {
    rest.bytes().find(|&b| matches!(b, b'(' | b')' | b'f' | b'F')).is_none_or(|b| b == b')')
}

pub(crate) fn is_function(name: &str) -> bool {
    ["hwb", "lab", "lch", "oklab", "oklch", "color", "color-mix"].iter().any(|s| name.eq_ignore_ascii_case(s))
}

pub fn read(name: &str, tokens: &mut Tokens<'_>) -> Option<Expression> {
    let rest = tokens.rest();
    let mut depth = 1;
    for token in tokens.by_ref() {
        match token {
            Token::Function(_) | Token::OpenParen => depth += 1,
            Token::CloseParen => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            break;
        }
    }
    // The tokenizer consumes comments and strings without confusing their parentheses.
    let used = rest.len() - tokens.rest().len();
    let text = format!("{name}({}", &rest[..used]);
    parse(&text)
}

// Tokenize once and precompute matching function ends. Nested mix parsing then visits
// each node once; neither Rust recursion nor repeated suffix scans depend on depth.
fn parse(text: &str) -> Option<Expression> {
    let mut tokenizer = tokenize(text);
    let mut ts = Vec::new();
    let mut ends = Vec::new();
    let mut stack = Vec::new();
    while let Some((token, start, end)) = tokenizer.next_spanned() {
        if matches!(token, Token::Whitespace) {
            continue;
        }
        let i = ts.len();
        ends.push(i);
        match token {
            Token::Function(_) => stack.push(i),
            Token::CloseParen => {
                let open = stack.pop()?;
                ends[open] = i;
            }
            Token::OpenParen | Token::OpenCurly | Token::OpenSquare | Token::BadString | Token::BadUrl => return None,
            _ => {}
        }
        ts.push((token, start, end));
    }
    if !stack.is_empty() || ts.is_empty() {
        return None;
    }
    enum Work {
        Parse(usize, usize),
        Mix(Space, HueDirection, f32, f32),
        Channels(Channels),
    }
    let mut work = vec![Work::Parse(0, ts.len())];
    let mut roots = Vec::new();
    let mut nodes = Vec::new();
    let mut dependent = false;
    while let Some(task) = work.pop() {
        match task {
            Work::Mix(space, hue, t, alpha) => {
                let right = roots.pop()?;
                let left = roots.pop()?;
                roots.push(nodes.len());
                nodes.push(Node::Mix { left, right, space, hue, t, alpha });
            }
            Work::Channels(channels) => {
                let from = Some(roots.pop()?);
                roots.push(nodes.len());
                nodes.push(Node::Channels { from, channels });
            }
            Work::Parse(start, end) => {
                if start >= end {
                    return None;
                }
                if matches!(&ts[start].0, Token::Ident(s) if s.eq_ignore_ascii_case("currentcolor")) && end == start + 1 {
                    dependent = true;
                    roots.push(nodes.len());
                    nodes.push(Node::Current);
                    continue;
                }
                if !matches!(&ts[start].0, Token::Function(s) if s.eq_ignore_ascii_case("color-mix")) {
                    if let Token::Function(name) = &ts[start].0
                        && ends[start] + 1 == end
                    {
                        if matches!(&ts[start + 1].0, Token::Ident(s) if s.eq_ignore_ascii_case("from")) {
                            let origin = start + 2;
                            let rest = ends.get(origin)? + 1;
                            work.push(Work::Channels(relative_color::read(name, true, ts.get(rest..end - 1)?)?));
                            work.push(Work::Parse(origin, rest));
                            continue;
                        }
                        if ts[start + 1..end - 1].iter().any(|t| matches!(t.0, Token::Function(_))) {
                            let channels = relative_color::read(name, false, &ts[start + 1..end - 1])?;
                            roots.push(nodes.len());
                            nodes.push(Node::Channels { from: None, channels });
                            continue;
                        }
                    }
                    let absolute = color::parse_color(&text[ts[start].1..ts[end - 1].2]).ok()?;
                    if !absolute.components.iter().all(|v| v.is_finite()) || !absolute.convert(Space::Oklch).components.iter().all(|v| v.is_finite()) {
                        return None;
                    }
                    roots.push(nodes.len());
                    nodes.push(Node::Absolute(absolute));
                    continue;
                }
                if ends[start] + 1 != end {
                    return None;
                }
                let mut commas = Vec::new();
                let mut i = start + 1;
                while i < end - 1 {
                    if matches!(ts[i].0, Token::Comma) {
                        commas.push(i);
                    }
                    i = ends[i] + 1;
                }
                let [a, b] = *commas.as_slice() else {
                    return None;
                };
                let mut header = Vec::new();
                for token in &ts[start + 1..a] {
                    let Token::Ident(s) = &token.0 else {
                        return None;
                    };
                    header.push(s.to_ascii_lowercase());
                }
                let [intro, space_name, tail @ ..] = header.as_slice() else {
                    return None;
                };
                if intro != "in" {
                    return None;
                }
                let space = space(space_name)?;
                let hue = match tail {
                    [] => HueDirection::Shorter,
                    [direction, suffix] if suffix == "hue" && matches!(space, Space::Lch | Space::Oklch | Space::Hsl | Space::Hwb) => {
                        match direction.as_str() {
                            "shorter" => HueDirection::Shorter,
                            "longer" => HueDirection::Longer,
                            "increasing" => HueDirection::Increasing,
                            "decreasing" => HueDirection::Decreasing,
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                let operand = |mut lo: usize, mut hi: usize| -> Option<(usize, usize, Option<f32>)> {
                    if lo >= hi {
                        return None;
                    }
                    let mut weight = None;
                    if let Token::Percentage(v) = ts[lo].0 {
                        weight = Some(v);
                        lo += 1;
                    }
                    if lo < hi
                        && let Token::Percentage(v) = ts[hi - 1].0
                    {
                        if weight.is_some() {
                            return None;
                        }
                        weight = Some(v);
                        hi -= 1;
                    }
                    if lo >= hi || weight.is_some_and(|v| !v.is_finite() || !(0.0..=100.0).contains(&v)) {
                        return None;
                    }
                    Some((lo, hi, weight))
                };
                let (lo1, hi1, w1) = operand(a + 1, b)?;
                let (lo2, hi2, w2) = operand(b + 1, end - 1)?;
                let (w1, w2) = match (w1, w2) {
                    (None, None) => (50.0, 50.0),
                    (Some(x), None) => (x, 100.0 - x),
                    (None, Some(y)) => (100.0 - y, y),
                    (Some(x), Some(y)) => (x, y),
                };
                let sum = w1 + w2;
                work.push(Work::Mix(space, hue, if sum == 0.0 { 0.5 } else { w2 / sum }, (sum / 100.0).min(1.0)));
                work.push(Work::Parse(lo2, hi2));
                work.push(Work::Parse(lo1, hi1));
            }
        }
    }
    (roots.len() == 1).then(|| Expression { nodes, text: text.into(), dependent })
}

impl Expression {
    pub(crate) fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>() + self.text.capacity()
    }
    pub fn dependent(&self) -> bool {
        self.dependent
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn resolve(&self, current: Color) -> Color {
        // Chrome cuts what is out of sRGB channel by channel. The mapping of CSS Color 4 (less chroma) gives other pixels.
        let fine = self.fine(current);
        let [r, g, b, a] = fine.map(|v| (v * 255.0).round() as u8);
        crate::wide::keep(fine, Color { r, g, b, a })
    }
    /// The color in sRGB with its alpha, not rounded: 0 to 1, or more or less than that for a color that is out of sRGB.
    pub fn fine(&self, current: Color) -> [f32; 4] {
        let mut values = Vec::<DynamicColor>::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let value = match node {
                &Node::Absolute(c) => c,
                Node::Current => srgb(current),
                Node::Channels { from, channels } => channels.color(from.map(|i| values[i])),
                &Node::Mix { left, right, space, hue, t, alpha } => {
                    let mut mixed = values[left].interpolate(values[right], space, hue).eval(t);
                    mixed.components[3] *= alpha;
                    mixed
                }
            };
            values.push(value);
        }
        crate::wide::srgb(*values.last().expect("parsed color has a root"))
    }
}

fn srgb(c: Color) -> DynamicColor {
    let components = crate::wide::find(c).map_or_else(|| [c.r, c.g, c.b, c.a].map(|v| f32::from(v) / 255.0), |w| w.fine);
    DynamicColor { cs: Space::Srgb, flags: Default::default(), components }
}

/// The colors between `a` and `b` (sRGB and alpha, 0 to 1) in the space of a gradient, at equal steps, without `a` and `b`.
pub fn between(a: [f32; 4], b: [f32; 4], mix: crate::gradient::Mix, steps: usize) -> impl Iterator<Item = [f32; 4]> {
    let color = |components| DynamicColor { cs: Space::Srgb, flags: Default::default(), components };
    let line = color(a).interpolate(color(b), mix.0, mix.1);
    (1..steps).map(move |i| line.eval(i as f32 / steps as f32).convert(Space::Srgb).components)
}

#[cfg(test)]
mod heap_tests {
    #[test]
    fn deferred_color_counts_nodes_and_authored_text() {
        let expr = super::parse("color-mix(in oklab, currentColor, red)").unwrap();
        assert!(expr.heap_bytes() > expr.text.len());
    }
}
