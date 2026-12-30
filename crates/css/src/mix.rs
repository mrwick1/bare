//! What an animation shows between two values (CSS Values 4, "Combining values"). It works on the computed text of the values, so one piece
//! of code serves every property: the two texts are cut into numbers, colors, words and functions, and where both have the same shape,
//! the numbers and the colors are mixed. The cascade reads the text that comes out like any other declaration.
//!
//! `None` when the values have no middle: an animation then changes from one to the other half way, and a transition does not start.
//!
//! Gaps: colors mix in sRGB; a gradient has no middle; two transform lists with other functions mix as 2D matrices, and have no middle when
//! one has a percent or a 3D step; `matrix3d()` mixes number by number.

use crate::color::Color;

/// A piece of a value.
#[derive(Debug, Clone, PartialEq)]
enum Part {
    Num(f64, String),
    Rgb([f64; 4]),
    Word(String),
    Func(String, Vec<Part>),
    /// `,` or `/`.
    Mark(char),
}

const DEEP: usize = 16;

fn read(text: &str, depth: usize) -> Option<Vec<Part>> {
    let b = text.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            c if c.is_ascii_whitespace() => i += 1,
            c @ (b',' | b'/') => {
                out.push(Part::Mark(c as char));
                i += 1;
            }
            q @ (b'"' | b'\'') => {
                let from = i;
                i += 1;
                while i < b.len() && b[i] != q {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                out.push(Part::Word(text.get(from..i)?.into()));
            }
            b'#' => {
                let from = i + 1;
                i = from + b[from..].iter().take_while(|c| c.is_ascii_alphanumeric()).count();
                out.push(rgb(Color::hex(&text[from..i])?));
            }
            c if c.is_ascii_digit() || matches!(c, b'.' | b'+' | b'-') && b.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == b'.') => {
                let from = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || matches!(b[i], b'e' | b'E') && b.get(i + 1).is_some_and(|d| d.is_ascii_digit() || matches!(d, b'-' | b'+') && b.get(i + 2).is_some_and(u8::is_ascii_digit)) || matches!(b[i], b'-' | b'+') && matches!(b[i - 1], b'e' | b'E')) {
                    i += 1;
                }
                let n = text[from..i].parse::<f64>().ok()?;
                let unit = i;
                i += b[i..].iter().take_while(|c| c.is_ascii_alphabetic() || **c == b'%').count();
                out.push(Part::Num(n, text[unit..i].to_ascii_lowercase()));
            }
            _ => {
                let from = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b',' | b'/' | b'(' | b')' | b'"' | b'\'') {
                    i += 1;
                }
                if i == from {
                    return None;
                }
                let name = &text[from..i];
                if b.get(i) != Some(&b'(') {
                    out.push(Color::named(name).filter(|_| !name.eq_ignore_ascii_case("none")).map_or_else(|| Part::Word(name.into()), rgb));
                    continue;
                }
                let (open, mut level) = (i + 1, 0);
                let mut quote = 0;
                while i < b.len() {
                    match b[i] {
                        c if quote != 0 => quote = if c == quote { 0 } else { quote },
                        c @ (b'"' | b'\'') => quote = c,
                        b'(' => level += 1,
                        b')' => {
                            level -= 1;
                            if level == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                let inside = text.get(open..i.min(text.len()))?;
                i = (i + 1).min(b.len());
                let name = name.to_ascii_lowercase();
                out.push(if crate::color::is_function(&name) || crate::modern_color::is_function(&name) {
                    let all = format!("{name}({inside})");
                    let mut found = Vec::new();
                    crate::values::parse_declaration("color", &all, false, &mut Default::default(), &mut found);
                    match found.first()?.value {
                        crate::values::Value::Color(c) => rgb(c),
                        _ => return None,
                    }
                } else if matches!(name.as_str(), "url" | "path" | "var" | "env") || name.ends_with("gradient") {
                    Part::Word(format!("{name}({inside})"))
                } else {
                    Part::Func(name, if depth < DEEP { read(inside, depth + 1)? } else { return None })
                });
            }
        }
    }
    Some(out)
}

fn rgb(c: Color) -> Part {
    let c = crate::wide::plain(c);
    Part::Rgb([c.r, c.g, c.b, c.a].map(f64::from))
}

/// A number with no exponent and few digits, as CSS reads it.
fn num(n: f64) -> String {
    let n = (n * 1e5).round() / 1e5;
    if n == 0.0 { "0".into() } else { format!("{n}") }
}

fn write(parts: &[Part], out: &mut String) {
    for (i, p) in parts.iter().enumerate() {
        if i > 0 && !matches!(p, Part::Mark(',')) {
            out.push(' ');
        }
        match p {
            Part::Num(n, unit) => {
                out.push_str(&num(*n));
                out.push_str(unit);
            }
            Part::Rgb([r, g, b, a]) => out.push_str(&format!("rgba({}, {}, {}, {})", r.round(), g.round(), b.round(), num(a / 255.0))),
            Part::Word(w) => out.push_str(w),
            Part::Func(name, inside) => {
                out.push_str(name);
                out.push('(');
                write(inside, out);
                out.push(')');
            }
            Part::Mark(c) => out.push(*c),
        }
    }
}

fn text(parts: &[Part]) -> String {
    let mut out = String::new();
    write(parts, &mut out);
    out
}

/// `a * wa + b * wb` of two pieces.
fn one(a: &Part, b: &Part, wa: f64, wb: f64) -> Option<Part> {
    let sum = |a: &Part, b: &Part| {
        let of = |p: &Part, w: f64| format!("{} * {}", text(std::slice::from_ref(p)), num(w));
        Part::Word(format!("calc({} + {})", of(a, wa), of(b, wb)))
    };
    let length = |u: &str| !matches!(u, "" | "deg" | "s" | "ms" | "fr");
    Some(match (a, b) {
        (Part::Num(x, u), Part::Num(y, v)) if u == v => Part::Num(x * wa + y * wb, u.clone()),
        (Part::Num(0.0, u), Part::Num(y, v)) if u.is_empty() || length(u) && length(v) => Part::Num(y * wb, v.clone()),
        (Part::Num(x, u), Part::Num(0.0, v)) if v.is_empty() || length(u) && length(v) => Part::Num(x * wa, u.clone()),
        (Part::Num(_, u), Part::Num(_, v)) if length(u) && length(v) => sum(a, b),
        (Part::Func(f, _), Part::Num(_, u)) | (Part::Num(_, u), Part::Func(f, _)) if f == "calc" && length(u) => sum(a, b),
        (Part::Func(f, _), Part::Func(g, _)) if f == "calc" && g == "calc" => sum(a, b),
        (Part::Rgb(x), Part::Rgb(y)) => {
            // The colors count as much as they cover.
            let alpha = (x[3] * wa + y[3] * wb).clamp(0.0, 255.0);
            let part = |i: usize| if alpha == 0.0 { 0.0 } else { ((x[i] * x[3] * wa + y[i] * y[3] * wb) / alpha).clamp(0.0, 255.0) };
            Part::Rgb([part(0), part(1), part(2), alpha])
        }
        (Part::Func(f, x), Part::Func(g, y)) if f == g => Part::Func(f.clone(), list(x, y, wa, wb)?),
        (a, b) if a == b => a.clone(),
        _ => return None,
    })
}

fn list(a: &[Part], b: &[Part], wa: f64, wb: f64) -> Option<Vec<Part>> {
    if a.len() != b.len() {
        return None;
    }
    a.iter().zip(b).map(|(a, b)| one(a, b, wa, wb)).collect()
}

/// The piece that changes nothing, in the place of `p`: what `none` is next to a list.
fn identity(p: &Part, name: &str) -> Part {
    match p {
        Part::Num(_, u) => Part::Num(if matches!(name, "scale" | "scalex" | "scaley" | "scale3d" | "brightness" | "contrast" | "saturate" | "opacity") { 1.0 } else { 0.0 }, u.clone()),
        Part::Rgb(_) => Part::Rgb([0.0; 4]),
        Part::Func(f, _) if f == "calc" => Part::Num(0.0, "px".into()),
        Part::Func(f, inside) => {
            let mut n = 0;
            let size = if f == "matrix3d" { 5 } else { 3 };
            Part::Func(f.clone(), inside.iter().map(|p| match (f.as_str(), p) {
                ("matrix" | "matrix3d", Part::Num(..)) => {
                    n += 1;
                    Part::Num(if (n - 1) % size == 0 && (size == 5 || n < 5) { 1.0 } else { 0.0 }, String::new())
                }
                _ => identity(p, f),
            }).collect())
        }
        p => p.clone(),
    }
}

/// The 2D matrix of a list of functions, or `None` for a list with a percent or a 3D step.
fn matrix(l: &[Part]) -> Option<[f64; 6]> {
    l.iter().try_fold([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], |a, p| {
        let Part::Func(name, args) = p else { return None };
        let n: Vec<f64> = args.iter().filter(|p| !matches!(p, Part::Mark(_))).map(|p| match p {
            Part::Num(n, u) if *n == 0.0 || matches!(u.as_str(), "" | "px" | "deg") => Some(*n),
            _ => None,
        }).collect::<Option<_>>()?;
        let b = match (name.as_str(), &n[..]) {
            ("translate", &[x, y]) => [1.0, 0.0, 0.0, 1.0, x, y],
            ("rotate", &[d]) => {
                let (s, c) = d.to_radians().sin_cos();
                [c, s, -s, c, 0.0, 0.0]
            }
            ("matrix", &[a, b, c, d, e, f]) => [a, b, c, d, e, f],
            _ => return None,
        };
        Some([a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5]])
    })
}

/// Two matrices by their move, turn, slant and size (CSS Transforms 1, "Interpolation of 2D matrices").
fn turned(a: [f64; 6], b: [f64; 6], wa: f64, wb: f64) -> Option<String> {
    // `[x, y, angle, slant, width, height]`.
    let cut = |m: [f64; 6]| {
        let w = m[0].hypot(m[1]);
        let det = m[0] * m[3] - m[1] * m[2];
        (w != 0.0 && det != 0.0).then(|| [m[4], m[5], m[1].atan2(m[0]).to_degrees(), (m[0] * m[2] + m[1] * m[3]) / det, w, det / w])
    };
    let (mut a, b) = (cut(a)?, cut(b)?);
    // The short way around.
    if (b[2] - a[2]).abs() > 180.0 {
        a[2] += if b[2] > a[2] { 360.0 } else { -360.0 };
    }
    let m: Vec<String> = a.iter().zip(b).map(|(a, b)| num(a * wa + b * wb)).collect();
    Some(format!("translate({}px, {}px) rotate({}deg) matrix(1, 0, {}, 1, 0, 0) matrix({}, 0, 0, {}, 0, 0)", m[0], m[1], m[2], m[3], m[4], m[5]))
}

/// Cut a list at its commas.
fn layers(l: &[Part]) -> Vec<Vec<Part>> {
    l.split(|p| *p == Part::Mark(',')).map(<[Part]>::to_vec).collect()
}

/// `a * wa + b * wb` for the property `name`: `(1 - p, p)` is the place `p` between them, and `(1, 1)` the sum. The values are computed texts.
pub fn mix(name: &str, a: &str, b: &str, wa: f64, wb: f64) -> Option<String> {
    let middle = wa + wb < 1.5;
    if name == "visibility" {
        // Shown as long as one end is shown, but not past the end that is not.
        let shown = |t: &str| t == "visible";
        return (shown(a) != shown(b)).then(|| if wa <= 0.0 { b } else if wb <= 0.0 { a } else { "visible" }.to_string());
    }
    if a == b && middle {
        return Some(a.to_string());
    }
    let (mut x, mut y) = (read(a, 0)?, read(b, 0)?);
    let none = |l: &[Part]| matches!(l, [Part::Word(w)] if w == "none");
    match name {
        "transform" | "filter" | "backdrop-filter" => {
            for l in [&mut x, &mut y] {
                if none(l) {
                    l.clear();
                }
            }
            if !middle {
                x.append(&mut y);
                return Some(text(&x));
            }
            let from = [x.clone(), y.clone()];
            let n = x.len().min(y.len());
            for p in &y[n..] {
                x.push(identity(p, ""));
            }
            for p in &from[0][n..] {
                y.push(identity(p, ""));
            }
            return match list(&x, &y, wa, wb) {
                Some(l) => Some(text(&l)),
                None if name == "transform" => turned(matrix(&from[0])?, matrix(&from[1])?, wa, wb),
                None => None,
            };
        }
        "box-shadow" | "text-shadow" => {
            let (mut p, mut q) = (if none(&x) { Vec::new() } else { layers(&x) }, if none(&y) { Vec::new() } else { layers(&y) });
            let n = p.len().min(q.len());
            let blank = |l: &Vec<Part>| -> Vec<Part> { l.iter().map(|p| identity(p, "")).collect() };
            p.extend(q[n..].iter().map(blank).collect::<Vec<_>>());
            q.extend(p[q.len()..].iter().map(blank).collect::<Vec<_>>());
            let l: Option<Vec<String>> = p.iter().zip(&q).map(|(a, b)| list(a, b, wa, wb).map(|l| text(&l))).collect();
            return l.map(|l| l.join(", "));
        }
        "translate" | "scale" | "rotate" => {
            for (l, other) in [(&mut x, &y.clone()), (&mut y, &from_none(a, name))] {
                if none(l) {
                    *l = other.iter().map(|p| identity(p, name)).collect();
                }
            }
            // `10px` is `10px 0px`, and a `scale` of `2` is `2 2`.
            let fill = |l: &mut Vec<Part>, n: usize| {
                while l.len() < n {
                    l.push(if name == "scale" { if l.len() == 1 { l[0].clone() } else { Part::Num(1.0, String::new()) } } else { Part::Num(0.0, "px".into()) });
                }
            };
            if name != "rotate" {
                let n = x.len().max(y.len());
                fill(&mut x, n);
                fill(&mut y, n);
            }
        }
        _ => {}
    }
    let mut out = list(&x, &y, wa, wb)?;
    for p in &mut out {
        if let Part::Num(n, u) = p {
            if u.is_empty() && matches!(name, "z-index" | "order" | "column-count" | "font-weight" | "-webkit-line-clamp") {
                *n = n.round();
            }
            // An easing that goes past the ends does not make a size that is not valid.
            if *n < 0.0 && ["width", "height", "padding", "border", "outline-width", "font-size", "line-height", "flex", "gap", "column", "row-gap", "opacity", "perspective", "grid-template"].iter().any(|k| name.contains(k)) {
                *n = 0.0;
            }
        }
    }
    Some(text(&out))
}

/// The pieces of `a`, or nothing for `none`: what `none` on the other side takes its shape from.
fn from_none(a: &str, name: &str) -> Vec<Part> {
    match read(a, 0) {
        Some(l) if !matches!(&l[..], [Part::Word(w)] if w == "none") => l,
        _ => vec![Part::Num(if name == "scale" { 1.0 } else { 0.0 }, String::new())],
    }
}

// ------------------------------------------------------------------------------------------------ timing functions

/// A timing function (CSS Easing 1 and 2).
#[derive(Debug, Clone, PartialEq)]
pub enum Ease {
    Bezier([f64; 4]),
    /// The number of steps, and whether there is a jump at the start and at the end.
    Steps(f64, bool, bool),
    /// `linear()`: the points `(input, output)`.
    Line(Vec<(f64, f64)>),
}

impl Ease {
    pub const EASE: Ease = Ease::Bezier([0.25, 0.1, 0.25, 1.0]);

    pub fn read(text: &str) -> Option<Ease> {
        let t = text.trim().to_ascii_lowercase();
        let args = |f: &str| t.strip_prefix(f).and_then(|r| r.strip_prefix('(')).and_then(|r| r.strip_suffix(')')).map(|r| r.split(',').map(str::trim).collect::<Vec<_>>());
        Some(match t.as_str() {
            "linear" => Ease::Line(vec![(0.0, 0.0), (1.0, 1.0)]),
            "ease" => Ease::EASE,
            "ease-in" => Ease::Bezier([0.42, 0.0, 1.0, 1.0]),
            "ease-out" => Ease::Bezier([0.0, 0.0, 0.58, 1.0]),
            "ease-in-out" => Ease::Bezier([0.42, 0.0, 0.58, 1.0]),
            "step-start" => Ease::Steps(1.0, true, false),
            "step-end" => Ease::Steps(1.0, false, true),
            _ => {
                if let Some(a) = args("cubic-bezier") {
                    let n: Vec<f64> = a.iter().map(|x| x.parse().ok().filter(|n: &f64| n.is_finite())).collect::<Option<_>>()?;
                    let n: [f64; 4] = n.try_into().ok()?;
                    if !(0.0..=1.0).contains(&n[0]) || !(0.0..=1.0).contains(&n[2]) {
                        return None;
                    }
                    Ease::Bezier(n)
                } else if let Some(a) = args("steps") {
                    let n: u32 = a[0].parse().ok()?;
                    let (start, end) = match a.get(1).copied().unwrap_or("end") {
                        "end" | "jump-end" => (false, true),
                        "start" | "jump-start" => (true, false),
                        "jump-both" => (true, true),
                        "jump-none" => (false, false),
                        _ => return None,
                    };
                    if a.len() > 2 || n == 0 || n == 1 && !start && !end {
                        return None;
                    }
                    Ease::Steps(f64::from(n), start, end)
                } else {
                    Ease::Line(points(&args("linear")?)?)
                }
            }
        })
    }

    /// Its text, as a browser gives it.
    pub fn text(&self) -> String {
        match self {
            Ease::Bezier(p) => match ["ease", "ease-in", "ease-out", "ease-in-out"].iter().find(|n| Ease::read(n).as_ref() == Some(self)) {
                Some(n) => (*n).into(),
                None => format!("cubic-bezier({}, {}, {}, {})", p[0], p[1], p[2], p[3]),
            },
            Ease::Steps(n, start, end) => {
                let way = match (start, end) {
                    (false, true) => "",
                    (true, false) => ", start",
                    (true, true) => ", jump-both",
                    (false, false) => ", jump-none",
                };
                format!("steps({n}{way})")
            }
            Ease::Line(p) if p[..] == [(0.0, 0.0), (1.0, 1.0)] => "linear".into(),
            Ease::Line(p) => format!("linear({})", p.iter().map(|(x, y)| format!("{y} {}%", x * 100.0)).collect::<Vec<_>>().join(", ")),
        }
    }

    /// The progress at the part `x` of the time.
    pub fn at(&self, x: f64) -> f64 {
        match self {
            Ease::Bezier([x1, y1, x2, y2]) => {
                let curve = |t: f64, a: f64, b: f64| ((1.0 - 3.0 * b + 3.0 * a) * t + (3.0 * b - 6.0 * a)) * t * t + 3.0 * a * t;
                if x <= 0.0 || x >= 1.0 {
                    return x.clamp(0.0, 1.0);
                }
                // `x` grows with `t`, so halving finds it: 40 steps are more than an f32 can show.
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..40 {
                    let mid = (lo + hi) / 2.0;
                    if curve(mid, *x1, *x2) < x { lo = mid } else { hi = mid }
                }
                curve((lo + hi) / 2.0, *y1, *y2)
            }
            Ease::Steps(n, start, end) => {
                let jumps = n - 1.0 + f64::from(u8::from(*start)) + f64::from(u8::from(*end));
                let step = (x * n).floor() + f64::from(u8::from(*start));
                (step.clamp(0.0, jumps) / jumps).clamp(0.0, 1.0)
            }
            Ease::Line(p) => {
                let i = p.iter().rposition(|q| q.0 <= x).unwrap_or(0).min(p.len().saturating_sub(2));
                let (a, b) = (p[i], p[(i + 1).min(p.len() - 1)]);
                if a.0 == b.0 { b.1 } else { a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0) }
            }
        }
    }
}

/// The points of `linear(0, 0.5 20% 40%, 1)`. A point with no place is half way between its neighbors.
fn points(list: &[&str]) -> Option<Vec<(f64, f64)>> {
    let mut out: Vec<(Option<f64>, f64)> = Vec::new();
    for item in list {
        let (mut value, mut at) = (None, Vec::new());
        for w in item.split_whitespace() {
            match w.strip_suffix('%') {
                Some(p) => at.push(p.parse::<f64>().ok()? / 100.0),
                None => value = Some(w.parse::<f64>().ok()?).filter(|_| value.is_none()),
            }
        }
        let value = value?;
        if at.is_empty() {
            out.push((None, value));
        }
        out.extend(at.into_iter().map(|p| (Some(p), value)));
    }
    if out.len() < 2 {
        return None;
    }
    out[0].0.get_or_insert(0.0);
    out.last_mut()?.0.get_or_insert(1.0);
    let mut most = f64::MIN;
    for p in out.iter_mut().filter_map(|p| p.0.as_mut()) {
        most = most.max(*p);
        *p = most;
    }
    let mut i = 0;
    while i < out.len() {
        if out[i].0.is_none() {
            let next = (i..out.len()).find(|&j| out[j].0.is_some())?;
            let (a, b) = (out[i - 1].0?, out[next].0?);
            let n = (next - i + 1) as f64;
            for (k, p) in out[i..next].iter_mut().enumerate() {
                p.0 = Some(a + (b - a) * (k + 1) as f64 / n);
            }
            i = next;
        }
        i += 1;
    }
    Some(out.into_iter().map(|p| (p.0.unwrap_or(0.0), p.1)).collect())
}

#[cfg(test)]
#[path = "mix_tests.rs"]
mod tests;
