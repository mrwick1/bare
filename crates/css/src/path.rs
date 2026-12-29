//! The polylines of a path: `d` of an SVG `<path>`, and `path()` of `clip-path`, `offset-path` and `shape-outside`.

/// Math used when flattening SVG shapes. The browser can supply its software math.
pub trait GeometryMath {
    fn sin(x:f32)->f32;
    fn cos(x:f32)->f32;
    fn sin_cos(x:f32)->(f32,f32);
    fn atan2(y:f32,x:f32)->f32;
    fn acos(x:f32)->f32;
    fn hypot(x:f32,y:f32)->f32;
}
pub struct NativeMath;
impl GeometryMath for NativeMath {
    fn sin(x:f32)->f32{x.sin()}
    fn cos(x:f32)->f32{x.cos()}
    fn sin_cos(x:f32)->(f32,f32){x.sin_cos()}
    fn atan2(y:f32,x:f32)->f32{y.atan2(x)}
    fn acos(x:f32)->f32{x.acos()}
    fn hypot(x:f32,y:f32)->f32{x.hypot(y)}
}

/// One polyline of a shape, in user units, and whether it is closed.
#[derive(Debug, Clone)]
pub struct Sub {
    pub pts: Vec<(f32, f32)>,
    pub closed: bool,
}

/// The number at the start of `s`, and how many bytes it has. Chrome adds up the digits of a path and of a `transform` in 32 bits, so its last bits are
/// not those of the nearest number, and they can say if an outline is convex.
pub fn number(s: &[u8]) -> Option<(f32, usize)> {
    let digits = |from: usize| s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let sign = usize::from(matches!(s.first(), Some(b'+' | b'-')));
    let mut end = sign + digits(sign);
    let (mut n, mut unit) = (0.0f32, 1.0f32);
    for c in s[sign..end].iter().rev() {
        n += unit * f32::from(c - b'0');
        unit *= 10.0;
    }
    let mut any = end > sign;
    if s.get(end) == Some(&b'.') {
        let len = digits(end + 1);
        let (mut part, mut unit) = (0.0f32, 1.0f32);
        for c in &s[end + 1..end + 1 + len] {
            unit *= 0.1;
            part += f32::from(c - b'0') * unit;
        }
        n += part;
        any |= len > 0;
        end += 1 + len;
    }
    if !any {
        return None;
    }
    if s[0] == b'-' {
        n = -n;
    }
    if matches!(s.get(end), Some(b'e' | b'E')) {
        let from = end + 1 + usize::from(matches!(s.get(end + 1), Some(b'+' | b'-')));
        let len = if from <= s.len() { digits(from) } else { 0 };
        if len > 0 {
            let power = std::str::from_utf8(&s[end + 1..from + len]).ok()?.parse::<f64>().ok()?;
            n *= 10f64.powf(power) as f32;
            end = from + len;
        }
    }
    Some((n, end))
}

/// Read numbers, flags and commands out of the text of a path.
struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}

impl Scan<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }

    fn num(&mut self) -> Option<f32> {
        self.skip();
        let (n, len) = number(&self.s[self.i..])?;
        self.i += len;
        Some(n)
    }

    /// An arc flag is one digit, with no separator needed after it.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let f = match self.s.get(self.i)? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.i += 1;
        Some(f)
    }

    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.s.get(self.i)?;
        c.is_ascii_alphabetic().then(|| {
            self.i += 1;
            c
        })
    }
}

/// The polylines of a path (`d`). A mistake ends the path: what came before it is drawn (SVG 2, "error handling").
pub fn path<M: GeometryMath>(d: &str, s: f32) -> Vec<Sub> {
    let mut subs = segments::<M>(d, s, |_| ());
    // A lone point (an `M` with nothing after it) draws nothing. A closed one (`M x y z`) draws a dot with a round or a square cap.
    subs.retain(|s| s.pts.len() > 1 || s.closed);
    subs
}

pub type Pt = (f32, f32);

/// One step of an outline. The current point is where the step before it ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verb {
    Move(Pt),
    Line(Pt),
    Quad(Pt, Pt),
    /// The weight of the middle point comes last: a part of an ellipse.
    Conic(Pt, Pt, f32),
    Cubic(Pt, Pt, Pt),
    /// The arc of an SVG path: `(rx, ry, rotation in degrees, large, sweep)` and its end.
    Arc((f32, f32, f32, bool, bool), Pt),
    /// Back to the point of the last `Move`.
    Close,
}

impl Verb {
    /// Where the step ends, but for `Close`.
    pub fn end(&self) -> Option<Pt> {
        match *self {
            Verb::Move(p) | Verb::Line(p) | Verb::Quad(_, p) | Verb::Conic(_, p, _) | Verb::Cubic(_, _, p) | Verb::Arc(_, p) => Some(p),
            Verb::Close => None,
        }
    }
}

/// The steps of a path (`d`). A mistake ends the path. After a `Close`, a step may come with no `Move` before it.
pub fn verbs(d: &str, mut each: impl FnMut(Verb)) {
    let mut sc = Scan { s: d.as_bytes(), i: 0 };
    let (mut cur, mut start, mut ctl) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), (0.0f32, 0.0f32));
    // The command that goes on if numbers follow, and the kind (in lowercase) of the segment before.
    let (mut cmd, mut prev) = (0u8, 0u8);
    loop {
        sc.skip();
        if sc.i >= sc.s.len() {
            break;
        }
        let c = match (sc.command(), cmd) {
            (Some(c), _) => c,
            (None, b'M') => b'L',
            (None, b'm') => b'l',
            (None, 0 | b'z' | b'Z') => break,
            (None, c) => c,
        };
        if cmd == 0 && !matches!(c, b'M' | b'm') {
            break;
        }
        cmd = c;
        let kind = c.to_ascii_lowercase();
        let (ox, oy) = if c.is_ascii_lowercase() { cur } else { (0.0, 0.0) };
        let step = (|| {
            Some(match kind {
                b'm' => {
                    start = (sc.num()? + ox, sc.num()? + oy);
                    Verb::Move(start)
                }
                b'l' => Verb::Line((sc.num()? + ox, sc.num()? + oy)),
                b'h' => Verb::Line((sc.num()? + ox, cur.1)),
                b'v' => Verb::Line((cur.0, sc.num()? + oy)),
                b'c' | b's' => {
                    let c1 = if kind == b'c' { (sc.num()? + ox, sc.num()? + oy) } else if matches!(prev, b'c' | b's') { (2.0 * cur.0 - ctl.0, 2.0 * cur.1 - ctl.1) } else { cur };
                    ctl = (sc.num()? + ox, sc.num()? + oy);
                    Verb::Cubic(c1, ctl, (sc.num()? + ox, sc.num()? + oy))
                }
                b'q' | b't' => {
                    ctl = if kind == b'q' { (sc.num()? + ox, sc.num()? + oy) } else if matches!(prev, b'q' | b't') { (2.0 * cur.0 - ctl.0, 2.0 * cur.1 - ctl.1) } else { cur };
                    Verb::Quad(ctl, (sc.num()? + ox, sc.num()? + oy))
                }
                b'a' => {
                    let r = (sc.num()?, sc.num()?, sc.num()?);
                    let (large, sweep) = (sc.flag()?, sc.flag()?);
                    Verb::Arc((r.0, r.1, r.2, large, sweep), (sc.num()? + ox, sc.num()? + oy))
                }
                b'z' => Verb::Close,
                _ => return None,
            })
        })();
        let Some(step) = step else { break };
        cur = step.end().unwrap_or(start);
        prev = kind;
        each(step);
    }
}

/// The polylines of a path, a lone point too. `each` gets them after each segment: the last point is then a vertex (a place for a marker).
pub fn segments<M: GeometryMath>(d: &str, s: f32, mut each: impl FnMut(&[Sub])) -> Vec<Sub> {
    let mut flat = Flat::default();
    verbs(d, |v| {
        flat.add::<M>(v, s);
        each(&flat.subs);
    });
    flat.subs
}

/// Outlines as polylines.
#[derive(Default)]
pub struct Flat {
    pub subs: Vec<Sub>,
    cur: Pt,
    start: Pt,
}

impl Flat {
    /// Add a step. `s`: pixels for each unit, to choose how many lines a curve needs.
    pub fn add<M: GeometryMath>(&mut self, v: Verb, s: f32) {
        match v {
            Verb::Move(p) => {
                self.subs.push(Sub { pts: vec![p], closed: false });
                (self.start, self.cur) = (p, p);
                return;
            }
            Verb::Close => {
                if let Some(last) = self.subs.last_mut() {
                    last.closed = true;
                }
                self.cur = self.start;
                return;
            }
            _ => {}
        }
        // The open polyline at the end, or a new one at the current point (after a `Close`).
        let from = self.cur;
        if self.subs.last().is_none_or(|l| l.closed) {
            self.subs.push(Sub { pts: vec![from], closed: false });
        }
        let out = &mut self.subs.last_mut().expect("one polyline").pts;
        match v {
            Verb::Line(p) => out.push(p),
            Verb::Quad(c, p) => quad::<M>(out, from, c, p, s),
            Verb::Cubic(a, b, p) => cubic::<M>(out, from, a, b, p, s),
            Verb::Arc(a, p) => arc::<M>(out, from, a, p, s),
            Verb::Conic(c, p, w) => {
                let n = ((M::hypot(c.0 - from.0, c.1 - from.1) + M::hypot(p.0 - c.0, p.1 - c.1)) * s / 1.5).ceil().clamp(4.0, 96.0) as usize;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let (a, b, c2) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t) * w, t * t);
                    let k = 1.0 / (a + b + c2);
                    out.push(((a * from.0 + b * c.0 + c2 * p.0) * k, (a * from.1 + b * c.1 + c2 * p.1) * k));
                }
            }
            Verb::Move(_) | Verb::Close => {}
        }
        self.cur = v.end().unwrap_or(from);
    }
}

/// The curves of an arc from `from` to `to`, as Skia cuts it (`SkPathBuilder::arcTo`): conics of a third of a turn at most.
pub fn arc_conics(from: Pt, (rx, ry, rot, large, sweep): (f32, f32, f32, bool, bool), to: Pt, mut each: impl FnMut(Verb)) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        return each(Verb::Line(to));
    }
    const SMALL: f32 = 1.0 / 4096.0;
    let snap = |v: f32| if v.abs() <= SMALL { 0.0 } else { v };
    let (sin, cos) = rot.to_radians().sin_cos();
    let (sin, cos) = (snap(sin), snap(cos));
    let half = ((from.0 - to.0) * 0.5, (from.1 - to.1) * 0.5);
    let mid = (cos * half.0 + sin * half.1, cos * half.1 - sin * half.0);
    let scale = mid.0 * mid.0 / (rx * rx) + mid.1 * mid.1 / (ry * ry);
    if scale > 1.0 {
        (rx, ry) = (rx * scale.sqrt(), ry * scale.sqrt());
    }
    // On a circle of radius 1.
    let (kx, ky) = (1.0 / rx, 1.0 / ry);
    let unit = |p: Pt| (kx * cos * p.0 + kx * sin * p.1, ky * cos * p.1 - ky * sin * p.0);
    let (a, b) = (unit(from), unit(to));
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let k = (1.0 / (dx * dx + dy * dy) - 0.25).max(0.0).sqrt() * if sweep == large { -1.0 } else { 1.0 };
    let (cx, cy) = ((a.0 + b.0) * 0.5 - dy * k, (a.1 + b.1) * 0.5 + dx * k);
    let mut start = (a.1 - cy).atan2(a.0 - cx);
    let mut turn = (b.1 - cy).atan2(b.0 - cx) - start;
    if turn < 0.0 && sweep {
        turn += std::f32::consts::TAU;
    } else if turn > 0.0 && !sweep {
        turn -= std::f32::consts::TAU;
    }
    if !(turn.abs() >= std::f32::consts::PI / 1e6) {
        return each(Verb::Line(to));
    }
    let n = (turn / (2.0 * std::f32::consts::PI / 3.0)).abs().ceil();
    let step = turn / n;
    let t = (0.5 * step).tan();
    let w = (0.5 + step.cos() * 0.5).sqrt();
    let whole = (std::f32::consts::FRAC_PI_2 - step.abs()).abs() <= SMALL && [rx, ry, to.0, to.1].iter().all(|v| v.fract() == 0.0);
    let back = |x: f32, y: f32| {
        let p = (cos * rx * x - sin * ry * y, sin * rx * x + cos * ry * y);
        if whole { ((p.0 + 0.5).floor(), (p.1 + 0.5).floor()) } else { p }
    };
    for i in 0..n as u32 {
        start += step;
        let (s, c) = (snap(start.sin()), snap(start.cos()));
        let end = (c + cx, s + cy);
        // The last point is the one of the path: no rounding.
        let last = if i + 1 == n as u32 { to } else { back(end.0, end.1) };
        each(Verb::Conic(back(end.0 + t * s, end.1 - t * c), last, w));
    }
}

fn cubic<M: GeometryMath>(out: &mut Vec<(f32, f32)>, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32), s: f32) {
    let d = |a: (f32, f32), b: (f32, f32)| M::hypot(a.0-b.0,a.1-b.1);
    let n = ((d(p0, p1) + d(p1, p2) + d(p2, p3)) * s / 1.5).ceil().clamp(4.0, 96.0) as usize;
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        let (a, b, c, e) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push((a * p0.0 + b * p1.0 + c * p2.0 + e * p3.0, a * p0.1 + b * p1.1 + c * p2.1 + e * p3.1));
    }
}

fn quad<M: GeometryMath>(out: &mut Vec<(f32, f32)>, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), s: f32) {
    let c1 = (p0.0 + 2.0 / 3.0 * (p1.0 - p0.0), p0.1 + 2.0 / 3.0 * (p1.1 - p0.1));
    let c2 = (p2.0 + 2.0 / 3.0 * (p1.0 - p2.0), p2.1 + 2.0 / 3.0 * (p1.1 - p2.1));
    cubic::<M>(out, p0, c1, c2, p2, s);
}

/// An elliptical arc from `from` to `to` (SVG 2, "implementation notes": endpoint to center). `(rx, ry, rotation in degrees, large, sweep)`.
pub fn arc<M: GeometryMath>(out: &mut Vec<(f32, f32)>, from: (f32, f32), (rx, ry, rot, large, sweep): (f32, f32, f32, bool, bool), to: (f32, f32), s: f32) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if from == to {
        return;
    }
    if rx == 0.0 || ry == 0.0 {
        out.push(to);
        return;
    }
    let (sin, cos) = M::sin_cos(rot.to_radians());
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let scale = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if scale > 1.0 {
        let k = scale.sqrt();
        (rx, ry) = (rx * k, ry * k);
    }
    let (rx2, ry2) = (rx * rx, ry * ry);
    let num = (rx2 * ry2 - rx2 * y1 * y1 - ry2 * x1 * x1).max(0.0);
    let coef = (num / (rx2 * y1 * y1 + ry2 * x1 * x1)).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cxp, cyp) = (coef * rx * y1 / ry, -coef * ry * x1 / rx);
    let (cx, cy) = (cos * cxp - sin * cyp + (from.0 + to.0) / 2.0, sin * cxp + cos * cyp + (from.1 + to.1) / 2.0);
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| M::atan2(ux * vy - uy * vx,ux * vx + uy * vy);
    let (ux, uy) = ((x1 - cxp) / rx, (y1 - cyp) / ry);
    let theta = angle(1.0, 0.0, ux, uy);
    let mut delta = angle(ux, uy, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }
    // A step that keeps a segment within 0.05 px of the curve.
    let r = rx.max(ry) * s;
    let step = if r > 0.05 { 2.0 * M::acos(1.0 - 0.05 / r) } else { 1.0 };
    let n = ((delta.abs() / step.max(0.02)).ceil() as usize).clamp(2, 256);
    for i in 1..n {
        let t = theta + delta * i as f32 / n as f32;
        let (px, py) = (rx * M::cos(t), ry * M::sin(t));
        out.push((cos * px - sin * py + cx, sin * px + cos * py + cy));
    }
    out.push(to);
}
