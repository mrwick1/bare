//! What an SVG element takes from another one by `url(#id)`: `linearGradient` and `radialGradient`, `marker`, `clipPath` and `mask`.
//!
//! Not built: `pattern`, the focus point of a `radialGradient`, `spreadMethod: reflect`, text in a `clipPath`, and the
//! cut of a marker at its own box.

use super::look::On;
use super::{How, Map, NativeMath, Out, Shape, Span, attr, contour, extent, num, shape, transform, walk};
use super::curves;
use crate::analytic::Seg;
use bare_css::path::{Sub, Verb, segments};
use bare_css::values::{Property, Value};
use bare_html::dom::{NodeData, NodeId};

/// Markers, clips and masks that use each other go this deep.
const MAX_DEPTH: u8 = 4;

/// A gradient in pixels.
pub struct Server {
    /// The place `(x, y)` in pixels to the place along the gradient.
    pub field: Along,
    /// The place, the color, and its alpha from 0 to 1 (not cut to 255 steps: Chrome keeps the `stop-opacity` as it is).
    pub stops: Vec<(f32, u32, f32)>,
    pub repeat: bool,
}

pub enum Along {
    /// `x * a + y * b + c`.
    Line { a: f32, b: f32, c: f32 },
    /// The length of `(x - cx, y - cy)` times the matrix `m`.
    Round { cx: f32, cy: f32, m: [f32; 4] },
}

impl<'a> On<'a> {
    fn kids(&self, node: NodeId) -> impl Iterator<Item = NodeId> + 'a {
        let doc = self.doc;
        doc.children(node).filter(move |&c| matches!(doc.data(c), NodeData::Element { .. }))
    }

    /// The box of an element in its own user space.
    fn bounds(&self, node: NodeId) -> [f32; 4] {
        let mut span: Span = None;
        extent::<NativeMath>(self, node, Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), &mut span);
        span.unwrap_or([0.0; 4])
    }

    /// The gradient of the address `id` for the shape `node`, whose user space is `map`. `None`: there is no such gradient, and the shape
    /// has no paint. `k`: the alpha.
    pub fn server(&self, id: u32, node: NodeId, map: Map, k: f32) -> Option<Server> {
        let url = bare_css::urls::get(id)?;
        let top = self.find(url.strip_prefix('#')?, &["linearGradient", "radialGradient"])?;
        // A gradient takes what it does not say from the one that its `href` names.
        let mut chain = vec![top];
        while let Some(next) = chain.last().and_then(|&n| super::href(self.doc, n)).and_then(|h| h.trim().strip_prefix('#')) {
            match self.find(next, &["linearGradient", "radialGradient"]) {
                Some(n) if !chain.contains(&n) && chain.len() < 8 => chain.push(n),
                _ => break,
            }
        }
        let get = |name: &str| chain.iter().find_map(|&n| attr(self.doc, n, name));
        let mut stops: Vec<(f32, u32, f32)> = Vec::new();
        for s in chain.iter().find(|&&n| self.kids(n).next().is_some()).into_iter().flat_map(|&n| self.kids(n)).filter(|&s| self.doc.element_name(s) == "stop") {
            let at = attr(self.doc, s, "offset").and_then(super::alpha).unwrap_or(0.0).max(stops.last().map_or(0.0, |l| l.0));
            let color = match self.own(s, "stop-color", Property::StopColor) {
                Some(super::look::Given::Css(Value::Color(c))) => crate::display::argb(c),
                Some(super::look::Given::Text(t)) => color(t).unwrap_or(0xff00_0000),
                _ => 0xff00_0000,
            };
            let a = self.own(s, "stop-opacity", Property::StopOpacity).and_then(|g| g.alpha()).unwrap_or(1.0) * k;
            stops.push((at, color, (color >> 24) as f32 / 255.0 * a));
        }
        if stops.is_empty() {
            return None;
        }
        let user = get("gradientUnits").is_some_and(|v| v.trim() == "userSpaceOnUse");
        let mut map = map;
        let mut view = self.view;
        if !user {
            let [x0, y0, x1, y1] = self.bounds(node);
            if x1 <= x0 || y1 <= y0 {
                return None;
            }
            map = map.then([x1 - x0, 0.0, 0.0, y1 - y0, x0, y0]);
            view = (1.0, 1.0);
        }
        if let Some(t) = get("gradientTransform").and_then(transform) {
            map = map.after(t);
        }
        let of = |name: &str, base: f32, start: f32| get(name).and_then(|v| super::look::Given::Text(v).len(base)).unwrap_or(start * base);
        let field = if self.doc.element_name(top) == "linearGradient" {
            let (x1, y1, x2, y2) = (of("x1", view.0, 0.0), of("y1", view.1, 0.0), of("x2", view.0, 1.0), of("y2", view.1, 0.0));
            let (dx, dy) = (x2 - x1, y2 - y1);
            let m = map.m;
            let det = m[0] * m[3] - m[1] * m[2];
            let len = dx * dx + dy * dy;
            if len == 0.0 || det == 0.0 {
                // No length: the last color everywhere.
                Along::Line { a: 0.0, b: 0.0, c: 2.0 }
            } else {
                // The place in user units is a linear function of the pixel, and so is the place along the line.
                let (gx, gy) = (dx / len, dy / len);
                let (a, b) = ((gx * m[3] - gy * m[1]) / det, (gy * m[0] - gx * m[2]) / det);
                let (px, py) = map.at((x1, y1));
                Along::Line { a, b, c: -(a * px + b * py) }
            }
        } else {
            let r = of("r", ((view.0 * view.0 + view.1 * view.1) / 2.0).sqrt(), 0.5);
            let (cx, cy) = map.at((of("cx", view.0, 0.5), of("cy", view.1, 0.5)));
            let m = map.m;
            let det = (m[0] * m[3] - m[1] * m[2]) * r;
            if det == 0.0 {
                Along::Line { a: 0.0, b: 0.0, c: 2.0 }
            } else {
                Along::Round { cx, cy, m: [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det] }
            }
        };
        Some(Server { field, stops, repeat: get("spreadMethod").is_some_and(|v| v.trim() == "repeat") })
    }

    /// The polygons of the `<clipPath>` `clip` for an element with the box `bounds` in the user space `map`, and whether the even-odd rule fills
    /// them. The shapes are turned the same way, so that the non-zero rule makes their union. One shape alone is also given as its curves.
    pub fn clip(&self, clip: NodeId, bounds: impl Fn() -> [f32; 4], map: Map, buf: &mut Vec<(f32, f32)>) -> (bool, Option<(Vec<Seg>, How)>) {
        let mut map = map;
        if attr(self.doc, clip, "clipPathUnits").is_some_and(|v| v.trim() == "objectBoundingBox") {
            let [x0, y0, x1, y1] = bounds();
            map = map.then([x1 - x0, 0.0, 0.0, y1 - y0, x0, y0]);
        }
        let map = self.matrix::<NativeMath>(clip, map);
        let mut evenodd = false;
        let (mut path, mut n) = (None, 0);
        for child in self.kids(clip) {
            let map = self.matrix::<NativeMath>(child, map);
            let subs = shape::<NativeMath>(self, child, self.doc.element_name(child), map.s);
            let mut area = 0.0;
            for s in &subs {
                for (i, &a) in s.pts.iter().enumerate() {
                    let (a, b) = (map.at(a), map.at(s.pts[(i + 1) % s.pts.len()]));
                    area += a.0 * b.1 - b.0 * a.1;
                }
            }
            for s in subs.iter().filter(|s| s.pts.len() > 2) {
                let pts = s.pts.iter().map(|&p| map.at(p));
                if area < 0.0 { contour(buf, pts.rev()) } else { contour(buf, pts) }
            }
            evenodd |= self.nearest(child, "clip-rule", Property::ClipRule).is_some_and(|g| g.word() == "evenodd");
            n += 1;
            let name = self.doc.element_name(child);
            path = curves::outline(self, child, name).filter(|_| n == 1).map(|p| curves::clip(&p, name, map, evenodd));
        }
        (evenodd, path)
    }

    /// Chrome cuts to the box around the one shape of a `<clipPath>` too, to whole user units, and then to the shape `pts` (in pixels). Where a side of the box
    /// is in a pixel that the shape cuts, the pixel is cut two times. `None`: the box changes nothing, or the shape is a box or a round box.
    fn around(&self, clip: NodeId, map: Map, pts: &[(f32, f32)], bounds: impl Fn() -> [f32; 4]) -> Option<[(f32, f32); 4]> {
        let child = self.kids(clip).next()?;
        if map.m[1] != 0.0 || map.m[2] != 0.0 || matches!(self.doc.element_name(child), "circle" | "ellipse" | "rect") || crate::effect::upright(pts).is_some() {
            return None;
        }
        let mut own = Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        if attr(self.doc, clip, "clipPathUnits").is_some_and(|v| v.trim() == "objectBoundingBox") {
            let [x0, y0, x1, y1] = bounds();
            own = own.then([x1 - x0, 0.0, 0.0, y1 - y0, x0, y0]);
        }
        let mut span: Span = None;
        extent::<NativeMath>(self, child, self.matrix::<NativeMath>(child, self.matrix::<NativeMath>(clip, own)), &mut span);
        let [x0, y0, x1, y1] = span?;
        let b = [(x0.floor(), y0.floor()), (x1.ceil(), y0.floor()), (x1.ceil(), y1.ceil()), (x0.floor(), y1.ceil())].map(|p| map.at(p));
        let sides = |p: &[(f32, f32)]| p.iter().filter(|p| !p.0.is_nan()).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |r, p| [r[0].min(p.0), r[1].min(p.1), r[2].max(p.0), r[3].max(p.1)]);
        let (r, p) = (sides(&b), sides(pts));
        (p[0].floor() < r[0] || p[1].floor() < r[1] || p[2].ceil() > r[2] || p[3].ceil() > r[3]).then_some(b)
    }

    /// Draw the content of the `<mask>` `mask`. Gives whether its luminance counts, not only its alpha.
    pub fn mask(&self, mask: NodeId, bounds: impl Fn() -> [f32; 4], map: Map, out: Out<'_>) -> bool {
        let mut map = map;
        if attr(self.doc, mask, "maskContentUnits").is_some_and(|v| v.trim() == "objectBoundingBox") {
            let [x0, y0, x1, y1] = bounds();
            map = map.then([x1 - x0, 0.0, 0.0, y1 - y0, x0, y0]);
        }
        walk(&On { depth: self.depth + 1, ..*self }, mask, map, 1.0, out, &mut Vec::new());
        self.own(mask, "mask-type", Property::MaskType).is_none_or(|g| g.word() != "alpha")
    }

    /// The box that the `<mask>` `mask` can show, for an element with the box `bounds` in the user space `map`. The second
    /// one is for a region in units of the box: Chrome has it larger, to whole user units, for the edges that make a clip soft.
    fn region(&self, mask: NodeId, bounds: impl Fn() -> [f32; 4], map: Map) -> ([(f32, f32); 4], Option<[(f32, f32); 4]>) {
        let get = |name: &str, of: f32, other: f32| attr(self.doc, mask, name).and_then(|v| super::look::Given::Text(v).len(of)).unwrap_or(other * of);
        let user = attr(self.doc, mask, "maskUnits").is_some_and(|v| v.trim() == "userSpaceOnUse");
        let [x0, y0, x1, y1] = if user { [0.0, 0.0, self.view.0, self.view.1] } else { bounds() };
        // In the units of the box, a number is a part of it.
        let len = |name: &str, of: f32, other: f32| if user { get(name, of, other) } else { get(name, 1.0, other) * of };
        let (w, h) = (x1 - x0, y1 - y0);
        let (x, y) = (x0 + len("x", w, -0.1), y0 + len("y", h, -0.1));
        let (x1, y1) = (x + len("width", w, 1.2), y + len("height", h, 1.2));
        let corners = |x: f32, y: f32, x1: f32, y1: f32| [(x, y), (x1, y), (x1, y1), (x, y1)].map(|p| map.at(p));
        (corners(x, y, x1, y1), (!user).then(|| corners(x.floor(), y.floor(), x1.ceil(), y1.ceil())))
    }

    /// Open the clip and the mask of `node`. Gives how many `Shape::End` close them, or `None` when nothing of the element shows.
    pub fn open(&self, node: NodeId, map: Map, out: Out<'_>) -> Option<u8> {
        let mut n = 0;
        if self.depth >= MAX_DEPTH {
            return Some(0);
        }
        let link = |name: &str, p: Property| {
            let css = self.style(node).filter(|s| s.has(bare_css::rare::groups::BOX)).and_then(|s| s.pictures().find(p)).map(super::look::Given::Css);
            css.or_else(|| self.doc.find_atom(name).and_then(|a| self.doc.attr(node, a)).map(super::look::Given::Text)).and_then(|g| self.link(g))
        };
        if let Some(clip) = link("clip-path", Property::ClipPath).and_then(|id| self.find(&id, &["clipPath"])) {
            let mut buf = Vec::new();
            let (evenodd, path) = self.clip(clip, || self.bounds(node), map, &mut buf);
            if buf.is_empty() {
                return None;
            }
            if path.is_some() && let Some(b) = self.around(clip, map, &buf, || self.bounds(node)) {
                let path = curves::clip(&[Verb::Move(b[0]), Verb::Line(b[1]), Verb::Line(b[2]), Verb::Line(b[3]), Verb::Close], "rect", Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), false);
                out(Shape::Clip(&b, false, Some(path)));
                n += 1;
            }
            out(Shape::Clip(&buf, evenodd, path));
            n += 1;
        }
        if let Some(mask) = link("mask", Property::MaskImage).and_then(|id| self.find(&id, &["mask"])) {
            out(Shape::Mask);
            let luminance = self.mask(mask, || self.bounds(node), map, out);
            out(Shape::Masked { luminance, region: self.region(mask, || self.bounds(node), map) });
            n += 1;
        }
        Some(n)
    }

    /// The markers of a shape. `width`: its stroke in user units.
    pub fn markers(&self, node: NodeId, name: &str, map: Map, opacity: f32, width: f32, out: Out<'_>, buf: &mut Vec<(f32, f32)>) {
        if self.depth >= MAX_DEPTH || !matches!(name, "path" | "line" | "polyline" | "polygon") {
            return;
        }
        let find = |name: &str, p: Property| {
            let g = self.nearest(node, name, p).or_else(|| self.nearest(node, "marker", p))?;
            self.find(&self.link(g)?, &["marker"])
        };
        let marks = [find("marker-start", Property::MarkerStart), find("marker-mid", Property::MarkerMid), find("marker-end", Property::MarkerEnd)];
        if marks == [None; 3] {
            return;
        }
        let spots = self.vertices(node, name, map.s);
        for (i, &(at, before, after)) in spots.iter().enumerate() {
            let ends = [(0, i == 0), (1, i > 0 && i + 1 < spots.len()), (2, i + 1 == spots.len())];
            for (k, _) in ends.into_iter().filter(|e| e.1) {
                let Some(m) = marks[k] else { continue };
                let a = |n: &str| attr(self.doc, m, n);
                let turn = match a("orient").map(str::trim) {
                    Some(o @ ("auto" | "auto-start-reverse")) => {
                        let (b, f) = (before.or(after).unwrap_or(0.0), after.or(before).unwrap_or(0.0));
                        // Half way between the two directions, the short way around.
                        let gap = (f - b + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                        b + gap / 2.0 + if o != "auto" && k == 0 { std::f32::consts::PI } else { 0.0 }
                    }
                    Some(o) => num(o.strip_suffix("deg").unwrap_or(o)).unwrap_or(0.0).to_radians(),
                    None => 0.0,
                };
                let (s, c) = turn.sin_cos();
                let unit = if a("markerUnits").is_some_and(|v| v.trim() == "userSpaceOnUse") { 1.0 } else { width };
                let l = |n: &str, start: f32| a(n).and_then(num).unwrap_or(start);
                let (w, h) = (l("markerWidth", 3.0), l("markerHeight", 3.0));
                let fit = super::view_box(self.doc, m).map_or(1.0, |v| (w / v.2).min(h / v.3));
                let k = unit * fit;
                if k <= 0.0 {
                    continue;
                }
                let map = map.then([c * k, s * k, -s * k, c * k, at.0, at.1]).then([1.0, 0.0, 0.0, 1.0, -l("refX", 0.0), -l("refY", 0.0)]);
                walk(&On { depth: self.depth + 1, ..*self }, m, map, opacity, out, buf);
            }
        }
    }

    /// The vertices of a shape, with the direction of the line before and after each one.
    fn vertices(&self, node: NodeId, name: &str, s: f32) -> Vec<((f32, f32), Option<f32>, Option<f32>)> {
        let mut at: Vec<(usize, usize)> = Vec::new();
        let subs: Vec<Sub> = if name == "path" {
            segments::<NativeMath>(attr(self.doc, node, "d").unwrap_or(""), s, |subs| {
                let last = subs.len() - 1;
                let spot = if subs[last].closed { (last, subs[last].pts.len()) } else { (last, subs[last].pts.len() - 1) };
                if at.last() != Some(&spot) {
                    at.push(spot);
                }
            })
        } else {
            let subs = shape::<NativeMath>(self, node, name, s);
            at.extend(subs.iter().enumerate().flat_map(|(i, s)| (0..s.pts.len() + usize::from(s.closed)).map(move |k| (i, k))));
            subs
        };
        let way = |a: (f32, f32), b: (f32, f32)| (a != b).then(|| (b.1 - a.1).atan2(b.0 - a.0));
        at.into_iter()
            .map(|(i, k)| {
                let (p, closed) = (&subs[i].pts, subs[i].closed);
                let n = p.len();
                let here = p[k % n];
                let before = if k > 0 { way(p[k - 1], here) } else if closed { way(p[n - 1], here) } else { None };
                let after = if k + 1 < n { way(here, p[k + 1]) } else if closed && k < n { way(here, p[0]) } else if closed && n > 1 { way(p[0], p[1]) } else { None };
                (here, before, after)
            })
            .collect()
    }
}

/// A color of a `stop-color` attribute.
fn color(text: &str) -> Option<u32> {
    let mut out = Vec::new();
    bare_css::values::parse_declaration("fill", text, false, &mut Default::default(), &mut out);
    match out.first()?.value {
        Value::Color(c) => Some(crate::display::argb(c)),
        _ => None,
    }
}

/// The shape of a `clip-path: url(#id)` of an HTML box, in page pixels: `r` is its border box.
pub(crate) fn html_clip(doc: &bare_html::dom::Document, styles: &bare_css::cascade::Styles, id: &str, r: [f32; 4]) -> Option<(Vec<(f32, f32)>, bool)> {
    let on = On::new(doc, Some(styles), styles.groups(), doc.root(), (r[2] - r[0], r[3] - r[1]));
    let clip = on.find(id, &["clipPath"])?;
    let mut buf = Vec::new();
    let (evenodd, _) = on.clip(clip, || [0.0, 0.0, r[2] - r[0], r[3] - r[1]], Map::new([1.0, 0.0, 0.0, 1.0, r[0], r[1]]), &mut buf);
    Some((buf, evenodd))
}

/// Draw the `<mask>` of `mask: url(#id)` for an HTML box. Gives whether its luminance counts.
pub(crate) fn html_mask(doc: &bare_html::dom::Document, styles: &bare_css::cascade::Styles, id: &str, r: [f32; 4], out: Out<'_>) -> Option<bool> {
    let on = On::new(doc, Some(styles), styles.groups(), doc.root(), (r[2] - r[0], r[3] - r[1]));
    let mask = on.find(id, &["mask"])?;
    Some(on.mask(mask, || [0.0, 0.0, r[2] - r[0], r[3] - r[1]], Map::new([1.0, 0.0, 0.0, 1.0, r[0], r[1]]), out))
}
