//! The outline of a shape as curves, and its place in pixels, as Chrome gives them to Skia: a fill and a line in one color are drawn from
//! these. The polygons of `shape` are for the rest: gradients, clips, masks, the hit test and the boxes.

use super::{Map, On, Stroke, attr, given_rect, points, round};
use crate::analytic::{Pt, Seg};
use crate::stroke::{self, Pen};
use bare_css::path::{Flat, NativeMath, Verb, arc_conics, verbs};
use bare_html::dom::NodeId;

/// How `Shape::Path` is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    /// Fill it. The outline turns one way: `convex`. `hull`: the first piece is not of the outline. It goes from the top left corner of the box
    /// around all control points to its bottom right one: the points of a conic can be outside those of the quads that draw it.
    Fill { evenodd: bool, convex: bool, hull: bool },
    /// An upright box: one `Seg::Line` goes from its top left corner to its bottom right one.
    Box,
    /// A line along the sides of such a box. The start of a second `Seg::Line` is its width across x and across y.
    Frame,
    /// A line of this width, at most 1 px, with a cap: 0 butt, 1 round, 2 square.
    Thin { width: f32 },
}

impl How {
    /// The width of a `Frame` across x and across y.
    pub(crate) fn wide(self, segs: &[Seg]) -> (f32, f32) {
        if self == How::Frame { segs[1].start() } else { (0.0, 0.0) }
    }

    /// The pieces that tell where the shape is.
    pub(crate) fn shown(self, segs: &[Seg]) -> &[Seg] {
        if matches!(self, How::Frame | How::Fill { hull: true, .. }) { &segs[..1] } else { segs }
    }

    /// The box of all pixels that the shape can touch: left, top, right, bottom.
    pub(crate) fn bounds(self, segs: &[Seg]) -> Option<[f32; 4]> {
        let wide = self.wide(segs);
        let edge = match self {
            How::Thin { .. } => 1.0,
            How::Frame => wide.0.max(wide.1).ceil(),
            _ => 0.0,
        };
        crate::analytic::bounds(self.shown(segs)).map(|b| [b[0] - edge, b[1] - edge, b[2] + edge, b[3] + edge])
    }
}

/// The outline of `node` in user units. `None`: it is not a shape.
pub(super) fn outline(on: &On<'_>, node: NodeId, name: &str) -> Option<Vec<Verb>> {
    let mut out = Vec::new();
    match name {
        "path" => verbs(attr(on.doc, node, "d").unwrap_or(""), |v| out.push(v)),
        "line" | "polyline" | "polygon" => {
            let pts = points(on, node, name);
            let mut pts = pts.into_iter();
            out.extend(pts.next().map(Verb::Move));
            out.extend(pts.map(Verb::Line));
            if name == "polygon" && !out.is_empty() {
                out.push(Verb::Close);
            }
        }
        "rect" => {
            if let Some((r, q)) = given_rect(on, node) {
                rect(&mut out, r, q);
            }
        }
        "circle" | "ellipse" => {
            let (cx, cy, rx, ry) = round(on, node, name);
            if rx > 0.0 && ry > 0.0 {
                stroke::circle(&mut out, (cx, cy), rx, ry);
            }
        }
        _ => return None,
    }
    Some(out)
}

/// The box `(x, y, w, h)` with the radii `(rx, ry)`, clockwise from the start of its top edge.
pub(super) fn rect(out: &mut Vec<Verb>, (x, y, w, h): (f32, f32, f32, f32), (rx, ry): (f32, f32)) {
    let (r, b) = (x + w, y + h);
    if rx <= 0.0 || ry <= 0.0 {
        return out.extend([Verb::Move((x, y)), Verb::Line((r, y)), Verb::Line((r, b)), Verb::Line((x, b)), Verb::Close]);
    }
    const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
    out.extend([
        Verb::Move((x + rx, y)),
        Verb::Line((r - rx, y)),
        Verb::Conic((r, y), (r, y + ry), Q),
        Verb::Line((r, b - ry)),
        Verb::Conic((r, b), (r - rx, b), Q),
        Verb::Line((x + rx, b)),
        Verb::Conic((x, b), (x, b - ry), Q),
        Verb::Line((x, y + ry)),
        Verb::Conic((x, y), (x + rx, y), Q),
        Verb::Close,
    ]);
}

/// The outline in pixels, with each arc as its curves.
fn place(path: &[Verb], map: Map) -> Vec<Verb> {
    let m = map.m;
    let plain = m[1] == 0.0 && m[2] == 0.0;
    // The order of the sums is that of Skia.
    let at = |(x, y): Pt| if plain { (x * m[0] + m[4], y * m[3] + m[5]) } else { ((x * m[0] + y * m[2]) + m[4], (x * m[1] + y * m[3]) + m[5]) };
    let moved = |v| match v {
        Verb::Move(p) => Verb::Move(at(p)),
        Verb::Line(p) => Verb::Line(at(p)),
        Verb::Quad(c, p) => Verb::Quad(at(c), at(p)),
        Verb::Conic(c, p, w) => Verb::Conic(at(c), at(p), w),
        Verb::Cubic(a, b, p) => Verb::Cubic(at(a), at(b), at(p)),
        v => v,
    };
    let mut out = Vec::with_capacity(path.len());
    let (mut from, mut start) = ((0.0, 0.0), (0.0, 0.0));
    for &v in path {
        match v {
            Verb::Arc(a, to) => arc_conics(from, a, to, |v| out.push(moved(v))),
            v => out.push(moved(v)),
        }
        if let Verb::Move(p) = v {
            start = p;
        }
        from = v.end().unwrap_or(start);
    }
    out
}

/// The pieces of an outline in pixels. `close`: a line goes back to the start of each part, for a fill.
pub(crate) fn segs(path: &[Verb], close: bool) -> Vec<Seg> {
    let mut out = Vec::with_capacity(path.len() + 1);
    let (mut from, mut start) = ((0.0, 0.0), (0.0, 0.0));
    for &v in path {
        match v {
            Verb::Move(_) | Verb::Close => {
                if (close || v == Verb::Close) && from != start {
                    out.push(Seg::Line(from, start));
                }
            }
            Verb::Line(p) => out.push(Seg::Line(from, p)),
            Verb::Quad(c, p) => out.push(Seg::Quad(from, c, p)),
            Verb::Conic(c, p, w) => crate::round::conic(&mut out, [from, c, p], w),
            Verb::Cubic(a, b, p) => out.push(Seg::Cubic(from, a, b, p)),
            Verb::Arc(..) => {}
        }
        if let Verb::Move(p) = v {
            start = p;
        }
        from = v.end().unwrap_or(start);
    }
    if close && from != start {
        out.push(Seg::Line(from, start));
    }
    out
}

/// Does the outline turn only one way? The control points say so, as in Skia: the cuts of a conic can be off by a last bit.
fn convex(path: &[Verb]) -> bool {
    if path.iter().skip(1).any(|v| matches!(v, Verb::Move(_))) {
        return false;
    }
    let mut from = (0.0, 0.0);
    let mut all = Vec::with_capacity(path.len());
    for (i, v) in path.iter().enumerate() {
        match *v {
            Verb::Close if i + 1 < path.len() => return false,
            Verb::Move(_) | Verb::Close | Verb::Arc(..) => {}
            Verb::Line(p) => all.push(Seg::Line(from, p)),
            Verb::Quad(c, p) | Verb::Conic(c, p, _) => all.push(Seg::Quad(from, c, p)),
            Verb::Cubic(a, b, p) => all.push(Seg::Cubic(from, a, b, p)),
        }
        from = v.end().unwrap_or(from);
    }
    crate::analytic::is_convex(&all)
}

/// The corners of a `<rect>` with square corners that stays upright, in pixels.
fn upright(path: &[Verb], name: &str, map: Map) -> Option<Seg> {
    let ([Verb::Move(a), Verb::Line(_), Verb::Line(c), _, Verb::Close], "rect", true) = (path, name, map.m[1] == 0.0 && map.m[2] == 0.0) else { return None };
    let (a, c) = (map.at(*a), map.at(*c));
    Some(Seg::Line((a.0.min(c.0), a.1.min(c.1)), (a.0.max(c.0), a.1.max(c.1))))
}

/// The fill of an outline of a `name` element.
pub(super) fn fill(path: &[Verb], name: &str, map: Map, evenodd: bool) -> (Vec<Seg>, How) {
    if let Some(r) = upright(path, name, map) {
        return (vec![r], How::Box);
    }
    let turned = map.m[1] != 0.0 || map.m[2] != 0.0;
    let arcs = path.iter().any(|v| matches!(v, Verb::Arc(..))).then(|| place(path, Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])));
    let path = arcs.as_deref().unwrap_or(path);
    let placed = place(path, map);
    // Skia knows that these are convex, and it still knows it after they are moved and scaled.
    let known = !turned && matches!(name, "circle" | "ellipse" | "rect");
    // A move and a scale keep the answer of the outline itself. A half circle of 9.3 is off by a last bit, and that makes it not convex.
    let convex = known || if turned { convex_in_tile(path, map, &placed) } else { convex(path) };
    filled(&placed, evenodd, convex)
}

/// `convex` for a turned outline, with the numbers that Chrome has. The middle of a side of the box around an ellipse is on that side, but for
/// the last bit. That bit says "convex" or not, and it depends on the raster tile where the outline is.
fn convex_in_tile(path: &[Verb], map: Map, placed: &[Verb]) -> bool {
    use crate::gradient::raster_tile;
    let low = placed.iter().filter_map(Verb::end).fold((f32::MAX, f32::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
    let mut m = map.m;
    m[4] -= raster_tile(low.0 as i32) as f32;
    m[5] -= raster_tile(low.1 as i32) as f32;
    convex(&place(path, Map::new(m)))
}

/// The line `st` (in user units) along an outline of a `name` element.
pub(super) fn line(path: &[Verb], name: &str, map: Map, st: &Stroke) -> (Vec<Seg>, How) {
    if st.half.is_nan() || st.half <= 0.0 {
        return (Vec::new(), How::Fill { evenodd: false, convex: false, hull: false });
    }
    if st.join == 0 && st.miter >= std::f32::consts::SQRT_2 && st.dash.is_empty() && !st.fixed && let Some(r) = upright(path, name, map) {
        let wide = (st.half * 2.0 * map.m[0].abs(), st.half * 2.0 * map.m[3].abs());
        return (vec![r, Seg::Line(wide, wide)], How::Frame);
    }
    // The width of a `non-scaling-stroke` is in pixels, so its line is made there.
    let (own, map) = if st.fixed { (place(path, map), Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])) } else { (path.to_vec(), map) };
    let m = map.m;
    let scale = m[0].hypot(m[1]).max(m[2].hypot(m[3]));
    let own = if st.dash.is_empty() { own } else { dashed(&own, st, scale) };
    // `SkDrawTreatAAStrokeAsHairline`.
    let long = |x: f32, y: f32| {
        let (x, y) = ((x * st.half * 2.0).abs(), (y * st.half * 2.0).abs());
        x.max(y) + x.min(y) * 0.5
    };
    let (a, b) = (long(m[0], m[1]), long(m[2], m[3]));
    if a <= 1.0 && b <= 1.0 {
        let mut path = place(&own, map);
        crate::hair::caps(&mut path, st.cap);
        return (segs(&path, false), How::Thin { width: (a + b) * 0.5 });
    }
    let path = stroke::outline(&own, Pen { half: st.half, cap: st.cap, join: st.join, miter: st.miter }, scale);
    let path = place(&path, map);
    filled(&path, false, convex(&path))
}

/// The pieces of an outline in pixels to fill.
fn filled(path: &[Verb], evenodd: bool, convex: bool) -> (Vec<Seg>, How) {
    let hull = path.iter().any(|v| matches!(v, Verb::Conic(..)));
    let mut out = segs(path, true);
    if hull {
        let (mut a, mut b) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        let mut add = |p: Pt| (a, b) = ((a.0.min(p.0), a.1.min(p.1)), (b.0.max(p.0), b.1.max(p.1)));
        for v in path {
            match *v {
                Verb::Move(p) | Verb::Line(p) => add(p),
                Verb::Quad(c, p) | Verb::Conic(c, p, _) => [c, p].into_iter().for_each(&mut add),
                Verb::Cubic(c, d, p) => [c, d, p].into_iter().for_each(&mut add),
                Verb::Arc(..) | Verb::Close => {}
            }
        }
        out.insert(0, Seg::Line(a, b));
    }
    (out, How::Fill { evenodd, convex, hull })
}

/// The dashes of an outline, as open lines.
fn dashed(path: &[Verb], st: &Stroke, scale: f32) -> Vec<Verb> {
    let mut flat = Flat::default();
    path.iter().for_each(|&v| flat.add::<NativeMath>(v, scale));
    let mut out = Vec::new();
    for sub in &mut flat.subs {
        sub.pts.dedup();
        if sub.closed && sub.pts.len() > 1 && sub.pts[0] == sub.pts[sub.pts.len() - 1] {
            sub.pts.pop();
        }
        if sub.pts.len() < 2 {
            continue;
        }
        for piece in st.dashes(&sub.pts, sub.closed) {
            out.push(Verb::Move(piece[0]));
            out.extend(piece[1..].iter().map(|&p| Verb::Line(p)));
            if piece.len() == 1 {
                out.push(Verb::Line(piece[0]));
            }
        }
    }
    out
}
