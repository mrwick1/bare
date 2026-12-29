//! The drawing of an inline `<svg>` (SVG 2): `path`, `line`, `polyline`, `polygon`, `rect`, `circle`, `ellipse` and `g`, with
//! `fill` and `stroke` (colors, from the cascade) and `stroke-width`, `stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit`,
//! `stroke-dasharray` and `stroke-dashoffset` (a style sheet, the `style` attribute or the attributes, taken from the shape or the nearest element above it). The `viewBox` maps to the box of the
//! element as its `preserveAspectRatio` says. The `transform` attribute (`matrix`, `translate`, `scale`,
//! `rotate`, `skewX`, `skewY`) applies to an element and all inside it. A stroke under a skew or an unequal scale keeps one width: the
//! square root of the area scale.
//!
//! `text` and the `tspan` inside it draw their letters with the font of the `text` (the cascade, and the `font-*` attributes as hints).
//! `x`, `y`, `dx` and `dy` (the first number of each, in `px` or `em`) place a run, and `text-anchor` moves each chunk that an `x`
//! starts. The spaces collapse as in HTML. A run under a uniform scale and a move stays text. Under any other matrix (a turn, a skew, an unequal scale or a flip) its letters are filled as outlines (polygons).
//! `dominant-baseline` (and `alignment-baseline` on the element of a run) moves the baseline by Chrome's offsets for Noto Sans.
//!
//! A shape is filled as a path of lines, quads and conics with the exact coverage of each pixel (`curves.rs`, `edges.rs`), as Skia does.
//! `fill-rule` (the `style` attribute or the attribute, from the shape or the nearest element above it) picks the non-zero rule or the
//! even-odd rule. A stroke is the outline that Skia's stroker makes (`stroke.rs`), and a stroke of one pixel or less is a hairline
//! (`hair.rs`). A dashed stroke is cut into open polylines first, and each one gets its caps. Letters under a turn or a skew and shapes
//! with a gradient on a box or a thin line are still polygons, and `Canvas::fill_poly_rule` fills them.
//!
//! `opacity` (the attribute or the cascade) of each element from the shape up to the `<svg>`, and `fill-opacity` or `stroke-opacity` (the
//! nearest one, as for the stroke), multiply the alpha of a paint. A group with `opacity`, and a shape with a fill and a stroke, fade as one layer.
//!
//! `look.rs` says where a value comes from, and `refs.rs` has the gradients, the markers, the clips and the masks.
//!
//! `uses.rs` has `use` and an inner `<svg>`.
//!
//! Not built: `textPath`, a style on a `tspan`, `image`, `pattern`, SVG filters, a unit other than `px`, `%` or none.

mod curves;
mod look;
mod refs;
mod uses;

use crate::analytic::Seg;
use crate::display::ink;
pub use curves::How;
pub(crate) use curves::{head, round_box, round_shape, segs};
pub(crate) use look::{id_of, id_of_number, order_of};
use look::{Given, On, order};
pub(crate) use refs::{html_clip, html_mask};
pub use refs::{Along, Server};
use bare_css::rare::groups;
use bare_css::cascade::{ComputedStyle, Styles};
pub use bare_css::path::GeometryMath;
pub(crate) use bare_css::path::NativeMath;
use bare_css::path::{Flat, Sub, Verb, path};
use bare_css::values::{Length, Property, Value};
use bare_html::dom::{Document, NodeData, NodeId, Own};
use bare_layout::font::{Face, Metrics};

/// Where a user space is in pixels: the matrix `[a c e; b d f]`, so a point goes to `(a x + c y + e, b x + d y + f)`. `s` is the pixels for
/// each unit, the square root of the area scale: it chooses the segments of a curve and the width of a stroke.
#[derive(Clone, Copy)]
struct Map {
    m: [f32; 6],
    s: f32,
    /// The user space in the space of the picture. Chrome multiplies the matrices of the elements in 64 bits, and cuts the result to 32.
    own: [f64; 6],
    /// The picture on the page: a scale for x and y, and then a move.
    out: [f32; 4],
}

/// What a shape is painted with: the `fill` and the `stroke`, or `None` for `none`.
type Paint = (Option<Ink>, Option<Ink>);

#[derive(Clone, Copy)]
enum Ink {
    /// `0xAARRGGBB`.
    Color(u32),
    /// The address of a gradient (`bare_css::urls`).
    Server(u32),
}

/// `shape-rendering: crispEdges` of an upright box: its sides go to whole pixels. (A gap: other shapes keep their soft edges.)
fn crisp(on: &On<'_>, node: NodeId, (mut segs, how): (Vec<Seg>, How)) -> (Vec<Seg>, How) {
    if how == How::Box {
        let v = on.nearest(node, "shape-rendering", Property::ShapeRendering);
        if v.is_some_and(|v| ["crispedges", "optimizespeed"].iter().any(|w| v.word().eq_ignore_ascii_case(w))) {
            segs[0].each(|p| *p = ((p.0 + 0.5).floor(), (p.1 + 0.5).floor()));
        }
    }
    (segs, how)
}

fn paint_of(style: &ComputedStyle) -> Paint {
    let one = |p| match style.get(p) {
        Value::Color(c) if c.a > 0 => Some(Ink::Color(ink(c))),
        Value::Number(id) => Some(Ink::Server(id as u32)),
        _ => None,
    };
    (one(Property::Fill), one(Property::Stroke))
}

fn attr<'a>(doc: &'a Document, node: NodeId, name: &str) -> Option<&'a str> {
    doc.find_atom(name).and_then(|a| doc.attr(node, a))
}

/// The address of an element. `xlink:href` is in a namespace when the parser of a page or of XML made it.
fn href(doc: &Document, node: NodeId) -> Option<&str> {
    attr(doc, node, "href").or_else(|| doc.find_attr_qname(node, "xlink:href").and_then(|a| doc.attr(node, a)))
}

/// The absolute units, in pixels.
const UNITS: [(&str, f32); 6] = [("px", 1.0), ("mm", 96.0 / 25.4), ("cm", 96.0 / 2.54), ("in", 96.0), ("pt", 96.0 / 72.0), ("pc", 16.0)];

/// A number with an optional absolute unit, in pixels.
fn num(v: &str) -> Option<f32> {
    let v = v.trim();
    let (v, k) = UNITS.iter().find_map(|&(u, k)| Some((v.strip_suffix(u)?, k))).unwrap_or((v, 1.0));
    v.trim_end().parse::<f32>().ok().map(|n| n * k).filter(|n| n.is_finite())
}

/// A length attribute. `of`: what a percent is of.
fn len(doc: &Document, node: NodeId, name: &str, of: f32) -> f32 {
    attr(doc, node, name).and_then(|v| Given::Text(v).len(of)).unwrap_or(0.0)
}

/// What `draw` makes. `Poly` is a polygon list (contours apart by a NaN point), its color and whether it fills with the even-odd rule, or a run of text.
pub enum Shape<'a> {
    /// The curves of a shape in pixels, and its color.
    Path(&'a [Seg], u32, How),
    Poly(&'a [(f32, f32)], u32, bool),
    /// `x` is the left edge of the first letter and `baseline` its baseline, in pixels.
    Text { x: f32, baseline: f32, size: f32, color: u32, face: Face, text: &'a str },
    /// A polygon list filled with a gradient, and whether it fills with the even-odd rule.
    Shade(&'a [(f32, f32)], bool, Server),
    /// The curves of a shape filled with a gradient.
    ShadePath(&'a [Seg], How, Server),
    /// The shapes up to the matching `End` show only inside these polygons.
    Clip(&'a [(f32, f32)], bool, Option<(Vec<Seg>, How)>),
    /// The shapes up to `Masked` are a mask for the ones up to the matching `End`.
    Mask,
    /// `region`: the corners of the box that the mask can show, in pixels, and `Effect::soft`.
    Masked { luminance: bool, region: ([(f32, f32); 4], Option<[(f32, f32); 4]>) },
    /// The shapes up to the matching `End` show as one, with this opacity (0 to 255).
    Fade(u8),
    End,
}

/// The sink for the shapes that `draw` makes.
type Out<'a> = &'a mut dyn FnMut(Shape<'_>);

/// Draw the `<svg>` element `root` in the pixel box `(x, y, w, h)`: `out` gets each shape, in paint order.
/// `used`: `Styles::groups`, asked once for the page.
pub fn draw(doc: &Document, styles: &Styles, used: u32, root: NodeId, area: (f32, f32, f32, f32), out: Out<'_>) {
    let map = root_map(doc, root, area);
    let mut buf = Vec::new();
    walk(&On::new(doc, Some(styles), used, root, (area.2, area.3)), root, map, 1.0, out, &mut buf);
}

/// An `<alpha-value>`: a number or a percentage, clamped to `0..=1`.
fn alpha(v: &str) -> Option<f32> {
    let v = v.trim();
    let n = match v.strip_suffix('%') {
        Some(p) => p.trim_end().parse::<f32>().ok()? / 100.0,
        None => v.parse::<f32>().ok()?,
    };
    n.is_finite().then(|| n.clamp(0.0, 1.0))
}

/// The color `c` (`0xAARRGGBB`) with its alpha times `k`, or `None` when nothing shows.
fn fade(c: u32, k: f32) -> Option<u32> {
    let a = ((c >> 24) as f32 * k).round() as u32;
    (a > 0).then_some(a << 24 | c & 0xff_ffff)
}

/// The attribute that `page` gives to the `<svg>` of a file: the room of the picture before its sides went to whole pixels. No page can write it.
const ROOM: &str = "\0room";

/// Where the user space of the `<svg>` `root` is in the pixel box `(x, y, w, h)`: the `viewBox` fitted in the box as `preserveAspectRatio` says.
/// The sums are in 64 bits and in the order of Chrome.
fn root_map(doc: &Document, root: NodeId, (x, y, w, h): (f32, f32, f32, f32)) -> Map {
    let Some(view) = view_box(doc, root) else { return Map::new([1.0, 0.0, 0.0, 1.0, x, y]) };
    let room = attr(doc, root, ROOM).and_then(|v| v.split_once(' ')).and_then(|(w, h)| Some((w.parse::<f32>().ok()?, h.parse::<f32>().ok()?)));
    let (rw, rh) = room.unwrap_or((w, h));
    let [vx, vy, vw, vh, pw, ph] = [view.0, view.1, view.2, view.3, rw, rh].map(f64::from);
    let how = attr(doc, root, "preserveAspectRatio").map_or("", str::trim);
    let part = |min: &str, max: &str| if how.contains(min) { 0.0 } else if how.contains(max) { 1.0 } else { 0.5 };
    let (sx, sy, dx, dy) = if how == "none" {
        (pw / vw, ph / vh, 0.0, 0.0)
    } else if (vw / vh < pw / ph) != how.ends_with("slice") {
        (ph / vh, ph / vh, (vw - pw * vh / ph) * part("xMin", "xMax"), 0.0)
    } else {
        (pw / vw, pw / vw, 0.0, (vh - ph * vw / pw) * part("YMin", "YMax"))
    };
    let own = |kx: f32, ky: f32| [sx * f64::from(kx), 0.0, 0.0, sy * f64::from(ky), sx * (-vx - dx) * f64::from(kx), sy * (-vy - dy) * f64::from(ky)];
    if room.is_none() {
        let [a, b, c, d, e, f] = own(1.0, 1.0);
        return Map::made([a, b, c, d, f64::from(x) + e, f64::from(y) + f], [1.0, 1.0, 0.0, 0.0]);
    }
    // The picture is stretched to the whole pixels that are nearest to its own size (`TransformToPixelSnappedBorderBox`), and that is then
    // stretched to the pixels where it is on the page (`SVGImage::DrawForContainer`).
    let snap = |v: f32| if v >= 0.5 { v.round() / v } else { 1.0 };
    let (kx, ky) = (snap(rw), snap(rh));
    Map::made(own(kx, ky), [w / (rw * kx), h / (rh * ky), x, y])
}

/// The four numbers of a `viewBox` with an area.
fn view_box(doc: &Document, node: NodeId) -> Option<(f32, f32, f32, f32)> {
    attr(doc, node, "viewBox").and_then(|v| {
        let mut n = v.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| t.parse::<f32>().ok());
        let (a, b, c, d) = (n.next()??, n.next()??, n.next()??, n.next()??);
        (n.next().is_none() && c > 0.0 && d > 0.0).then_some((a, b, c, d))
    })
}

/// A box `[x0, y0, x1, y1]` that grows to hold a point.
type Span = Option<[f32; 4]>;

fn grow(span: &mut Span, (x, y): (f32, f32)) {
    match span {
        Some(b) => *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
        None => *span = Some([x, y, x, y]),
    }
}

/// The box of what `node` draws, through `map` (which holds the `transform` of `node` itself). A `g` and the `<svg>` hold the boxes of the
/// children that show; a shape holds its points; a `text` holds the line box of each run (the ascent and the descent of its font).
fn extent<M: GeometryMath>(on: &On<'_>, node: NodeId, map: Map, span: &mut Span) {
    let (doc, root) = (on.doc, on.root);
    match doc.element_name(node) {
        _ if node == root || doc.element_name(node) == "g" => {
            for child in doc.children(node).filter(|&c| matches!(doc.data(c), NodeData::Element { .. }) && on.style(c).is_some()) {
                extent::<M>(on, child, on.matrix::<M>(child, map), span);
            }
        }
        "text" => {
            let Some(style) = on.style(node) else { return };
            let m = Metrics::of(style);
            let (runs, placed) = lay(on, node, &m);
            for (x, y, i) in placed.into_iter().filter(|p| !runs[p.2].4.is_empty()) {
                let w = bare_layout::controls::text_width(&m, &runs[i].4);
                for p in [(x, y - m.ascent), (x + w, y - m.ascent), (x, y + m.descent), (x + w, y + m.descent)] {
                    grow(span, map.at(p));
                }
            }
        }
        name => {
            // The polygon of a circle is fitted for its area, so its corners pass the curve: under a matrix that keeps the axes the box is exact.
            if let ("circle" | "ellipse", true) = (name, map.m[1] == 0.0 && map.m[2] == 0.0) {
                let (cx, cy, rx, ry) = round(on, node, name);
                if rx > 0.0 && ry > 0.0 {
                    grow(span, map.at((cx - rx, cy - ry)));
                    grow(span, map.at((cx + rx, cy + ry)));
                }
                return;
            }
            for sub in shape::<M>(on, node, name, map.s) {
                sub.pts.iter().for_each(|&p| grow(span, map.at(p)));
            }
        }
    }
}

/// The `<svg>` `root` to the pixel box `area`, then the `transform` of each element from `root` down to `node` (`node` last).
fn map_of<M: GeometryMath>(on: &On<'_>, area: (f32, f32, f32, f32), node: NodeId) -> Option<Map> {
    let (doc, root) = (on.doc, on.root);
    let mut up = Vec::new();
    let mut cur = node;
    while cur != root {
        up.push(cur);
        cur = doc.parent(cur)?;
    }
    Some(up.iter().rev().fold(root_map(doc, root, area), |m, &a| on.matrix::<M>(a, m)))
}

/// The box `[x0, y0, x1, y1]` of `node` (an element of the `<svg>` `root`) in pixels, when the `<svg>` draws in `area`
/// (`getBoundingClientRect`). `None` when `node` draws nothing.
pub fn pixel_box<M: GeometryMath>(doc: &Document, styles: &Styles, root: NodeId, area: (f32, f32, f32, f32), node: NodeId) -> Option<[f32; 4]> {
    let on = On::new(doc, Some(styles), styles.groups(), root, (area.2, area.3));
    let map = map_of::<M>(&on, area, node)?;
    let mut span = None;
    extent::<M>(&on, node, map, &mut span);
    span
}

/// The box `[x0, y0, x1, y1]` of `node` in its own user space, before its `transform` (`getBBox`). `None` when `node` draws nothing.
pub fn user_box<M: GeometryMath>(doc: &Document, styles: &Styles, node: NodeId) -> Option<[f32; 4]> {
    let root = std::iter::successors(Some(node), |&n| doc.parent(n).filter(|&p| doc.element_name(p) == "g" || doc.element_name(p) == "svg")).last()?;
    let mut span = None;
    extent::<M>(&On::new(doc, Some(styles), styles.groups(), root, (0.0, 0.0)), node, Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), &mut span);
    span
}

/// The elements of the `<svg>` `root` (drawn in `area`) under the pixel point `at`, the topmost first. Each shape or `text` that is painted
/// and that takes pointer events comes before the `g` that holds it. A fill is hit inside its outline (non-zero rule), a stroke inside its
/// width around the box of the shape. `root` itself is not listed.
pub fn hits<M: GeometryMath>(doc: &Document, styles: &Styles, root: NodeId, area: (f32, f32, f32, f32), at: (f32, f32), out: &mut Vec<NodeId>) {
    hit_walk::<M>(&On::new(doc, Some(styles), styles.groups(), root, (area.2, area.3)), root, root_map(doc, root, area), at, out);
}

fn hit_walk<M: GeometryMath>(on: &On<'_>, node: NodeId, map: Map, at: (f32, f32), out: &mut Vec<NodeId>) -> bool {
    let doc = on.doc;
    let mut any = false;
    let kids: Vec<NodeId> = doc.children(node).filter(|&c| matches!(doc.data(c), NodeData::Element { .. })).collect();
    for child in kids.into_iter().rev() {
        let Some(style) = on.style(child) else { continue };
        let map = on.matrix::<M>(child, map);
        let name = doc.element_name(child);
        if name == "g" {
            if hit_walk::<M>(on, child, map, at, out) {
                out.push(child);
                any = true;
            }
            continue;
        }
        if style.get(Property::Visibility) != Value::Keyword(bare_css::values::Keyword::Visible) || style.get(Property::PointerEvents) == Value::Keyword(bare_css::values::Keyword::None) {
            continue;
        }
        let (fill, stroke) = paint_of(style);
        let hit = if name == "text" {
            let mut span = None;
            extent::<M>(on, child, map, &mut span);
            fill.is_some() && span.is_some_and(|b| at.0 >= b[0] && at.0 <= b[2] && at.1 >= b[1] && at.1 <= b[3])
        } else {
            let subs = shape::<M>(on, child, name, map.s);
            let wind = winding(subs.iter().map(|s| s.pts.iter().map(|&p| map.at(p))), at);
            let filled = fill.is_some() && if evenodd(on, child) { wind & 1 != 0 } else { wind != 0 };
            filled || stroke.is_some() && {
                let half = Stroke::of(on, child, map.s).half;
                let mut span = None;
                subs.iter().flat_map(|s| s.pts.iter()).for_each(|&p| grow(&mut span, map.at(p)));
                span.is_some_and(|b| at.0 >= b[0] - half && at.0 <= b[2] + half && at.1 >= b[1] - half && at.1 <= b[3] + half)
            }
        };
        if hit {
            out.push(child);
            any = true;
        }
    }
    any
}

/// The winding number of the closed polygons `polys` around `p`.
fn winding<I: Iterator<Item = (f32, f32)>>(polys: impl Iterator<Item = I>, p: (f32, f32)) -> i32 {
    let mut w = 0;
    for poly in polys {
        let pts: Vec<(f32, f32)> = poly.collect();
        for (i, &a) in pts.iter().enumerate() {
            let b = pts[(i + 1) % pts.len()];
            let side = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
            if a.1 <= p.1 && b.1 > p.1 && side > 0.0 {
                w += 1;
            } else if a.1 > p.1 && b.1 <= p.1 && side < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

fn walk(on: &On<'_>, node: NodeId, map: Map, opacity: f32, out: Out<'_>, buf: &mut Vec<(f32, f32)>) {
    let doc = on.doc;
    // A page with no such attribute and no such style asks nothing for each element.
    let cut = doc.find_atom("clip-path").is_some() || doc.find_atom("mask").is_some() || on.boxes;
    for child in doc.children(node) {
        if !matches!(doc.data(child), NodeData::Element { .. }) {
            continue;
        }
        // A `display:none` element has no style, and nothing inside it is drawn.
        let Some(style) = on.look(child) else { continue };
        let map = on.matrix::<NativeMath>(child, map);
        let ends = if cut { on.open(child, map, out) } else { Some(0) };
        let Some(ends) = ends else { continue };
        element(on, child, style, map, opacity, out, buf);
        for _ in 0..ends {
            out(Shape::End);
        }
    }
}

/// Draw one element, and what is inside it when it is a `g`.
fn element(on: &On<'_>, child: NodeId, style: &ComputedStyle, map: Map, opacity: f32, out: Out<'_>, buf: &mut Vec<(f32, f32)>) {
    let doc = on.doc;
    let own = match style.get(Property::Opacity) {
        Value::Number(n) if n < 1.0 && on.via[0].is_none() => n,
        _ => attr(doc, child, "opacity").and_then(alpha).unwrap_or(1.0),
    };
    let name = doc.element_name(child);
    if own < 1.0 && many(on, child, name, style) {
        let all = own * opacity;
        if all > 0.0 {
            out(Shape::Fade((all * 255.0).round() as u8));
            inside(on, child, (style, name), map, 1.0, out, buf);
            out(Shape::End);
        }
        return;
    }
    inside(on, child, (style, name), map, own * opacity, out, buf);
}

/// Can the element draw two shapes, one over the other?
fn many(on: &On<'_>, node: NodeId, name: &str, style: &ComputedStyle) -> bool {
    match name {
        "g" | "a" | "svg" => on.doc.children(node).filter(|&c| matches!(on.doc.data(c), NodeData::Element { .. })).nth(1).is_some(),
        "use" => true,
        _ => matches!(on.paint(node, style), (Some(_), Some(_))) || marked(on),
    }
}

/// `element` with its opacity known.
fn inside(on: &On<'_>, child: NodeId, (style, name): (&ComputedStyle, &str), map: Map, opacity: f32, out: Out<'_>, buf: &mut Vec<(f32, f32)>) {
    match name {
        "g" | "a" => return walk(on, child, map, opacity, out, buf),
        "use" => return uses::draw(on, child, map, opacity, out, buf),
        "svg" => return uses::nested(on, child, map, opacity, out, buf),
        _ => {}
    }
    let (fill, stroke) = on.paint(child, style);
    let of = |name, p| on.nearest(child, name, p).and_then(Given::alpha).unwrap_or(1.0) * opacity;
    // A uniform scale and a move keep letters in one color as text: the glyph cache draws them, crisp. Any other matrix and any other paint
    // draws their outlines.
    let m = map.m;
    let upright = m[1].abs() < 1e-6 && m[2].abs() < 1e-6 && m[0] > 0.0 && (m[0] - m[3]).abs() <= m[0] * 1e-4;
    let plain = name == "text" && upright && !matches!(fill, Some(Ink::Server(_)));
    let letters = |out: Out<'_>| {
        if let Some(Ink::Color(c)) = fill
            && let Some(color) = fade(c, of("fill-opacity", Property::FillOpacity))
        {
            text(on, child, Metrics::of(style), color, map, out);
        }
    };
    if plain && stroke.is_none() {
        return letters(out);
    }
    let path = curves::outline(on, child, name);
    // A box and a thin line with a gradient need polygons.
    let subs = std::cell::LazyCell::new(|| shape::<NativeMath>(on, child, name, map.s));
    if path.as_ref().is_none_or(Vec::is_empty) {
        return;
    }
    let shaded = |out: Out<'_>, id: u32, k: f32, (segs, how): (Vec<Seg>, How)| {
        // A line thinner than a pixel is paler: only a color can do that.
        let can = !matches!(how, How::Thin { width } if width < 1.0);
        if can && !segs.is_empty() && let Some(server) = on.server(id, child, map, k) {
            out(Shape::ShadePath(&segs, how, server));
        }
        can
    };
    let curved = |out: Out<'_>, c: u32, k: f32, (segs, how): (Vec<Seg>, How)| {
        if !segs.is_empty()
            && let Some(color) = fade(c, k)
        {
            out(Shape::Path(&segs, color, how));
        }
    };
    let put = |out: Out<'_>, ink: Ink, k: f32, buf: &[(f32, f32)], evenodd: bool| match ink {
        _ if buf.is_empty() => {}
        Ink::Color(c) => {
            if let Some(color) = fade(c, k) {
                out(Shape::Poly(buf, color, evenodd));
            }
        }
        Ink::Server(id) => {
            if let Some(server) = on.server(id, child, map, k) {
                out(Shape::Shade(buf, evenodd, server));
            }
        }
    };
    let order = match on.nearest(child, "paint-order", Property::PaintOrder) {
        None => [0, 1, 2],
        Some(Given::Text(t)) => order(t.split_whitespace()),
        Some(Given::Css(v)) => on.styles.map_or([0, 1, 2], |s| order_of(s, v)),
    };
    let rule = name != "text" && evenodd(on, child);
    for part in order {
        match (part, fill, stroke) {
            (0, Some(_), _) if plain => letters(out),
            (0, Some(Ink::Color(c)), _) if let Some(path) = &path => curved(out, c, of("fill-opacity", Property::FillOpacity), crisp(on, child, curves::fill(path, name, map, rule))),
            (1, _, Some(Ink::Color(c))) if let Some(path) = &path => curved(out, c, of("stroke-opacity", Property::StrokeOpacity), curves::line(path, name, map, &Stroke::of(on, child, 1.0))),
            (0, Some(Ink::Server(id)), _) if let Some(path) = &path && shaded(out, id, of("fill-opacity", Property::FillOpacity), curves::fill(path, name, map, rule)) => {}
            (1, _, Some(Ink::Server(id))) if let Some(path) = &path && shaded(out, id, of("stroke-opacity", Property::StrokeOpacity), curves::line(path, name, map, &Stroke::of(on, child, 1.0))) => {}
            (0, Some(ink), _) => {
                buf.clear();
                for sub in subs.iter() {
                    if sub.pts.len() > 1 {
                        contour(buf, sub.pts.iter().map(|&p| map.at(p)));
                    }
                }
                put(out, ink, of("fill-opacity", Property::FillOpacity), buf, rule);
            }
            (1, _, Some(ink)) => {
                let st = Stroke::of(on, child, map.s);
                buf.clear();
                for sub in subs.iter() {
                    st.add(sub, map, buf);
                }
                put(out, ink, of("stroke-opacity", Property::StrokeOpacity), buf, false);
            }
            _ => {}
        }
        if part == 2 && marked(on) {
            let width = Stroke::of(on, child, 1.0).half * 2.0;
            on.markers(child, name, map, opacity, width, out, buf);
        }
    }
}

/// Can a shape of the page have a marker?
fn marked(on: &On<'_>) -> bool {
    on.doc.find_atom("marker").is_some()
}

/// Whether the `fill-rule` of the shape `node` is `evenodd`.
fn evenodd(on: &On<'_>, node: NodeId) -> bool {
    on.nearest(node, "fill-rule", Property::FillRule).is_some_and(|v| v.word() == "evenodd")
}

impl Map {
    fn new(own: [f32; 6]) -> Map {
        Map::made(own.map(f64::from), [1.0, 1.0, 0.0, 0.0])
    }

    fn made(own: [f64; 6], out: [f32; 4]) -> Map {
        let [a, b, c, d, e, f] = own.map(|v| v as f32);
        let [kx, ky, x, y] = out;
        let m = [kx * a, ky * b, kx * c, ky * d, kx * e + x, ky * f + y];
        Map { m, s: (m[0] * m[3] - m[1] * m[2]).abs().sqrt(), own, out }
    }

    /// The move of this map. It is added to the points in the numbers of a raster tile, so it keeps the bits that 32 bits have no place for.
    fn by(self) -> (f64, f64) {
        let ([.., e, f], [kx, ky, x, y]) = (self.own, self.out);
        (f64::from(kx * e as f32) + f64::from(x), f64::from(ky * f as f32) + f64::from(y))
    }

    fn at(self, (x, y): (f32, f32)) -> (f32, f32) {
        let m = self.m;
        (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
    }

    /// This map after `t`: a point goes through `t` first.
    fn then(self, t: [f32; 6]) -> Map {
        self.after(t.map(f64::from))
    }

    fn after(self, t: [f64; 6]) -> Map {
        Map::made(times(self.own, t), self.out)
    }
}

/// The matrix that does `t` first and `m` after it.
fn times(m: [f64; 6], t: [f64; 6]) -> [f64; 6] {
    let [a, b, c, d, e, f] = m;
    [a * t[0] + c * t[1], b * t[0] + d * t[1], a * t[2] + c * t[3], b * t[2] + d * t[3], a * t[4] + c * t[5] + e, b * t[4] + d * t[5] + f]
}

/// The matrix of a `transform` attribute (SVG 1.1 grammar). A list that does not parse is no transform, as in Chrome.
fn transform(v: &str) -> Option<[f64; 6]> {
    let mut map = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut rest = v.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    while !rest.is_empty() {
        let (name, tail) = rest.split_once('(')?;
        let (args, tail) = tail.split_once(')')?;
        let n: Vec<f64> = args.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| bare_css::path::number(t.as_bytes()).filter(|&(n, len)| len == t.len() && n.is_finite()).map(|n| f64::from(n.0))).collect::<Option<_>>()?;
        let t = match (name.trim(), n.as_slice()) {
            ("matrix", &[a, b, c, d, e, f]) => [a, b, c, d, e, f],
            ("translate", &[x]) => [1.0, 0.0, 0.0, 1.0, x, 0.0],
            ("translate", &[x, y]) => [1.0, 0.0, 0.0, 1.0, x, y],
            ("scale", &[x]) => [x, 0.0, 0.0, x, 0.0, 0.0],
            ("scale", &[x, y]) => [x, 0.0, 0.0, y, 0.0, 0.0],
            ("rotate", &[a]) => {
                let (s, c) = a.to_radians().sin_cos();
                [c, s, -s, c, 0.0, 0.0]
            }
            ("rotate", &[a, x, y]) => {
                let (s, c) = a.to_radians().sin_cos();
                [c, s, -s, c, x - c * x + s * y, y - s * x - c * y]
            }
            ("skewX", &[a]) => [1.0, 0.0, a.to_radians().tan(), 1.0, 0.0, 0.0],
            ("skewY", &[a]) => [1.0, a.to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => return None,
        };
        map = times(map, t);
        rest = tail.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
    }
    Some(map)
}

/// The first number of a list attribute (`x`, `y`, `dx`, `dy`), in user units: a number, `px`, `em` of the font size `em` or a percentage of `of`.
fn first_len(doc: &Document, node: NodeId, name: &str, em: f32, of: f32) -> Option<f32> {
    let v = attr(doc, node, name)?.split(|c: char| c == ',' || c.is_whitespace()).find(|t| !t.is_empty())?;
    let times = |n: &str, k: f32| n.parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| n * k);
    if let Some(n) = v.strip_suffix("em") {
        times(n, em)
    } else if let Some(n) = v.strip_suffix('%') {
        times(n, of / 100.0)
    } else {
        num(v)
    }
}

/// (x, y, dx, dy, the letters, the text node) of a run.
type Run = (Option<f32>, Option<f32>, f32, f32, String, NodeId);

/// The runs of the `text` element `node`, in document order, with the spaces collapsed. The positions of an element go to the run that
/// comes next. `em` is the font size and `view` the size of the user space, for the units of `x`, `y`, `dx` and `dy`.
fn runs(doc: &Document, node: NodeId, em: f32, view: (f32, f32)) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut pending = (None, None, 0.0, 0.0);
    let mut stack = vec![node];
    let mut order = Vec::new();
    // The nodes in document order, each element before what is inside it.
    while let Some(n) = stack.pop() {
        order.push(n);
        if n == node || matches!(doc.data(n), NodeData::Element { .. }) && matches!(doc.element_name(n), "tspan" | "a") {
            let kids: Vec<_> = doc.children(n).collect();
            stack.extend(kids.into_iter().rev());
        }
    }
    for n in order {
        match doc.data(n) {
            NodeData::Element { .. } if n == node || matches!(doc.element_name(n), "tspan" | "a") => {
                let l = |name, of| first_len(doc, n, name, em, of);
                pending = (l("x", view.0).or(pending.0), l("y", view.1).or(pending.1), pending.2 + l("dx", view.0).unwrap_or(0.0), pending.3 + l("dy", view.1).unwrap_or(0.0));
            }
            &NodeData::Text(span) => {
                runs.push((pending.0, pending.1, pending.2, pending.3, doc.text(span).to_string(), n));
                pending = (None, None, 0.0, 0.0);
            }
            _ => {}
        }
    }
    // The spaces collapse across the runs, and the text loses its spaces at both ends.
    let mut space = true;
    for r in &mut runs {
        let mut t = String::with_capacity(r.4.len());
        for c in r.4.chars() {
            if c.is_whitespace() {
                if !space {
                    t.push(' ');
                }
                space = true;
            } else {
                t.push(c);
                space = false;
            }
        }
        r.4 = t;
    }
    if let Some(last) = runs.iter_mut().rev().find(|r| !r.4.is_empty()) {
        last.4.truncate(last.4.trim_end().len());
    }
    runs
}

/// The advance of the letters `start` to `start + n` of `part` (`getComputedTextLength`, `getSubStringLength`), in user units. `part` is the
/// `text` element `text`, or a `tspan` in it: the spaces collapse across the whole `text`. `None` when `start` is not before the end.
pub fn text_length(doc: &Document, text: NodeId, part: NodeId, m: &Metrics, start: usize, n: usize) -> Option<f32> {
    let runs = runs(doc, text, m.size, (0.0, 0.0));
    let inside = |r: &Run| std::iter::successors(doc.parent(r.5), |&p| if p == text { None } else { doc.parent(p) }).any(|p| p == part);
    let mut chars = runs.iter().filter(|r| inside(r)).flat_map(|r| r.4.chars()).skip(start).peekable();
    chars.peek()?;
    let part: String = chars.take(n).collect();
    Some(bare_layout::controls::text_width(m, &part))
}

/// How far a baseline name moves the letters down from the `y` (in user units). Chrome's values for Noto Sans: the other names, and the two that
/// Chrome does not know (`text-top`, `text-bottom`), leave the letters where they are.
fn baseline_offset(name: &str, m: &Metrics) -> f32 {
    match name.trim() {
        "middle" => m.half_x_height(),
        "central" => (m.ascent - m.descent) / 2.0,
        "hanging" => m.ascent * 0.8,
        "mathematical" => m.ascent / 2.0,
        "text-before-edge" => m.ascent,
        "ideographic" | "text-after-edge" => -m.descent,
        _ => 0.0,
    }
}

/// The baseline of a run: `dominant-baseline` of its element or the nearest one above it, or `alignment-baseline` of its own element.
fn baseline_shift(on: &On<'_>, text_node: NodeId, m: &Metrics) -> f32 {
    let Some(parent) = on.doc.parent(text_node) else { return 0.0 };
    attr(on.doc, parent, "dominant-baseline")
        .is_none()
        .then(|| attr(on.doc, parent, "alignment-baseline"))
        .flatten()
        .or_else(|| on.nearest(parent, "dominant-baseline", Property::DominantBaseline).map(Given::word))
        .map_or(0.0, |v| baseline_offset(v, m))
}

/// The runs of the `text` element `node` and where each one starts: `(x, baseline, index of the run)` in user units. The runs of a chunk (one
/// `x`) move together for `text-anchor`.
fn lay(on: &On<'_>, node: NodeId, m: &Metrics) -> (Vec<Run>, Vec<(f32, f32, usize)>) {
    let doc = on.doc;
    let runs = runs(doc, node, m.size, on.view);
    // The attributes are rare: a page that has none skips the walk up the tree for each run.
    let shifts = on.css || doc.find_atom("dominant-baseline").is_some() || doc.find_atom("alignment-baseline").is_some();
    // `text-anchor` from the `text` or the nearest element above it: 0 start, 0.5 middle, 1 end.
    let anchor = on.nearest(node, "text-anchor", Property::TextAnchor)
        .map_or(0.0, |v| match v.word() {
            "middle" => 0.5,
            "end" => 1.0,
            _ => 0.0,
        });
    let (mut x, mut y) = (0.0, 0.0);
    let mut placed: Vec<(f32, f32, usize)> = Vec::with_capacity(runs.len());
    let mut chunk = 0;
    let shift = |placed: &mut Vec<(f32, f32, usize)>, from: usize, end: f32| {
        if let Some(&(x0, _, _)) = placed.get(from) {
            let w = end - x0;
            for p in &mut placed[from..] {
                p.0 -= w * anchor;
            }
        }
    };
    for (i, r) in runs.iter().enumerate() {
        if r.0.is_some() && i > 0 {
            shift(&mut placed, chunk, x);
            chunk = placed.len();
        }
        x = r.0.unwrap_or(x) + r.2;
        y = r.1.unwrap_or(y) + r.3;
        placed.push((x, y + if shifts { baseline_shift(on, r.5, m) } else { 0.0 }, i));
        x += bare_layout::controls::text_width(m, &r.4);
    }
    shift(&mut placed, chunk, x);
    (runs, placed)
}

/// Draw the letters of the `text` element `node`, whose user space has only a uniform scale and a move.
fn text(on: &On<'_>, node: NodeId, m: Metrics, color: u32, map: Map, out: Out<'_>) {
    let (runs, placed) = lay(on, node, &m);
    for (x, y, i) in placed.into_iter().filter(|p| !runs[p.2].4.is_empty()) {
        let (px, py) = map.at((x, y));
        out(Shape::Text { x: px, baseline: py, size: m.size * map.s, color, face: m.face, text: &runs[i].4 });
    }
}

/// The outlines of the letters of the `text` element `node`, in user units.
fn outlines(on: &On<'_>, node: NodeId) -> Vec<Verb> {
    let Some(style) = on.style(node) else { return Vec::new() };
    let m = Metrics::of(style);
    let slant = style.get(Property::FontStyle) != Value::Keyword(bare_css::values::Keyword::Normal);
    let (runs, placed) = lay(on, node, &m);
    let segs: Vec<Seg> = placed.into_iter().flat_map(|(x, y, i)| crate::run_outline(&m, &runs[i].4, (x, y), (0.0, 0.0), slant)).collect();
    crate::stroke::path_of(&segs)
}

/// Add a contour to a polygon list.
fn contour(out: &mut Vec<(f32, f32)>, pts: impl Iterator<Item = (f32, f32)>) {
    if !out.is_empty() {
        out.push((f32::NAN, f32::NAN));
    }
    out.extend(pts);
}

/// The points of a `line`, a `polyline` or a `polygon`.
fn points(on: &On<'_>, node: NodeId, name: &str) -> Vec<(f32, f32)> {
    if name == "line" {
        let l = |n: &str| len(on.doc, node, n, if n.starts_with('x') { on.view.0 } else { on.view.1 });
        return vec![(l("x1"), l("y1")), (l("x2"), l("y2"))];
    }
    let list = attr(on.doc, node, "points").unwrap_or("").split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty());
    let nums: Vec<f32> = list.map_while(|t| t.parse().ok()).collect();
    nums.chunks_exact(2).map(|c| (c[0], c[1])).collect()
}

/// The box `(x, y, w, h)` of a `rect` and its two radii. `None`: it has no area.
#[allow(clippy::type_complexity)]
fn given_rect(on: &On<'_>, node: NodeId) -> Option<((f32, f32, f32, f32), (f32, f32))> {
    let (doc, (vw, vh)) = (on.doc, on.view);
    let own = |n: &str, p: Property, of: f32| if on.css { on.own(node, n, p) } else { attr(doc, node, n).map(Given::Text) }.and_then(|g| g.len(of));
    let size = |n: &str, p: Property, of: f32| match on.style(node).map(|s| s.get(p)) {
        Some(v @ Value::Length(_)) => Given::Css(v).len(of),
        _ => attr(doc, node, n).and_then(|v| Given::Text(v).len(of)),
    };
    let (x, y) = (own("x", Property::X, vw).unwrap_or(0.0), own("y", Property::Y, vh).unwrap_or(0.0));
    let (w, h) = (size("width", Property::Width, vw).unwrap_or(0.0), size("height", Property::Height, vh).unwrap_or(0.0));
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (rx, ry) = (own("rx", Property::Rx, vw), own("ry", Property::Ry, vh));
    Some(((x, y, w, h), (rx.or(ry).unwrap_or(0.0).clamp(0.0, w / 2.0), ry.or(rx).unwrap_or(0.0).clamp(0.0, h / 2.0))))
}

/// The polylines of a shape, in user units. `s`: pixels for each unit, to choose how many segments a curve needs.
fn shape<M: GeometryMath>(on: &On<'_>, node: NodeId, name: &str, s: f32) -> Vec<Sub> {
    match name {
        "path" => attr(on.doc, node, "d").map_or_else(Vec::new, |d| path::<M>(d, s)),
        "line" | "polyline" | "polygon" => vec![Sub { pts: points(on, node, name), closed: name == "polygon" }],
        "rect" => given_rect(on, node).map_or_else(Vec::new, |(r, q)| {
            let (mut steps, mut flat) = (Vec::new(), Flat::default());
            curves::rect(&mut steps, r, q);
            steps.into_iter().for_each(|v| flat.add::<M>(v, s));
            flat.subs
        }),
        "text" => {
            let mut flat = Flat::default();
            outlines(on, node).into_iter().for_each(|v| flat.add::<M>(v, s));
            flat.subs
        }
        "circle" | "ellipse" => {
            let (cx, cy, rx, ry) = round(on, node, name);
            if rx <= 0.0 || ry <= 0.0 {
                return Vec::new();
            }
            let n = ((rx.max(ry) * s * 6.0).ceil() as usize).clamp(16, 360);
            // The corners of a polygon are on the curve, so it holds less than the curve: a larger radius gives the same area.
            let k = fit::<M>(n);
            let pts = (0..n).map(|i| {
                let t = std::f32::consts::TAU * i as f32 / n as f32;
                (cx + rx * k * M::cos(t), cy + ry * k * M::sin(t))
            });
            vec![Sub { pts: pts.collect(), closed: true }]
        }
        _ => Vec::new(),
    }
}

/// The middle and the two radii of a `circle` or an `ellipse`.
fn round(on: &On<'_>, node: NodeId, name: &str) -> (f32, f32, f32, f32) {
    let own = |n: &str, p: Property, of: f32| if on.css { on.own(node, n, p) } else { attr(on.doc, node, n).map(Given::Text) }.and_then(|g| g.len(of));
    let (rx, ry) = if name == "circle" {
        let r = own("r", Property::R, on.diagonal());
        (r, r)
    } else {
        let (rx, ry) = (own("rx", Property::Rx, on.view.0), own("ry", Property::Ry, on.view.1));
        (rx.or(ry), ry.or(rx))
    };
    let at = |n: &str, p: Property, of: f32| own(n, p, of).unwrap_or(0.0);
    (at("cx", Property::Cx, on.view.0), at("cy", Property::Cy, on.view.1), rx.unwrap_or(0.0), ry.unwrap_or(0.0))
}

/// The stroke of a shape: its width in pixels, the end of a line, the corner of two lines and the limit of a miter.
/// `dash`: the lengths of the dashes and gaps in pixels (empty for a solid stroke), and `offset` the place on the path where they start.
struct Stroke {
    half: f32,
    cap: u8,
    join: u8,
    miter: f32,
    dash: Vec<f32>,
    offset: f32,
    /// `vector-effect: non-scaling-stroke`: the widths are in pixels.
    fixed: bool,
}

/// The value of `name` in the `style` attribute of `node`: the last declaration of it, without `!important`.
fn inline<'a>(doc: &'a Document, node: NodeId, name: &str) -> Option<&'a str> {
    let decls = attr(doc, node, "style")?.split(';').filter_map(|d| d.split_once(':'));
    decls.filter(|(n, _)| n.trim().eq_ignore_ascii_case(name)).last().map(|(_, v)| v.trim().trim_end_matches("!important").trim_end())
}

/// `stroke-dasharray` in user units: the list twice when its count is odd. Empty for `none`, a bad value, a negative length or a zero sum (SVG 2).
fn dash_array(v: &str) -> Vec<f32> {
    let parts: Option<Vec<f32>> = v.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| num(t).filter(|n| *n >= 0.0)).collect();
    even(parts.unwrap_or_default())
}

/// A dash list as the painter takes it: the list twice when its count is odd, and empty for a zero sum.
fn even(mut list: Vec<f32>) -> Vec<f32> {
    if list.iter().sum::<f32>() <= 0.0 {
        return Vec::new();
    }
    if list.len() % 2 == 1 {
        list.extend_from_within(..);
    }
    list
}

/// `stroke-dasharray` (user units) and `stroke-dashoffset` of `node`, each from the nearest element up to the `<svg>` `root` that has it in the
/// cascade (a style sheet or the `style` attribute) or as an attribute. The cascade beats the attribute of the same element. An offset of 0
/// in the cascade is its starting value, so the attribute is read then.
fn dash(doc: &Document, styles: &Styles, root: NodeId, node: NodeId) -> (Vec<f32>, f32) {
    let (mut array, mut offset, mut n) = (None, None, Some(node));
    while let Some(e) = n {
        let style = styles.style(e).filter(|st| st.has(groups::SVG));
        let cascade = |p| style.map_or(Value::Initial, |st| st.picture(p));
        let own = |name| inline(doc, e, name).or_else(|| attr(doc, e, name));
        if array.is_none() {
            array = match cascade(Property::StrokeDasharray) {
                Value::Grid(i) => match styles.grid(i) {
                    bare_css::grid::Grid::Dash(d) => Some(even(d.0.iter().map(|l| if let Length::Px(x) = *l { x } else { 0.0 }).collect())),
                    _ => None,
                },
                _ => own("stroke-dasharray").map(dash_array),
            };
        }
        if offset.is_none() {
            offset = match cascade(Property::StrokeDashoffset) {
                Value::Length(Length::Px(x)) if x != 0.0 => Some(x),
                _ => own("stroke-dashoffset").and_then(num),
            };
        }
        n = if e == root || array.is_some() && offset.is_some() { None } else { doc.parent(e) };
    }
    (array.unwrap_or_default(), offset.unwrap_or(0.0))
}

impl Stroke {
    /// Read the `style` attribute or the attributes of the shape, or of the nearest element above it that has them, up to the `<svg>`.
    /// The dash comes from `dash`.
    fn of(on: &On<'_>, node: NodeId, s: f32) -> Stroke {
        let word = |name: &str, p: Property, list: &[&str]| on.nearest(node, name, p).and_then(|v| list.iter().position(|w| v.word() == *w)).unwrap_or(0) as u8;
        let (dash, offset) = on.styles.map_or((Vec::new(), 0.0), |styles| dash(on.doc, styles, on.root, node));
        let fixed = (on.css || on.doc.find_atom("vector-effect").is_some()) && on.own(node, "vector-effect", Property::VectorEffect).is_some_and(|v| v.word() == "non-scaling-stroke");
        let s = if fixed { 1.0 } else { s };
        Stroke {
            half: on.nearest(node, "stroke-width", Property::StrokeWidth).and_then(|v| v.len(on.diagonal())).filter(|w| *w >= 0.0).unwrap_or(1.0) * s / 2.0,
            cap: word("stroke-linecap", Property::StrokeLinecap, &["butt", "round", "square"]),
            join: word("stroke-linejoin", Property::StrokeLinejoin, &["miter", "round", "bevel"]),
            miter: on.nearest(node, "stroke-miterlimit", Property::StrokeMiterlimit).and_then(|v| v.len(0.0)).filter(|m| *m >= 1.0).unwrap_or(4.0),
            dash: dash.into_iter().map(|d| d * s).collect(),
            offset: offset * s,
            fixed,
        }
    }

    /// Add the polygons of one polyline to `out`.
    fn add(&self, sub: &Sub, map: Map, out: &mut Vec<(f32, f32)>) {
        let hw = self.half;
        if hw <= 0.0 {
            return;
        }
        let mut p: Vec<(f32, f32)> = Vec::with_capacity(sub.pts.len());
        for &q in &sub.pts {
            let q = map.at(q);
            if p.last().is_none_or(|l| (l.0 - q.0).hypot(l.1 - q.1) > 1e-4) {
                p.push(q);
            }
        }
        if sub.closed && p.len() > 1 && (p[0].0 - p[p.len() - 1].0).hypot(p[0].1 - p[p.len() - 1].1) <= 1e-4 {
            p.pop();
        }
        if self.dash.is_empty() || p.len() < 2 {
            self.line(&p, sub.closed, out);
            return;
        }
        for mut piece in self.dashes(&p, sub.closed) {
            piece.dedup_by(|b, a| (a.0 - b.0).hypot(a.1 - b.1) <= 1e-4);
            self.line(&piece, false, out);
        }
    }

    /// The dashes of a polyline in pixels: the open polylines that `dash` and `offset` keep, in order.
    fn dashes(&self, p: &[(f32, f32)], closed: bool) -> Vec<Vec<(f32, f32)>> {
        let total: f32 = self.dash.iter().sum();
        let (mut pos, mut i) = (self.offset.rem_euclid(total), 0);
        while pos >= self.dash[i] {
            pos -= self.dash[i];
            i = (i + 1) % self.dash.len();
        }
        let mut left = self.dash[i] - pos;
        let (mut out, mut cur) = (Vec::new(), if i % 2 == 0 { vec![p[0]] } else { Vec::new() });
        let n = p.len();
        for k in 0..if closed { n } else { n - 1 } {
            let (a, b) = (p[k], p[(k + 1) % n]);
            let l = (b.0 - a.0).hypot(b.1 - a.1);
            let mut t = 0.0;
            while l - t > left {
                t += left;
                cur.push((a.0 + (b.0 - a.0) * t / l, a.1 + (b.1 - a.1) * t / l));
                if i % 2 == 0 {
                    out.push(std::mem::take(&mut cur));
                }
                i = (i + 1) % self.dash.len();
                left = self.dash[i];
            }
            left -= l - t;
            if i % 2 == 0 {
                cur.push(b);
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    /// Add the polygons of one polyline in pixels, without repeated points.
    fn line(&self, p: &[(f32, f32)], closed: bool, out: &mut Vec<(f32, f32)>) {
        let hw = self.half;
        if p.is_empty() {
            return;
        }
        if p.len() == 1 {
            // A point: a disc for a round cap, a square for a square one.
            match self.cap {
                1 => disc(out, p[0], hw),
                2 => poly(out, &[(p[0].0 - hw, p[0].1 - hw), (p[0].0 + hw, p[0].1 - hw), (p[0].0 + hw, p[0].1 + hw), (p[0].0 - hw, p[0].1 + hw)]),
                _ => {}
            }
            return;
        }
        let n = p.len();
        let segments = if closed { n } else { n - 1 };
        let dir = |i: usize| {
            let (a, b) = (p[i % n], p[(i + 1) % n]);
            let l = (b.0 - a.0).hypot(b.1 - a.1);
            ((b.0 - a.0) / l, (b.1 - a.1) / l)
        };
        for i in 0..segments {
            let (a, b, d) = (p[i % n], p[(i + 1) % n], dir(i));
            let m = (-d.1 * hw, d.0 * hw);
            poly(out, &[(a.0 + m.0, a.1 + m.1), (b.0 + m.0, b.1 + m.1), (b.0 - m.0, b.1 - m.1), (a.0 - m.0, a.1 - m.1)]);
            // The corner with the next segment.
            if i + 1 < segments || closed {
                self.corner(out, b, d, dir(i + 1));
            }
        }
        if !closed {
            for (end, d, sign) in [(p[0], dir(0), -1.0), (p[n - 1], dir(n - 2), 1.0)] {
                match self.cap {
                    1 => disc(out, end, hw),
                    2 => {
                        let (m, e) = ((-d.1 * hw, d.0 * hw), (d.0 * hw * sign, d.1 * hw * sign));
                        poly(out, &[(end.0 + m.0, end.1 + m.1), (end.0 + m.0 + e.0, end.1 + m.1 + e.1), (end.0 - m.0 + e.0, end.1 - m.1 + e.1), (end.0 - m.0, end.1 - m.1)]);
                    }
                    _ => {}
                }
            }
        }
    }

    /// The join at `v` between a line that goes in the direction `d0` and one that goes in `d1`.
    fn corner(&self, out: &mut Vec<(f32, f32)>, v: (f32, f32), d0: (f32, f32), d1: (f32, f32)) {
        let hw = self.half;
        let (cross, dot) = (d0.0 * d1.1 - d0.1 * d1.0, d0.0 * d1.0 + d0.1 * d1.1);
        if cross.abs() < 1e-4 && dot > 0.0 {
            return;
        }
        // The outer side of the turn.
        let side = if cross > 0.0 { -1.0 } else { 1.0 };
        let (n0, n1) = ((-d0.1 * hw * side, d0.0 * hw * side), (-d1.1 * hw * side, d1.0 * hw * side));
        let (a, b) = ((v.0 + n0.0, v.1 + n0.1), (v.0 + n1.0, v.1 + n1.1));
        match self.join {
            // A round join of a small turn (a piece of a curve) is a bevel: the difference is far under a pixel.
            1 if dot < 0.95 => disc(out, v, hw),
            0 if 1.0 / ((1.0 + dot) / 2.0).max(1e-6).sqrt() <= self.miter => {
                let k = 1.0 / (1.0 + dot);
                poly(out, &[v, a, (v.0 + (n0.0 + n1.0) * k, v.1 + (n0.1 + n1.1) * k), b]);
            }
            _ => poly(out, &[v, a, b]),
        }
    }
}

/// Add a polygon with the winding that every piece of a stroke has: the negative one. A reversed polygon is turned.
fn poly(out: &mut Vec<(f32, f32)>, pts: &[(f32, f32)]) {
    let area: f32 = pts.iter().zip(pts.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    if !out.is_empty() {
        out.push((f32::NAN, f32::NAN));
    }
    if area > 0.0 {
        out.extend(pts.iter().rev());
    } else {
        out.extend_from_slice(pts);
    }
}

fn disc(out: &mut Vec<(f32, f32)>, c: (f32, f32), r: f32) {
    let n = ((r * 6.0).ceil() as usize).clamp(12, 96);
    let r = r * fit::<NativeMath>(n);
    let pts: Vec<(f32, f32)> = (0..n).map(|i| {
        let t = std::f32::consts::TAU * i as f32 / n as f32;
        (c.0 + r * t.cos(), c.1 + r * t.sin())
    }).collect();
    poly(out, &pts);
}

/// The factor for the radius of a regular polygon of `n` corners that gives the area of the circle.
fn fit<M: GeometryMath>(n: usize) -> f32 {
    let n = n as f32;
    (std::f32::consts::PI / (n / 2.0 * M::sin(std::f32::consts::TAU / n))).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
        path::<NativeMath>(d, 1.0).into_iter().map(|s| (s.pts, s.closed)).collect()
    }

    #[test]
    fn lines_relative_and_implicit_commands() {
        assert_eq!(pts("M1 2 L3 4 h2 v-1 z"), vec![(vec![(1.0, 2.0), (3.0, 4.0), (5.0, 4.0), (5.0, 3.0)], true)]);
        // Numbers after `m` are `l`, relative to the point before. Commas, signs and dots cut a number.
        assert_eq!(pts("m1 1 2 2-1.5.5"), vec![(vec![(1.0, 1.0), (3.0, 3.0), (1.5, 3.5)], false)]);
        // A segment after `z` starts at the start of the closed polyline.
        let two = pts("M0 0 L4 0 L4 4 z l0 3");
        assert_eq!((two.len(), two[1].0.clone(), two[1].1), (2, vec![(0.0, 0.0), (0.0, 3.0)], false));
    }

    #[test]
    fn a_mistake_ends_the_path_and_keeps_what_is_before() {
        assert_eq!(pts("M0 0 L1 1 L2"), vec![(vec![(0.0, 0.0), (1.0, 1.0)], false)]);
        assert_eq!(pts("L1 1"), vec![]);
        assert_eq!(pts("M0 0 X1 1 L5 5"), vec![]);
        // A lone point draws nothing, and `M x y z` keeps its dot.
        assert_eq!(pts("M3 3"), vec![]);
        assert_eq!(pts("M3 3z"), vec![(vec![(3.0, 3.0)], true)]);
    }

    #[test]
    fn curves_and_arcs_end_on_their_end_point() {
        for (d, end) in [("M0 0 C4 0 8 4 8 8", (8.0, 8.0)), ("M0 0 S4 4 8 8", (8.0, 8.0)), ("M0 0 Q8 0 8 8", (8.0, 8.0)), ("M0 0 T8 8", (8.0, 8.0)), ("M0 8 A8 8 0 0 1 8 0", (8.0, 0.0)), ("M0 8a8 8 0 0 1 8-8", (8.0, 0.0)), ("M0 8 A8 8 0 00 8 0", (8.0, 0.0)), ("M0 8 A1 1 0 0 1 8 0", (8.0, 0.0))] {
            let p = pts(d);
            let last = *p[0].0.last().expect("a point");
            assert!((last.0 - end.0).abs() < 1e-3 && (last.1 - end.1).abs() < 1e-3, "{d}: {last:?}");
            assert!(p[0].0.len() > 3, "{d}: a curve has more than its end points");
        }
        // The half circle of radius 8 passes through (4, 8 - 8 * sin 45 deg) and stays on the circle.
        let arc = &pts("M0 8 A8 8 0 0 1 16 8")[0].0;
        assert!(arc.iter().all(|&(x, y)| ((x - 8.0).hypot(y - 8.0) - 8.0).abs() < 0.01), "on the circle");
        assert!(arc.iter().all(|&(_, y)| y <= 8.0 + 1e-3), "the sweep flag chooses the upper half in a y-down space");
    }

    /// The area of the polygons of a stroke, by filling them in a canvas.
    fn coverage(st: &Stroke, sub: &Sub) -> f32 {
        let mut out = Vec::new();
        st.add(sub, Map::new([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), &mut out);
        let mut c = crate::canvas::Canvas::new(40, 40);
        c.pixels.fill(0xff00_0000);
        let bounds = c.bounds();
        c.fill_poly(&out, 0xffff_ffff, bounds);
        c.pixels.iter().map(|&p| (p & 0xff) as f32 / 255.0).sum()
    }

    /// Is the pixel at (x, y) of an SVG file drawn?
    fn inked(svg: &str, x: u32, y: u32) -> bool {
        let (w, _, px) = bitmap(svg).expect("an svg");
        px[(y * w + x) as usize] >> 24 > 128
    }

    #[test]
    fn a_dash_array_cuts_the_stroke() {
        let line = |a: &str| format!("<svg width=100 height=20><path d='M0 10 H100' stroke=red stroke-width=4 {a}/></svg>");
        let solid = line("");
        assert!(inked(&solid, 5, 10) && inked(&solid, 15, 10));
        // The attribute and the inline style give the same dashes: 10 on, 10 off, from the start of the path.
        for a in ["stroke-dasharray='10 10'", "stroke-dasharray='10,10'", "style='stroke-dasharray: 10px 10px'", "stroke-dasharray='10'", "stroke-dasharray='0 5' style='stroke-dasharray:10 10'"] {
            let c = line(a);
            assert!(inked(&c, 5, 10) && !inked(&c, 15, 10) && inked(&c, 25, 10), "{a}");
        }
        // The offset moves the dashes back along the path.
        for a in ["stroke-dasharray='10 10' stroke-dashoffset='10'", "style='stroke-dasharray:10 10; stroke-dashoffset:10'", "stroke-dasharray='10 10' stroke-dashoffset='-10'"] {
            let c = line(a);
            assert!(!inked(&c, 5, 10) && inked(&c, 15, 10), "{a}");
        }
        // A negative length, a zero sum or `none` draws the whole line.
        for a in ["stroke-dasharray='10 -1'", "stroke-dasharray='0 0'", "stroke-dasharray='none'", "stroke-dasharray='x'"] {
            let c = line(a);
            assert!(inked(&c, 5, 10) && inked(&c, 15, 10), "{a}");
        }
    }

    #[test]
    fn a_progress_ring_draws_only_its_arc() {
        // A circle starts at its right point and goes clockwise: a quarter of the length is the bottom right quarter (Chrome draws the same).
        for a in ["stroke-dasharray='251.3' stroke-dashoffset='188.5'", "style='stroke-dasharray:251.3;stroke-dashoffset:188.5'"] {
            let c = format!("<svg width=100 height=100><circle cx=50 cy=50 r=40 fill=none stroke=red stroke-width=10 {a}/></svg>");
            assert!(inked(&c, 78, 78), "{a}: the bottom right quarter");
            assert!(!inked(&c, 22, 22) && !inked(&c, 78, 22) && !inked(&c, 22, 78), "{a}: the other quarters");
        }
    }

    #[test]
    fn a_stroke_is_the_union_of_its_pieces() {
        let line = Sub { pts: vec![(5.0, 10.0), (25.0, 10.0)], closed: false };
        let st = |cap, join| Stroke { half: 2.0, cap, join, miter: 4.0, dash: Vec::new(), offset: 0.0, fixed: false };
        // 20 long and 4 wide. A square cap adds 2 at each end, a round one adds half a disc (6.28) at each end.
        assert!((coverage(&st(0, 0), &line) - 80.0).abs() < 0.5);
        assert!((coverage(&st(2, 0), &line) - 96.0).abs() < 0.5);
        assert!((coverage(&st(1, 0), &line) - (80.0 + 4.0 * std::f32::consts::PI)).abs() < 0.8);
        // Two arms of 80 that share 4 make a right angle. A miter join adds the corner square (4), a bevel join half of it (2).
        let corner = Sub { pts: vec![(5.0, 5.0), (25.0, 5.0), (25.0, 25.0)], closed: false };
        assert!((coverage(&st(0, 0), &corner) - 160.0).abs() < 0.5);
        assert!((coverage(&st(0, 2), &corner) - 158.0).abs() < 0.5);
        // A closed square of 20 with width 4: the ring 24 * 24 - 16 * 16.
        let square = Sub { pts: vec![(8.0, 8.0), (28.0, 8.0), (28.0, 28.0), (8.0, 28.0)], closed: true };
        assert!((coverage(&st(0, 0), &square) - (24.0 * 24.0 - 16.0 * 16.0)).abs() < 1.0);
        // Pieces that overlap are counted once.
        let back = Sub { pts: vec![(5.0, 10.0), (25.0, 10.0), (5.0, 10.0)], closed: false };
        assert!((coverage(&st(0, 0), &back) - 80.0).abs() < 1.0);
    }

    #[test]
    fn polygons_fill_with_the_non_zero_rule_and_exact_edges() {
        let mut c = crate::canvas::Canvas::new(20, 20);
        c.pixels.fill(0xff00_0000);
        let bounds = c.bounds();
        // A square from 2.5 to 7.5: the edge pixels are half covered. A second square on top of it changes nothing.
        let sq = |x0: f32, x1: f32| [(x0, 2.0), (x1, 2.0), (x1, 8.0), (x0, 8.0)];
        let mut pts = sq(2.5, 7.5).to_vec();
        pts.push((f32::NAN, f32::NAN));
        pts.extend(sq(3.0, 6.0));
        c.fill_poly(&pts, 0xffff_ffff, bounds);
        assert_eq!([c.pixel(2, 4), c.pixel(3, 4), c.pixel(7, 4), c.pixel(8, 4), c.pixel(5, 1), c.pixel(5, 8)], [0xff80_8080, 0xffff_ffff, 0xff80_8080, 0xff00_0000, 0xff00_0000, 0xff00_0000]);
    }
}

/// The text of an SVG file that `bitmap` reads, at most.
pub const MAX_FILE: usize = 512 << 10;
/// The sides of the picture that `bitmap` makes, at most. A larger one is refused.
const MAX_SIDE: f32 = 4096.0;

/// The size of the picture that an `<svg>` element gives: `width` and `height`, else the `viewBox`, else 300 by 150 (SVG 2, "sizing"). One
/// side with a `viewBox` gives the other by its ratio.
fn file_size(doc: &Document, root: NodeId) -> Option<((u32, u32), Own)> {
    let view = attr(doc, root, "viewBox").and_then(|v| {
        let mut n = v.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| t.parse::<f32>().ok());
        let (_, _, c, d) = (n.next()??, n.next()??, n.next()??, n.next()??);
        (n.next().is_none() && c > 0.0 && d > 0.0).then_some((c, d))
    });
    // An `em` is the 16 pixels of a page with no style.
    let side = |v: &str| num(v).or_else(|| num(v.trim().strip_suffix("em")?.trim_end_matches('r')).map(|n| n * 16.0));
    let (w, h) = (attr(doc, root, "width").and_then(side), attr(doc, root, "height").and_then(side));
    let own = match (w, h, view) {
        (Some(w), Some(h), _) => Own { w, h, ratio: w / h },
        (None, None, Some((c, d))) => Own { w: 0.0, h: 0.0, ratio: c / d },
        (_, _, Some((c, d))) => Own { w: w.or(h.map(|h| h * c / d)).unwrap_or(0.0), h: h.or(w.map(|w| w * d / c)).unwrap_or(0.0), ratio: c / d },
        _ => Own { w: w.unwrap_or(300.0), h: h.unwrap_or(150.0), ratio: 0.0 },
    };
    let (w, h) = match (w, h, view) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some((c, d))) => (w, w * d / c),
        (None, Some(h), Some((c, d))) => (h * c / d, h),
        (None, None, Some(v)) => v,
        _ => (w.unwrap_or(300.0), h.unwrap_or(150.0)),
    };
    ((1.0..=MAX_SIDE).contains(&w) && (1.0..=MAX_SIDE).contains(&h)).then_some(((w.round() as u32, h.round() as u32), own))
}

/// An SVG file as the pixels of an `<img>`: its width, its height and `0xAARRGGBB` pixels. The shapes are drawn by the painter of an inline
/// `<svg>` (see above), at the size of the file. The file is put in a page and painted twice, on white and on black: the difference of
/// the two gives the alpha of each pixel. `None` for a file that is too long, has no `<svg>` or has a side over `MAX_SIDE`.
pub fn bitmap(text: &str) -> Option<(u32, u32, Vec<u32>)> {
    let (_, (w, h), ..) = parse_file(text)?;
    Some((w, h, bitmap_at(text, (w, h), (w as f32, h as f32))))
}

/// The pixels of `bitmap` at another size. A file with no `viewBox` stretches; one with a `viewBox` fits as its `preserveAspectRatio` says.
/// It fits in the `room`, and the result then stretches to the whole pixels `(w, h)`, as in Chrome.
pub fn bitmap_at(text: &str, (w, h): (u32, u32), room: (f32, f32)) -> Vec<u32> {
    let Some(doc) = page(text, (w, h), room) else { return Vec::new() };
    raster(doc, (w, h))
}

/// The items that draw an SVG file on the pixels `(w, h)`: see `bitmap_at`.
pub(crate) fn picture(text: &str, size: (u32, u32), room: (f32, f32)) -> Option<crate::display::DisplayList> {
    let mut doc = page(text, size, room)?;
    let (styles, layout) = styled(&mut doc, size);
    let mut list = crate::display::DisplayList::new();
    list.build(&doc, &styles, &layout, size);
    Some(list)
}

/// The page that shows an SVG file on the pixels `(w, h)`.
fn page(text: &str, (w, h): (u32, u32), room: (f32, f32)) -> Option<Document> {
    let (mut doc, size, root, _) = parse_file(text)?;
    if (w, h) != size && view_box(&doc, root).is_none() {
        doc.set_attr(root, "viewBox", &format!("0 0 {} {}", size.0, size.1));
        doc.set_attr(root, "preserveAspectRatio", "none");
    }
    if room != (w as f32, h as f32) {
        doc.set_attr(root, ROOM, &format!("{} {}", room.0, room.1));
    }
    let style = format!("{};display:block!important;position:static!important;width:{w}px!important;height:{h}px!important", attr(&doc, root, "style").unwrap_or(""));
    doc.set_attr(root, "style", &style);
    Some(doc)
}

/// `bitmap` without its pixels: the size, and whether the file is one that `bitmap` accepts. The pixels come from `bitmap` when they are read.
pub fn bitmap_size(text: &str) -> Option<((u32, u32), Own)> {
    parse_file(text).map(|(_, size, _, own)| (size, own))
}

/// The page of an SVG file, the size of its picture and its `<svg>`.
fn parse_file(text: &str) -> Option<(Document, (u32, u32), NodeId, Own)> {
    if text.len() > MAX_FILE {
        return None;
    }
    // The XML prolog and the doctype are not HTML: the page starts at the element.
    let svg = &text[text.find("<svg")?..];
    let doc = bare_html::tree::parse(&format!("<body style=\"margin:0\">{svg}"));
    let svg = doc.find_atom("svg")?;
    let mut stack = vec![doc.root()];
    let root = loop {
        let n = stack.pop()?;
        if matches!(doc.data(n), NodeData::Element { name, .. } if *name == svg) {
            break n;
        }
        stack.extend(doc.children(n));
    };
    let (size, own) = file_size(&doc, root)?;
    Some((doc, size, root, own))
}

/// The pixels of the page of an SVG file. One page for both pictures: style, layout and display list are made once. Only the color under the shapes changes.
fn raster(mut doc: Document, size: (u32, u32)) -> Vec<u32> {
    let (styles, layout) = styled(&mut doc, size);
    let mut painter = crate::Painter::new();
    let mut white = crate::canvas::Canvas::new(size.0, size.1);
    painter.paint(&doc, &styles, &layout, &mut white);
    // The page has no background of its own, so the list paints on white; the second pass puts black under the same list.
    let mut black = crate::canvas::Canvas::new(size.0, size.1);
    painter.list.background = 0xff00_0000;
    painter.draw(&mut black);
    white
        .pixels
        .iter()
        .zip(black.pixels.iter())
        .map(|(&w, &b)| {
            let c = |p: u32, s: u32| p >> s & 255;
            let gap = (c(w, 16).saturating_sub(c(b, 16)) + c(w, 8).saturating_sub(c(b, 8)) + c(w, 0).saturating_sub(c(b, 0))) / 3;
            match 255 - gap.min(255) {
                0 => 0,
                a => (a << 24) | ((c(b, 16) * 255 / a).min(255) << 16) | ((c(b, 8) * 255 / a).min(255) << 8) | (c(b, 0) * 255 / a).min(255),
            }
        })
        .collect()
}

fn styled(doc: &mut Document, size: (u32, u32)) -> (Styles, bare_layout::fragment::Layout) {
    use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
    let viewport = (size.0 as f32, size.1 as f32);
    let mut rules = RuleSet::new(viewport);
    rules.add(doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(doc);
    let layout = bare_layout::layout(doc, &styles, viewport);
    (styles, layout)
}

#[cfg(test)]
mod file_tests {
    use super::bitmap;

    #[test]
    fn an_svg_file_becomes_pixels_with_alpha() {
        let svg = "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"12\" viewBox=\"0 0 24 12\"><rect x=\"0\" y=\"0\" width=\"12\" height=\"12\" fill=\"#ff0000\"/></svg>";
        let (w, h, px) = bitmap(svg).unwrap();
        assert_eq!((w, h, px.len()), (24, 12, 288));
        assert_eq!(px[5 * 24 + 3], 0xffff_0000);
        // Outside the rectangle nothing is painted.
        assert_eq!(px[5 * 24 + 20] >> 24, 0);
    }

    #[test]
    fn the_size_alone_agrees_with_the_bitmap() {
        for t in ["<svg viewBox=\"0 0 20 10\"><rect width=\"20\" height=\"10\"/></svg>", "<svg width=\"5000\" height=\"5\"></svg>", "<p>no</p>", "<!-- <svg --><p>x</p>", "<svg width=\"3\" height=\"2\"></svg>"] {
            assert_eq!(super::bitmap_size(t).map(|s| s.0), bitmap(t).map(|b| (b.0, b.1)), "{t}");
        }
        assert!(super::bitmap_size(&format!("<svg>{}</svg>", " ".repeat(super::MAX_FILE))).is_none());
    }

    #[test]
    fn an_em_is_16_pixels() {
        let (w, h, px) = bitmap("<svg width=\"1em\" height=\"1.5rem\"><rect width=\"16\" height=\"24\" fill=\"red\"/></svg>").unwrap();
        assert_eq!((w, h, px[0], px[383]), (16, 24, 0xffff_0000, 0xffff_0000));
    }

    #[test]
    fn the_size_comes_from_the_view_box_and_a_bad_file_gives_none() {
        assert_eq!(bitmap("<svg viewBox=\"0 0 20 10\"><rect width=\"20\" height=\"10\"/></svg>").map(|b| (b.0, b.1)), Some((20, 10)));
        assert!(bitmap("<svg width=\"5000\" height=\"5\"></svg>").is_none());
        assert!(bitmap("<p>no</p>").is_none());
        assert!(bitmap(&format!("<svg>{}</svg>", " ".repeat(super::MAX_FILE))).is_none());
    }
}

/// Flatten a shape with the same curve approximation used by painting.
pub fn geometry<M: GeometryMath>(doc: &Document, node: NodeId) -> Vec<Vec<(f32,f32)>> {
    shape::<M>(&On::new(doc,None,0,node,(0.0,0.0)),node,doc.element_name(node),1.0).into_iter().map(|mut sub| {
        if sub.closed && !sub.pts.is_empty() {sub.pts.push(sub.pts[0]);}
        sub.pts
    }).collect()
}
