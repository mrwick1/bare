//! The `transform` function list as one 2D affine matrix.
//!
//! A plain move (`translateX(10px)`, units that agree, not zero) stays in `TranslateX` and `TranslateY`: they are two `Length` values, and
//! an element with no transform pays nothing. Any other list (`rotate`, `scale`, `skew`, `matrix`, a zero move, a mix of units) is a
//! `Grid::Transform` in the side list of the grids (see `grid.rs`), and `TranslateX` points to it. `TranslateY` is then 0.
//!
//! The list is kept as a short list of steps, not as a matrix: a percent in `translate()` is of the border box, which is known only after
//! layout, and a step after a rotation mixes the width and the height into the move. `resolve` gives the matrix for a box size.
//! Steps with no percent and no unit that needs the font (`em`) fold into one matrix as the list is read.
//!
//! A list with a real 3D step (`rotateX`, `rotateY`, `perspective`, a `translateZ` that is not 0, `matrix3d` that is not flat) has no 2D matrix:
//! `resolve` gives `None`, and `solid` gives its 4 by 4 matrix. On the page each box is flat, so what is drawn is always a `Mat`: the 3 by 3
//! matrix that takes the plane of the box to the screen.

use crate::calc::Linear;
use crate::grid::{len_tag, len_value};
use crate::values::Length;
use std::hash::{Hash, Hasher};

/// One step of a transform list.
#[derive(Debug, Clone, PartialEq)]
pub enum Func {
    /// A move. A length or a percent after the cascade.
    Translate(Length, Length),
    /// `a b c d e f` as in CSS `matrix()`: x' = a x + c y + e, y' = b x + d y + f.
    Matrix([f32; 6]),
    /// A turn in the plane, in degrees. It is not a `Matrix`: a transition needs the angle.
    Turn(f64),
    /// A move with a `calc()` of more than one unit.
    Sum(Box<[Linear; 2]>),
    /// A move along z.
    Deep(Length),
    Perspective(Length),
    /// `matrix3d()`, or a turn out of the plane: 4 columns of 4.
    Solid(Box<[f32; 16]>),
}

// The numbers come from the parser, so they are never NaN: `==` is a good equality.
impl Eq for Func {}

impl Hash for Func {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            &Func::Translate(x, y) => {
                (0u8, len_tag(x), len_tag(y), len_value(x).to_bits(), len_value(y).to_bits()).hash(h);
            }
            Func::Matrix(m) => {
                1u8.hash(h);
                m.map(f32::to_bits).hash(h);
            }
            other => format!("{other:?}").hash(h),
        }
    }
}

const ID: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a * b`: `b` first, then `a`.
fn mul(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

impl Func {
    /// Give each length to `f`, and keep what it returns (the cascade makes pixels and percents).
    pub fn map_lengths(&mut self, f: &mut dyn FnMut(Length) -> Length) {
        match self {
            Func::Translate(x, y) => (*x, *y) = (f(*x), f(*y)),
            Func::Deep(z) | Func::Perspective(z) => *z = f(*z),
            Func::Sum(both) => {
                for l in both.iter_mut() {
                    let (mut px, mut pct) = (0.0, 0.0);
                    for part in l.parts() {
                        match f(part) {
                            Length::Px(x) => px += x,
                            Length::Percent(p) => pct += p,
                            _ => {}
                        }
                    }
                    *l = Linear::of(px, pct);
                }
            }
            Func::Matrix(_) | Func::Solid(_) | Func::Turn(_) => {}
        }
    }

    /// The step in 2D for a border box of `w` by `h` pixels.
    fn flat(&self, w: f32, h: f32) -> Option<[f64; 6]> {
        let px = |l: Length, of: f32| match l {
            Length::Px(x) => f64::from(x),
            Length::Percent(p) => f64::from(p) * f64::from(of) / 100.0,
            _ => 0.0,
        };
        let sum = |l: Linear, of: f32| f64::from(l.px()) + f64::from(l.pct()) * f64::from(of) / 100.0;
        Some(match self {
            Func::Translate(x, y) => [1.0, 0.0, 0.0, 1.0, px(*x, w), px(*y, h)],
            Func::Sum(l) => [1.0, 0.0, 0.0, 1.0, sum(l[0], w), sum(l[1], h)],
            Func::Matrix(a) => a.map(f64::from),
            Func::Turn(deg) => rotate(*deg),
            Func::Deep(_) | Func::Perspective(_) | Func::Solid(_) => return None,
        })
    }

    /// Is a percent of the box in the step?
    pub fn percent(&self) -> bool {
        match self {
            Func::Translate(x, y) => matches!(x, Length::Percent(_)) || matches!(y, Length::Percent(_)),
            Func::Sum(l) => l.iter().any(|l| l.pct() != 0.0),
            _ => false,
        }
    }
}

/// A 4 by 4 matrix, 4 columns of 4, as CSS `matrix3d()` lists it.
pub type Solid = [f64; 16];

pub const SOLID_ID: Solid = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// `a * b`: `b` first, then `a`.
pub fn mul_solid(a: &Solid, b: &Solid) -> Solid {
    std::array::from_fn(|i| (0..4).map(|k| a[k * 4 + i % 4] * b[i / 4 * 4 + k]).sum())
}

/// A 2D matrix in 3D.
pub fn lift(m: [f64; 6]) -> Solid {
    [m[0], m[1], 0.0, 0.0, m[2], m[3], 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, m[4], m[5], 0.0, 1.0]
}

pub fn shift(x: f64, y: f64, z: f64) -> Solid {
    let mut m = SOLID_ID;
    (m[12], m[13], m[14]) = (x, y, z);
    m
}

/// The matrix of `perspective(d)`. A distance under 1 px counts as 1 px.
pub fn perspective(d: f32) -> Solid {
    let mut m = SOLID_ID;
    m[11] = -1.0 / f64::from(d).max(1.0);
    m
}

/// A turn by `deg` about the axis (x, y, z).
pub fn turn(axis: (f64, f64, f64), deg: f64) -> Solid {
    let n = (axis.0 * axis.0 + axis.1 * axis.1 + axis.2 * axis.2).sqrt();
    if n == 0.0 || !n.is_finite() {
        return SOLID_ID;
    }
    let (x, y, z) = (axis.0 / n, axis.1 / n, axis.2 / n);
    let (s, c) = sin_cos(deg);
    let t = 1.0 - c;
    let m = [
        t * x * x + c, t * x * y + s * z, t * x * z - s * y, 0.0,
        t * x * y - s * z, t * y * y + c, t * y * z + s * x, 0.0,
        t * x * z + s * y, t * y * z - s * x, t * z * z + c, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ];
    m.map(|v| if v.abs() < 1e-12 { 0.0 } else { v })
}

/// The 4 by 4 matrix of the list for a border box of `w` by `h` pixels.
pub fn solid(list: &[Func], w: f32, h: f32) -> Solid {
    let px = |l: &Length| if let Length::Px(x) = l { *x } else { 0.0 };
    list.iter().fold(SOLID_ID, |m, f| {
        let step = match f {
            Func::Deep(z) => shift(0.0, 0.0, f64::from(px(z))),
            Func::Perspective(d) => perspective(px(d)),
            Func::Solid(a) => a.map(f64::from),
            flat => lift(flat.flat(w, h).unwrap_or(ID)),
        };
        mul_solid(&m, &step)
    })
}

/// The matrix `m` about the point (`x`, `y`, `z`).
pub fn about_solid(m: &Solid, (x, y, z): (f64, f64, f64)) -> Solid {
    mul_solid(&mul_solid(&shift(x, y, z), m), &shift(-x, -y, -z))
}

/// `matrix3d(...)`.
pub fn solid_text(m: &Solid) -> String {
    format!("matrix3d({})", m.map(|x| num(x as f32)).join(", "))
}

/// Does the matrix only move the plane of the box in the plane: (x, y)?
pub fn only_moves(m: &Solid) -> Option<(f32, f32)> {
    let at = shift(m[12], m[13], 0.0);
    (*m == at).then_some((m[12] as f32, m[13] as f32))
}

/// What the matrix does to the plane of the box.
pub fn project(m: &Solid) -> Mat {
    // The sign stays: it says which side of the reader the origin of the page is on, and it is behind for a box far from it.
    let k = if m[15] == 0.0 { 1.0 } else { m[15].abs() };
    [m[0], m[1], m[4], m[5], m[12], m[13], m[3], m[7], m[15]].map(|x| (x / k) as f32)
}

fn det3(m: [f64; 9]) -> f64 {
    m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6])
}

/// Does the box show its back? The z of the front goes away from the reader. A flip in the plane shows the front.
pub fn shows_back(m: &Solid) -> bool {
    // The matrix without the row `r` and the column `c`.
    let minor = |r: usize, c: usize| {
        let mut out = [0.0; 9];
        let mut n = 0;
        for j in (0..4).filter(|&j| j != c) {
            for i in (0..4).filter(|&i| i != r) {
                out[n] = m[j * 4 + i];
                n += 1;
            }
        }
        det3(out)
    };
    let det: f64 = (0..4).map(|c| if c % 2 == 0 { 1.0 } else { -1.0 } * m[c * 4] * minor(0, c)).sum();
    det * minor(2, 2) < 0.0
}

/// The matrix of the list for a border box of `w` by `h` pixels. `None` for a list with a 3D step.
pub fn resolve(list: &[Func], w: f32, h: f32) -> Option<[f32; 6]> {
    let mut m = ID;
    for f in list {
        let step = f.flat(w, h)?;
        m = mul(m, step);
    }
    Some(m.map(|x| x as f32))
}

/// The matrix `m` about the point (`ox`, `oy`) of the border box: move the origin to (0, 0), apply `m`, move back. This is the matrix of a
/// box with `transform-origin: ox oy`. `m` is from `resolve`, which turns about the top left corner.
pub fn about(m: [f32; 6], ox: f32, oy: f32) -> [f32; 6] {
    let (ox, oy) = (f64::from(ox), f64::from(oy));
    let t = |x, y| [1.0, 0.0, 0.0, 1.0, x, y];
    mul(mul(t(ox, oy), m.map(f64::from)), t(-ox, -oy)).map(|x| x as f32)
}

/// What draws a box: `a b c d e f` as in CSS `matrix()`, then `g h i`. A point (x, y) goes to (x', y') / w with x' = a x + c y + e,
/// y' = b x + d y + f and w = g x + h y + i. All but the boxes in 3D have 0, 0 and 1 there.
pub type Mat = [f32; 9];

/// Has `m` no part that makes far things small?
#[inline]
pub fn is_flat(m: &Mat) -> bool {
    m[6] == 0.0 && m[7] == 0.0 && m[8] == 1.0
}

/// Is the 2x2 part of `m` a turn by a quarter, a half or three quarters, or a flip, and not the identity? It is then one of the 7 matrices that
/// have a `1` or a `-1` in each row and each column and `0` elsewhere. Each pixel of the box goes to one pixel, with no resampling.
/// (`rotate(0)` and `scale(1)` are the identity: they are a plain move.)
pub fn is_turn(m: Mat) -> bool {
    let [a, b, c, d, ..] = m;
    if !is_flat(&m) {
        return false;
    }
    let straight = b == 0.0 && c == 0.0 && a.abs() == 1.0 && d.abs() == 1.0;
    let across = a == 0.0 && d == 0.0 && b.abs() == 1.0 && c.abs() == 1.0;
    (straight && (a, d) != (1.0, 1.0)) || across
}

/// The matrix `m` of a box that has moved by (`x`, `y`) since. The move is in whole pixels for a turn or a flip, so that each pixel goes to a pixel.
pub fn carried(mut m: Mat, x: f32, y: f32) -> Mat {
    if (x, y) != (0.0, 0.0) {
        let to = |x, y| [1.0, 0.0, 0.0, 1.0, x, y, 0.0, 0.0, 1.0];
        m = mul_mat(&to(x, y), &mul_mat(&m, &to(-x, -y)));
    }
    if is_turn(m) {
        (m[4], m[5]) = (m[4].round(), m[5].round());
    }
    m
}

/// The point (`x`, `y`) under `m`.
pub fn apply(m: Mat, x: f32, y: f32) -> (f32, f32) {
    let p = (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    if is_flat(&m) {
        return p;
    }
    let w = m[6] * x + m[7] * y + m[8];
    // A point behind the reader is nowhere.
    if w <= 0.0 { (f32::MAX, f32::MAX) } else { (p.0 / w, p.1 / w) }
}

/// `a * b`: `b` first, then `a`.
pub fn mul_mat(a: &Mat, b: &Mat) -> Mat {
    let at = |m: &Mat, r: usize, c: usize| f64::from(if r < 2 { m[c * 2 + r] } else { m[6 + c] });
    let e = |r, c| (0..3).map(|k| at(a, r, k) * at(b, k, c)).sum::<f64>();
    let i = e(2, 2);
    let i = if i == 0.0 { 1.0 } else { i };
    [e(0, 0), e(1, 0), e(0, 1), e(1, 1), e(0, 2), e(1, 2), e(2, 0), e(2, 1), e(2, 2)].map(|x| (x / i) as f32)
}

/// The matrix that undoes `m`, or `None` when it cannot be undone (`scale(0)`).
pub fn invert(m: Mat) -> Option<Mat> {
    let [a, b, c, d, e, f, g, h, i] = m.map(f64::from);
    if !is_flat(&m) {
        let det = det3([a, b, g, c, d, h, e, f, i]);
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        // Not divided by its last number: the third part of a point is then 1 / w of the way there, and its sign says on which side it is.
        let m = [d * i - f * h, f * g - b * i, e * h - c * i, a * i - e * g, c * f - e * d, e * b - a * f, b * h - d * g, c * g - a * h, a * d - b * c];
        return Some(m.map(|x| (x / det) as f32));
    }
    let det = a * d - b * c;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
    Some([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f), 0.0, 0.0, 1.0].map(|x| x as f32))
}

/// The box `[x0, y0, x1, y1]` of the four corners of the box `r` under `m`.
pub fn bounds(m: Mat, r: [f32; 4]) -> [f32; 4] {
    let mut out = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    if !is_flat(&m) {
        // Only the part in front of the reader: the corners there, and the points where a side goes behind.
        const NEAR: f32 = 0.01;
        let c = [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])];
        let w = c.map(|(x, y)| m[6] * x + m[7] * y + m[8] - NEAR);
        let mut add = |(x, y): (f32, f32)| {
            let (x, y) = apply(m, x, y);
            out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
        };
        for i in 0..4 {
            let j = (i + 1) % 4;
            if w[i] >= 0.0 {
                add(c[i]);
            }
            if (w[i] >= 0.0) != (w[j] >= 0.0) {
                let t = w[i] / (w[i] - w[j]);
                add((c[i].0 + (c[j].0 - c[i].0) * t, c[i].1 + (c[j].1 - c[i].1) * t));
            }
        }
        return if out[0] <= out[2] { out.map(|v| v.clamp(-1e7, 1e7)) } else { [0.0; 4] };
    }
    for (x, y) in [(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])] {
        let (x, y) = apply(m, x, y);
        out = [out[0].min(x), out[1].min(y), out[2].max(x), out[3].max(y)];
    }
    out
}

/// The origin of a box of `w` by `h` as `(x, y)` pixels from its corner: the value of `transform-origin` (a keyword `center`, or a `Grid::Origin`).
pub fn origin(o: Option<(Length, Length)>, w: f32, h: f32) -> (f32, f32) {
    let px = |l: Length, of: f32| match l {
        Length::Px(x) => x,
        Length::Percent(p) => p * of / 100.0,
        Length::Calc(i) => crate::calc::listed_at(i, of),
        _ => of / 2.0,
    };
    o.map_or((w / 2.0, h / 2.0), |(x, y)| (px(x, w), px(y, h)))
}

/// `sin` and `cos` of an angle in degrees. A multiple of 90 is exact (Chrome writes `0`, not `6.12323e-17`).
fn sin_cos(deg: f64) -> (f64, f64) {
    if deg % 90.0 == 0.0 {
        return match (deg / 90.0).rem_euclid(4.0) as u8 {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        };
    }
    deg.to_radians().sin_cos()
}

/// An angle as degrees: `45deg`, `0.5turn`, `1rad`, `100grad`, or a bare `0`.
fn angle(t: &str) -> Option<f64> {
    let t = t.trim().to_ascii_lowercase();
    let (n, k) = if let Some(n) = t.strip_suffix("deg") {
        (n, 1.0)
    } else if let Some(n) = t.strip_suffix("grad") {
        (n, 0.9)
    } else if let Some(n) = t.strip_suffix("rad") {
        (n, 180.0 / std::f64::consts::PI)
    } else if let Some(n) = t.strip_suffix("turn") {
        (n, 360.0)
    } else if t == "0" {
        return Some(0.0);
    } else {
        return None;
    };
    n.parse::<f64>().ok().map(|v| v * k).filter(|v| v.is_finite())
}

fn number(t: &str) -> Option<f64> {
    t.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn rotate(deg: f64) -> [f64; 6] {
    let (s, c) = sin_cos(deg);
    [c, s, -s, c, 0.0, 0.0]
}

/// One function with its arguments (the text between the commas), or `None` when the name or the arguments are not good. `len` reads
/// a length, a percent or `0`.
pub fn function(name: &str, args: &[&str], len: &mut dyn FnMut(&str) -> Option<Length>) -> Option<Func> {
    let zero = Length::Px(0.0);
    let flat = |m: [f64; 6]| Some(Func::Matrix(m.map(|x| x as f32)));
    let nums = |n: usize| -> Option<Vec<f64>> { (args.len() == n).then(|| args.iter().map(|a| number(a)).collect::<Option<Vec<_>>>()).flatten() };
    let none = Func::Translate(zero, zero);
    let deep = |m: Solid| Some(Func::Solid(Box::new(m.map(|x| x as f32))));
    let size = |x: f64, y: f64, z: f64| if z == 1.0 { flat([x, 0.0, 0.0, y, 0.0, 0.0]) } else { deep([x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 0.0, z, 0.0, 0.0, 0.0, 0.0, 1.0]) };
    match (name, args.len()) {
        ("translatex", 1) => Some(Func::Translate(len(args[0])?, zero)),
        ("translatey", 1) => Some(Func::Translate(zero, len(args[0])?)),
        ("translate", 1) => Some(Func::Translate(len(args[0])?, zero)),
        ("translate", 2) => Some(Func::Translate(len(args[0])?, len(args[1])?)),
        ("translatez", 1) => match len(args[0])? {
            Length::Percent(_) => None,
            z => Some(if z == zero { none } else { Func::Deep(z) }),
        },
        // `values.rs` reads the z on its own.
        ("translate3d", 3) => (!matches!(len(args[2])?, Length::Percent(_))).then_some(Func::Translate(len(args[0])?, len(args[1])?)),
        ("scale", 1) => nums(1).and_then(|n| flat([n[0], 0.0, 0.0, n[0], 0.0, 0.0])),
        ("scale", 2) => nums(2).and_then(|n| flat([n[0], 0.0, 0.0, n[1], 0.0, 0.0])),
        ("scalex", 1) => nums(1).and_then(|n| flat([n[0], 0.0, 0.0, 1.0, 0.0, 0.0])),
        ("scaley", 1) => nums(1).and_then(|n| flat([1.0, 0.0, 0.0, n[0], 0.0, 0.0])),
        ("scalez", 1) => nums(1).and_then(|n| size(1.0, 1.0, n[0])),
        ("scale3d", 3) => nums(3).and_then(|n| size(n[0], n[1], n[2])),
        ("rotate" | "rotatez", 1) => Some(Func::Turn(angle(args[0])?)),
        ("rotatex" | "rotatey", 1) => match angle(args[0])? {
            a if a % 360.0 == 0.0 => Some(none),
            a => deep(turn(if name == "rotatex" { (1.0, 0.0, 0.0) } else { (0.0, 1.0, 0.0) }, a)),
        },
        ("rotate3d", 4) => {
            let (x, y, z) = (number(args[0])?, number(args[1])?, number(args[2])?);
            let deg = angle(args[3])?;
            if x == 0.0 && y == 0.0 && z != 0.0 { Some(Func::Turn(deg * z.signum())) } else { deep(turn((x, y, z), deg)) }
        }
        ("skew", 1) => flat([1.0, 0.0, sin_cos_tan(angle(args[0])?)?, 1.0, 0.0, 0.0]),
        ("skew", 2) => flat([1.0, sin_cos_tan(angle(args[1])?)?, sin_cos_tan(angle(args[0])?)?, 1.0, 0.0, 0.0]),
        ("skewx", 1) => flat([1.0, 0.0, sin_cos_tan(angle(args[0])?)?, 1.0, 0.0, 0.0]),
        ("skewy", 1) => flat([1.0, sin_cos_tan(angle(args[0])?)?, 0.0, 1.0, 0.0, 0.0]),
        ("matrix", 6) => nums(6).and_then(|n| flat([n[0], n[1], n[2], n[3], n[4], n[5]])),
        ("matrix3d", 16) => nums(16).map(|n| {
            // Flat when z does not take part: the third row and column are the identity, and w is 1.
            let flat3 = [(2, 0.0), (3, 0.0), (6, 0.0), (7, 0.0), (8, 0.0), (9, 0.0), (10, 1.0), (11, 0.0), (14, 0.0), (15, 1.0)];
            if flat3.iter().all(|&(i, v)| n[i] == v) { Func::Matrix([n[0], n[1], n[4], n[5], n[12], n[13]].map(|x| x as f32)) } else { Func::Solid(Box::new(std::array::from_fn(|i| n[i] as f32))) }
        }),
        ("perspective", 1) if args[0].trim().eq_ignore_ascii_case("none") => Some(none),
        ("perspective", 1) => match len(args[0])? {
            Length::Percent(_) => None,
            d if len_value(d) < 0.0 => None,
            d => Some(Func::Perspective(d)),
        },
        _ => None,
    }
}

/// The list as functions that `function` reads again, with its angles and percents: what a transition mixes.
pub fn list_text(list: &[Func]) -> String {
    let len = |l: &Length| match l {
        Length::Px(x) => format!("{x}px"),
        Length::Percent(p) => format!("{p}%"),
        _ => "0px".to_string(),
    };
    let sum = |l: &Linear| if l.pct() == 0.0 { format!("{}px", l.px()) } else { format!("calc({}% + {}px)", l.pct(), l.px()) };
    let step = |f: &Func| match f {
        Func::Translate(x, y) => format!("translate({}, {})", len(x), len(y)),
        Func::Sum(l) => format!("translate({}, {})", sum(&l[0]), sum(&l[1])),
        Func::Matrix(m) => format!("matrix({})", m.map(|x| x.to_string()).join(", ")),
        Func::Turn(d) => format!("rotate({d}deg)"),
        Func::Deep(z) => format!("translateZ({})", len(z)),
        Func::Perspective(d) => format!("perspective({})", len(d)),
        Func::Solid(m) => format!("matrix3d({})", m.map(|x| x.to_string()).join(", ")),
    };
    list.iter().map(step).collect::<Vec<_>>().join(" ")
}

/// `tan` of an angle in degrees, or `None` when it is not finite (`skew(90deg)`).
fn sin_cos_tan(deg: f64) -> Option<f64> {
    let (s, c) = sin_cos(deg);
    (c != 0.0).then(|| s / c)
}

/// Join the neighbors that are matrices. A list of many steps with no percent is one matrix.
pub fn fold(list: Vec<Func>) -> Vec<Func> {
    let mut out: Vec<Func> = Vec::with_capacity(list.len());
    for f in list {
        match (out.last_mut(), &f) {
            (Some(Func::Matrix(a)), Func::Matrix(b)) => *a = mul(a.map(f64::from), b.map(f64::from)).map(|x| x as f32),
            (Some(Func::Translate(Length::Px(ax), Length::Px(ay))), &Func::Translate(Length::Px(bx), Length::Px(by))) => {
                *ax += bx;
                *ay += by;
            }
            _ => out.push(f),
        }
    }
    out
}

/// A number as Chrome writes it in a transform: 6 significant digits, no trailing zeros, no `-0`; `1.23457e+06` and `1e-05` for a number
/// that needs the exponent (it is below 1e-4 (`%g`) or has more than 6 digits before the point).
pub fn num(n: f32) -> String {
    let v = f64::from(n);
    if v == 0.0 {
        return "0".into();
    }
    let s = format!("{v:.5e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..6).contains(&exp) {
        let t = format!("{v:.*}", (5 - exp).clamp(0, 30) as usize);
        return if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').into() } else { t };
    }
    let mant = if mant.contains('.') { mant.trim_end_matches('0').trim_end_matches('.') } else { mant };
    format!("{mant}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
}

/// `matrix(a, b, c, d, e, f)`.
pub fn text(m: [f32; 6]) -> String {
    format!("matrix({}, {}, {}, {}, {}, {})", num(m[0]), num(m[1]), num(m[2]), num(m[3]), num(m[4]), num(m[5]))
}

#[cfg(test)]
mod solid_tests {
    use super::*;

    #[test]
    fn a_plane_in_space_goes_to_the_screen_and_back() {
        // The far side of the box is smaller.
        let m = project(&mul_solid(&perspective(100.0), &turn((0.0, 1.0, 0.0), 60.0)));
        let (near, far) = (apply(m, -20.0, 10.0), apply(m, 20.0, 10.0));
        assert!((far.1 - 10.0 / (1.0 + 20.0 * 0.866_025_4 / 100.0)).abs() < 1e-3 && near.1 > 10.0, "{near:?} {far:?}");
        let back = invert(m).unwrap();
        for p in [near, far] {
            let q = apply(back, p.0, p.1);
            assert!((q.1 - 10.0).abs() < 1e-3 && (q.0.abs() - 20.0).abs() < 1e-3, "{q:?}");
        }
        // Far from the left edge, the origin of the page is behind the reader: the box itself is still in front.
        let far = project(&about_solid(&mul_solid(&perspective(100.0), &turn((0.0, 1.0, 0.0), 40.0)), (500.0, 0.0, 0.0)));
        let b = bounds(far, [480.0, 0.0, 520.0, 10.0]);
        assert!(b[0] > 470.0 && b[2] < 530.0 && b[2] > b[0], "{b:?}");
        assert!(!shows_back(&turn((0.0, 1.0, 0.0), 60.0)) && shows_back(&turn((0.0, 1.0, 0.0), 120.0)));
        assert!(!shows_back(&lift([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0])));
        let two = mul_mat(&back, &m);
        assert!(two.iter().zip([1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]).all(|(a, b)| (a - b).abs() < 1e-4), "{two:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn len(t: &str) -> Option<Length> {
        let t = t.trim();
        if t == "0" {
            Some(Length::Px(0.0))
        } else if let Some(p) = t.strip_suffix('%') {
            p.parse().ok().map(Length::Percent)
        } else {
            t.strip_suffix("px")?.parse().ok().map(Length::Px)
        }
    }

    fn list(src: &[(&str, &[&str])]) -> Vec<Func> {
        fold(src.iter().map(|(n, a)| function(n, a, &mut len).unwrap_or_else(|| panic!("{n}"))).collect())
    }

    // The expected texts are from Chrome 14x (headless `getComputedStyle(el).transform` on a 100px by 200px box).
    fn chrome(src: &[(&str, &[&str])]) -> String {
        text(resolve(&list(src), 100.0, 200.0).unwrap())
    }

    #[test]
    fn matrices_as_chrome_writes_them() {
        assert_eq!(chrome(&[("rotate", &["90deg"])]), "matrix(0, 1, -1, 0, 0, 0)");
        assert_eq!(chrome(&[("rotate", &["180deg"])]), "matrix(-1, 0, 0, -1, 0, 0)");
        assert_eq!(chrome(&[("rotate", &["0.25turn"])]), "matrix(0, 1, -1, 0, 0, 0)");
        assert_eq!(chrome(&[("scale", &["2"])]), "matrix(2, 0, 0, 2, 0, 0)");
        assert_eq!(chrome(&[("scale", &["0.5", "2"])]), "matrix(0.5, 0, 0, 2, 0, 0)");
        assert_eq!(chrome(&[("scalex", &["-1"])]), "matrix(-1, 0, 0, 1, 0, 0)");
        assert_eq!(chrome(&[("translate", &["0", "0"])]), "matrix(1, 0, 0, 1, 0, 0)");
        assert_eq!(chrome(&[("translatey", &["50%"])]), "matrix(1, 0, 0, 1, 0, 100)");
        assert_eq!(chrome(&[("translatex", &["10px"]), ("rotate", &["45deg"])]), "matrix(0.707107, 0.707107, -0.707107, 0.707107, 10, 0)");
        assert_eq!(chrome(&[("skewx", &["45deg"])]), "matrix(1, 0, 1, 1, 0, 0)");
        assert_eq!(chrome(&[("matrix", &["1", "2", "3", "4", "5", "6"])]), "matrix(1, 2, 3, 4, 5, 6)");
        assert_eq!(chrome(&[("rotate", &["30deg"]), ("translate", &["10px", "0"])]), "matrix(0.866025, 0.5, -0.5, 0.866025, 8.66025, 5)");
        assert_eq!(chrome(&[("translate", &["50%", "50%"]), ("rotate", &["90deg"])]), "matrix(0, 1, -1, 0, 50, 100)");
        // A percent after a turn: the width goes to the y of the move.
        assert_eq!(chrome(&[("rotate", &["90deg"]), ("translate", &["50%", "0"])]), "matrix(0, 1, -1, 0, 0, 50)");
        assert_eq!(chrome(&[("translatex", &["1234567px"])]), "matrix(1, 0, 0, 1, 1.23457e+06, 0)");
        assert_eq!(chrome(&[("translatex", &["0.00001px"])]), "matrix(1, 0, 0, 1, 1e-05, 0)");
    }

    #[test]
    fn solid_steps() {
        assert_eq!(resolve(&list(&[("rotatex", &["30deg"])]), 1.0, 1.0), None);
        assert_eq!(resolve(&list(&[("perspective", &["100px"])]), 1.0, 1.0), None);
        assert_eq!(resolve(&list(&[("translatez", &["3px"])]), 1.0, 1.0), None);
        // From Chrome: `perspective(100px) rotateY(90deg)`, `rotate3d(1, 1, 0, 180deg)`.
        assert_eq!(solid_text(&solid(&list(&[("perspective", &["100px"]), ("rotatey", &["90deg"])]), 1.0, 1.0)), "matrix3d(0, 0, -1, 0.01, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1)");
        assert_eq!(solid_text(&solid(&list(&[("rotate3d", &["1", "1", "0", "180deg"])]), 1.0, 1.0)), "matrix3d(0, 1, 0, 0, 1, 0, 0, 0, 0, 0, -1, 0, 0, 0, 0, 1)");
        // A neutral z is 2D.
        assert_eq!(text(resolve(&list(&[("translate3d", &["1px", "2px", "0"])]), 1.0, 1.0).unwrap()), "matrix(1, 0, 0, 1, 1, 2)");
        assert_eq!(text(resolve(&list(&[("rotatex", &["0deg"])]), 1.0, 1.0).unwrap()), "matrix(1, 0, 0, 1, 0, 0)");
    }
}
