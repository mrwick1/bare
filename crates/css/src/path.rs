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
        let start = self.i;
        let at = |s: &Self, i: usize| s.s.get(i).copied().unwrap_or(0);
        if matches!(at(self, self.i), b'+' | b'-') {
            self.i += 1;
        }
        let digits = |s: &mut Self| {
            let from = s.i;
            while at(s, s.i).is_ascii_digit() {
                s.i += 1;
            }
            s.i > from
        };
        let int = digits(self);
        let mut frac = false;
        if at(self, self.i) == b'.' {
            self.i += 1;
            frac = digits(self);
        }
        if !int && !frac {
            self.i = start;
            return None;
        }
        if matches!(at(self, self.i), b'e' | b'E') {
            let save = self.i;
            self.i += 1;
            if matches!(at(self, self.i), b'+' | b'-') {
                self.i += 1;
            }
            if !digits(self) {
                self.i = save;
            }
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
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

/// The polylines of a path, a lone point too. `each` gets them after each segment: the last point is then a vertex (a place for a marker).
pub fn segments<M: GeometryMath>(d: &str, s: f32, mut each: impl FnMut(&[Sub])) -> Vec<Sub> {
    let mut sc = Scan { s: d.as_bytes(), i: 0 };
    let mut subs: Vec<Sub> = Vec::new();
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
        let done = (|| {
            match kind {
                b'm' | b'l' => {
                    let p = (sc.num()? + ox, sc.num()? + oy);
                    if kind == b'm' {
                        subs.push(Sub { pts: vec![p], closed: false });
                        start = p;
                        cmd = if c == b'm' { b'l' } else { b'L' };
                    } else {
                        cur_sub(&mut subs, cur).pts.push(p);
                    }
                    cur = p;
                }
                b'h' | b'v' => {
                    let v = sc.num()?;
                    cur = if kind == b'h' { (v + ox, cur.1) } else { (cur.0, v + oy) };
                    cur_sub(&mut subs, cur).pts.push(cur);
                }
                b'c' | b's' => {
                    let c1 = if kind == b'c' { (sc.num()? + ox, sc.num()? + oy) } else if matches!(prev, b'c' | b's') { (2.0 * cur.0 - ctl.0, 2.0 * cur.1 - ctl.1) } else { cur };
                    let (c2, p) = ((sc.num()? + ox, sc.num()? + oy), (sc.num()? + ox, sc.num()? + oy));
                    cubic::<M>(&mut cur_sub(&mut subs, cur).pts, cur, c1, c2, p, s);
                    (ctl, cur) = (c2, p);
                }
                b'q' | b't' => {
                    let q = if kind == b'q' { (sc.num()? + ox, sc.num()? + oy) } else if matches!(prev, b'q' | b't') { (2.0 * cur.0 - ctl.0, 2.0 * cur.1 - ctl.1) } else { cur };
                    let p = (sc.num()? + ox, sc.num()? + oy);
                    quad::<M>(&mut cur_sub(&mut subs, cur).pts, cur, q, p, s);
                    (ctl, cur) = (q, p);
                }
                b'a' => {
                    let (rx, ry, rot) = (sc.num()?, sc.num()?, sc.num()?);
                    let (large, sweep) = (sc.flag()?, sc.flag()?);
                    let p = (sc.num()? + ox, sc.num()? + oy);
                    arc::<M>(&mut cur_sub(&mut subs, cur).pts, cur, (rx, ry, rot, large, sweep), p, s);
                    cur = p;
                }
                b'z' => {
                    if let Some(last) = subs.last_mut() {
                        last.closed = true;
                    }
                    cur = start;
                }
                _ => return None,
            }
            Some(())
        })();
        if done.is_none() {
            break;
        }
        prev = kind;
        each(&subs);
    }
    subs
}

/// The polyline that a segment is added to: the open one at the end, or a new one at the current point (after a `Z`).
fn cur_sub(subs: &mut Vec<Sub>, cur: (f32, f32)) -> &mut Sub {
    if subs.last().is_none_or(|l| l.closed) {
        subs.push(Sub { pts: vec![cur], closed: false });
    }
    subs.last_mut().expect("one polyline")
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
