//! `<use>`, and an `<svg>` inside another one.
//!
//! The content of a `<use>` is most often in an `<svg>` that does not show, so it has no style. Its look comes from the attributes and the
//! `style` attributes, up to the `<use>`, and from there from the cascade. Not built: a style sheet that names an element inside the content,
//! an address in another file, and the cut of a `symbol` at its box.

use super::look::On;
use super::{Ink, Map, NativeMath, Out, Paint, attr, element, paint_of, root_map, walk};
use bare_css::cascade::ComputedStyle;
use bare_css::values::{Property, Value};
use bare_html::dom::NodeId;

const NAMES: [&str; 14] = ["symbol", "svg", "g", "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text", "use", "a", "image"];

/// The place of an inner `<svg>` or a `symbol`: `x`, `y`, and `width` and `height` from the first of `from` that has them, else all of the space.
fn place(on: &On<'_>, from: &[NodeId]) -> (f32, f32, f32, f32) {
    let of = |name: &str, base: f32| from.iter().find_map(|&n| super::look::Given::Text(attr(on.doc, n, name)?).len(base));
    (of("x", on.view.0).unwrap_or(0.0), of("y", on.view.1).unwrap_or(0.0), of("width", on.view.0).unwrap_or(on.view.0), of("height", on.view.1).unwrap_or(on.view.1))
}

/// Draw the inner `<svg>` or `symbol` `node` in the box `area` of the space `map`.
fn inner(on: &On<'_>, node: NodeId, area: (f32, f32, f32, f32), map: Map, opacity: f32, out: Out<'_>, buf: &mut Vec<(f32, f32)>) {
    if area.2 > 0.0 && area.3 > 0.0 {
        let view = super::view_box(on.doc, node).map_or((area.2, area.3), |v| (v.2, v.3));
        walk(&On { view, ..*on }, node, map.after(root_map(on.doc, node, area).own), opacity, out, buf);
    }
}

pub(super) fn nested(on: &On<'_>, node: NodeId, map: Map, opacity: f32, out: Out<'_>, buf: &mut Vec<(f32, f32)>) {
    inner(on, node, place(on, &[node]), map, opacity, out, buf);
}

pub(super) fn draw(on: &On<'_>, node: NodeId, map: Map, opacity: f32, out: Out<'_>, buf: &mut Vec<(f32, f32)>) {
    let href = super::href(on.doc, node);
    let Some(slot) = on.via.iter().position(Option::is_none) else { return };
    let Some(target) = href.and_then(|h| h.trim().strip_prefix('#')).and_then(|id| on.find(id, &NAMES)) else { return };
    let mut via = on.via;
    via[slot] = Some((target, node));
    let on = On { via, ..*on };
    let name = on.doc.element_name(target);
    let area = place(&on, &[node, target]);
    if matches!(name, "symbol" | "svg") {
        // `x` and `y` are of the `<use>`.
        let (x, y, ..) = place(&on, &[node]);
        return inner(&on, target, (x, y, area.2, area.3), map, opacity, out, buf);
    }
    let (x, y, ..) = place(&on, &[node]);
    let Some(style) = on.look(target) else { return };
    let map = on.matrix::<NativeMath>(target, map.then([1.0, 0.0, 0.0, 1.0, x, y]));
    element(&on, target, style, map, opacity, out, buf);
}

impl<'a> On<'a> {
    /// The style that `node` is drawn with: inside a `<use>` it is the one of the `<use>`.
    pub fn look(&self, node: NodeId) -> Option<&'a ComputedStyle> {
        self.style(self.via[0].map_or(node, |v| v.1))
    }

    /// The element that `node` inherits from.
    pub fn up(&self, node: NodeId) -> Option<NodeId> {
        match self.via.iter().flatten().rev().find(|v| v.0 == node) {
            Some(v) => Some(v.1),
            None if node == self.root => None,
            None => self.doc.parent(node),
        }
    }

    /// The fill and the stroke of `node`. `style`: from `look`.
    pub fn paint(&self, node: NodeId, style: &ComputedStyle) -> Paint {
        let own = paint_of(style);
        let Some((_, first)) = self.via[0] else { return own };
        let one = |name: &str, last: Option<Ink>| {
            let mut n = Some(node);
            while let Some(e) = n.filter(|&e| e != first) {
                match super::inline(self.doc, e, name).or_else(|| attr(self.doc, e, name)).map(str::trim) {
                    Some("none" | "transparent") => return None,
                    Some(t) if t.eq_ignore_ascii_case("currentcolor") => return self.ink(style.get(Property::TextColor)),
                    Some(t) if t != "inherit" => {
                        let mut out = Vec::new();
                        bare_css::values::parse_declaration("fill", t, false, &mut Default::default(), &mut out);
                        return out.first().and_then(|d| self.ink(d.value));
                    }
                    _ => n = self.up(e),
                }
            }
            last
        };
        (one("fill", own.0), one("stroke", own.1))
    }

    fn ink(&self, v: Value) -> Option<Ink> {
        match v {
            Value::Color(c) if c.a > 0 => Some(Ink::Color(crate::display::argb(c))),
            Value::Number(id) => Some(Ink::Server(id as u32)),
            _ => None,
        }
    }
}
