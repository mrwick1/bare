//! The basic shapes of `clip-path`, `shape-outside` and `offset-path` as polygons.

use crate::path::{GeometryMath, NativeMath, Sub, arc, path};
use crate::rare::{Atom, place};

/// The boxes of an element that a shape can be placed in, each `[x0, y0, x1, y1]`.
#[derive(Debug, Clone, Copy)]
pub struct Boxes {
    pub border: [f32; 4],
    pub padding: [f32; 4],
    pub content: [f32; 4],
    pub margin: [f32; 4],
}

impl Boxes {
    /// The box that a word names. The boxes of SVG are the nearest ones of CSS.
    fn named(&self, w: &str) -> Option<[f32; 4]> {
        Some(match w {
            "border-box" | "stroke-box" | "view-box" => self.border,
            "padding-box" => self.padding,
            "content-box" | "fill-box" => self.content,
            "margin-box" => self.margin,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Outline {
    pub subs: Vec<Sub>,
    pub evenodd: bool,
}

impl Outline {
    /// Is the point inside?
    pub fn holds(&self, p: (f32, f32)) -> bool {
        let mut w = 0;
        for s in &self.subs {
            for (i, &a) in s.pts.iter().enumerate() {
                let b = s.pts[(i + 1) % s.pts.len()];
                let side = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
                if a.1 <= p.1 && b.1 > p.1 && side > 0.0 {
                    w += 1;
                } else if a.1 > p.1 && b.1 <= p.1 && side < 0.0 {
                    w -= 1;
                }
            }
        }
        if self.evenodd { w & 1 != 0 } else { w != 0 }
    }

    /// The box around all the points.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        self.subs.iter().flat_map(|s| &s.pts).fold(None, |b: Option<[f32; 4]>, &(x, y)| Some(b.map_or([x, y, x, y], |b| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])))
    }

    /// The points with the contours apart by a NaN point, for a polygon fill.
    pub fn points(&self) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        for s in self.subs.iter().filter(|s| s.pts.len() > 1) {
            if !out.is_empty() {
                out.push((f32::NAN, f32::NAN));
            }
            out.extend_from_slice(&s.pts);
        }
        out
    }
}

/// The shape of a value: a function, a box, or both. The box alone is `first` when the value names none. `None` for an address or a picture.
pub fn outline(list: &[Atom], boxes: &Boxes, first: [f32; 4]) -> Option<Outline> {
    let area = list.iter().find_map(|a| boxes.named(a.word())).unwrap_or(first);
    let shape = list.iter().find_map(|a| if let Atom::Func(n, v) = a { Some((&**n, &v[..])) } else { None });
    let one = |pts: Vec<(f32, f32)>| Some(Outline { subs: vec![Sub { pts, closed: true }], evenodd: false });
    let Some((name, v)) = shape else {
        return list.iter().any(|a| boxes.named(a.word()).is_some()).then(|| Outline { subs: vec![Sub { pts: rounded(area, [0.0; 8]), closed: true }], evenodd: false });
    };
    let [x0, y0, x1, y1] = area;
    let (w, h) = (x1 - x0, y1 - y0);
    match name {
        "inset" | "rect" | "xywh" => {
            let cut = v.iter().position(|a| a.word().eq_ignore_ascii_case("round")).unwrap_or(v.len());
            let s = &v[..cut];
            let at = |i: usize| match s.len() {
                1 => &s[0],
                2 => &s[i % 2],
                3 => &s[if i == 3 { 1 } else { i }],
                _ => &s[i],
            };
            let r = match name {
                "inset" => [x0 + at(3).px(w)?, y0 + at(0).px(h)?, x1 - at(1).px(w)?, y1 - at(2).px(h)?],
                "rect" => [x0 + at(3).px(w).unwrap_or(0.0), y0 + at(0).px(h).unwrap_or(0.0), x0 + at(1).px(w).unwrap_or(w), y0 + at(2).px(h).unwrap_or(h)],
                _ => [x0 + at(0).px(w)?, y0 + at(1).px(h)?, x0 + at(0).px(w)? + at(2).px(w)?, y0 + at(1).px(h)? + at(3).px(h)?],
            };
            if r[2] <= r[0] || r[3] <= r[1] {
                return Some(Outline { subs: Vec::new(), evenodd: false });
            }
            one(rounded(r, corners(v.get(cut + 1..).unwrap_or(&[]), (w, h))))
        }
        "circle" | "ellipse" => {
            let cut = v.iter().position(|a| a.word().eq_ignore_ascii_case("at"));
            let (r, at) = cut.map_or((v, &[][..]), |i| (&v[..i], &v[i + 1..]));
            let of = |(a, far): (Atom, bool), base: f32| a.px(base).map_or(base / 2.0, |v| if far { base - v } else { v });
            let (cx, cy) = place(at).map_or((w / 2.0, h / 2.0), |[x, y]| (of(x, w), of(y, h)));
            let (near, far) = ((cx.abs().min((w - cx).abs()), cy.abs().min((h - cy).abs())), (cx.abs().max((w - cx).abs()), cy.abs().max((h - cy).abs())));
            let (rx, ry) = if name == "circle" {
                let r = match r.first() {
                    Some(a) if a.word().eq_ignore_ascii_case("farthest-side") => far.0.max(far.1),
                    Some(a) if a.word().is_empty() => a.px((w * w + h * h).sqrt() / std::f32::consts::SQRT_2)?,
                    _ => near.0.min(near.1),
                };
                (r, r)
            } else {
                let side = |a: Option<&Atom>, near: f32, far: f32, base: f32| match a {
                    Some(a) if a.word().eq_ignore_ascii_case("farthest-side") => Some(far),
                    Some(a) if a.word().is_empty() => a.px(base),
                    _ => Some(near),
                };
                (side(r.first(), near.0, far.0, w)?, side(r.get(1), near.1, far.1, h)?)
            };
            if rx <= 0.0 || ry <= 0.0 {
                return Some(Outline { subs: Vec::new(), evenodd: false });
            }
            // From the top, clockwise: `offset-path` starts there.
            let n = ((rx.max(ry) * 3.0) as usize).clamp(24, 360);
            one((0..n).map(|i| {
                let (s, c) = NativeMath::sin_cos(std::f32::consts::TAU * i as f32 / n as f32);
                (x0 + cx + rx * s, y0 + cy - ry * c)
            }).collect())
        }
        "polygon" => {
            let evenodd = v.first().is_some_and(|a| a.word().eq_ignore_ascii_case("evenodd"));
            let pts = v.split(|a| *a == Atom::Comma).filter_map(|p| match p {
                [x, y] => Some((x0 + x.px(w)?, y0 + y.px(h)?)),
                _ => None,
            });
            Some(Outline { subs: vec![Sub { pts: pts.collect(), closed: true }], evenodd })
        }
        "path" => {
            let evenodd = v.first().is_some_and(|a| a.word().eq_ignore_ascii_case("evenodd"));
            let d = v.iter().find_map(|a| if let Atom::Str(s) = a { Some(s) } else { None })?;
            let mut subs = path::<NativeMath>(d, 1.0);
            subs.iter_mut().flat_map(|s| &mut s.pts).for_each(|p| *p = (p.0 + x0, p.1 + y0));
            Some(Outline { subs, evenodd })
        }
        _ => None,
    }
}

/// The eight radii (as `Shape::rad` of paint) of `a b c d / e f g h`, with one to four values on each side of the slash.
fn corners(v: &[Atom], (w, h): (f32, f32)) -> [f32; 8] {
    let mut halves = v.split(|a| *a == Atom::Slash);
    let across = halves.next().unwrap_or(&[]);
    let down = halves.next().unwrap_or(across);
    let of = |l: &[Atom], i: usize, base: f32| {
        let k = match (l.len(), i) {
            (0, _) => return 0.0,
            (1, _) => 0,
            (2, i) => i % 2,
            (3, 3) => 1,
            (_, i) => i,
        };
        l[k].px(base).unwrap_or(0.0).max(0.0)
    };
    std::array::from_fn(|i| if i % 2 == 0 { of(across, i / 2, w) } else { of(down, i / 2, h) })
}

/// The corners of the box `r`, clockwise from the top left, with round ones for the radii `q`.
pub fn rounded(r: [f32; 4], mut q: [f32; 8]) -> Vec<(f32, f32)> {
    let [x0, y0, x1, y1] = r;
    if q.iter().all(|&v| v <= 0.0) {
        return vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    }
    let fit = [(0, 2, x1 - x0), (6, 4, x1 - x0), (1, 7, y1 - y0), (3, 5, y1 - y0)].iter().fold(1.0f32, |f, &(a, b, side)| f.min(side / (q[a] + q[b]).max(1e-6)));
    q = q.map(|v| v * fit);
    let mut pts = vec![(x0 + q[0], y0)];
    let sides = [
        ((x1 - q[2], y0), (x1, y0 + q[3]), (q[2], q[3])),
        ((x1, y1 - q[5]), (x1 - q[4], y1), (q[4], q[5])),
        ((x0 + q[6], y1), (x0, y1 - q[7]), (q[6], q[7])),
        ((x0, y0 + q[1]), (x0 + q[0], y0), (q[0], q[1])),
    ];
    for (from, to, (rx, ry)) in sides {
        pts.push(from);
        arc::<NativeMath>(&mut pts, from, (rx, ry, 0.0, false, true), to, 1.0);
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Length;

    #[test]
    fn a_shape_holds_the_points_inside_it() {
        let b = [0.0, 0.0, 100.0, 50.0];
        let boxes = Boxes { border: b, padding: b, content: [10.0, 10.0, 90.0, 40.0], margin: b };
        let px = |x| Atom::Len(Length::Px(x));
        let holds = |l: &[Atom], p| outline(l, &boxes, b).unwrap().holds(p);
        let inset = [Atom::Func("inset".into(), vec![px(10.0), px(20.0)])];
        assert!(holds(&inset, (50.0, 25.0)) && !holds(&inset, (10.0, 25.0)) && !holds(&inset, (50.0, 5.0)));
        let circle = [Atom::Func("circle".into(), vec![])];
        assert!(holds(&circle, (50.0, 2.0)) && !holds(&circle, (20.0, 25.0)));
        let half = [Atom::Func("polygon".into(), vec![px(0.0), px(0.0), Atom::Comma, px(100.0), px(0.0), Atom::Comma, px(0.0), px(50.0)])];
        assert!(holds(&half, (10.0, 10.0)) && !holds(&half, (90.0, 40.0)));
        let empty = [Atom::Func("inset".into(), vec![Atom::Len(Length::Percent(50.0))])];
        assert!(outline(&empty, &boxes, b).unwrap().points().is_empty());
        assert_eq!(outline(&[Atom::Word("content-box".into())], &boxes, b).unwrap().bounds(), Some([10.0, 10.0, 90.0, 40.0]));
    }
}
