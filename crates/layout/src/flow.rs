//! Vertical text (`writing-mode`).
//!
//! Layout has one flow: a line goes along x, and the next one is below it. A box with vertical text is laid out in the same way, with styles whose
//! sides are turned (`bare_css::flow`, `Styles::turned`): its `width` is the height on the page. When it is done, `turn` gives each fragment inside it
//! its place in the flow of the box around it. The fragments of the result are always as the page shows them, and paint turns only the letters.
//!
//! `Cx::flows` is `None` for a page with no vertical text, and then a box pays one test.

use crate::block::{self, Done, Pos, Sides, Space};
use crate::boxes::Kind;
use crate::fragment::{self, Rect};
use crate::{Cx, intrinsic};
use bare_css::cascade::Styles;
use bare_css::flow::{Flow, combined};
use bare_css::rare::groups;
use bare_css::values::{Keyword, Property, Value};
use bare_html::dom::{Document, NodeId};

/// The styles of each flow that the page has.
pub struct Flows<'a> {
    page: &'a Styles,
    turned: [Option<Styles>; 3],
    /// The flow of the root: the one of `body`, when `html` says nothing.
    root: Flow,
    window: (f32, f32),
}

impl<'a> Flows<'a> {
    /// `None` when no element has vertical text.
    pub fn new(doc: &Document, page: &'a Styles, window: (f32, f32)) -> Option<Flows<'a>> {
        if !page.any(groups::LAYOUT) {
            return None;
        }
        let mut turned = [None, None, None];
        for s in page.each().filter(|s| s.has(groups::LAYOUT)) {
            if let Some(at) = place(Flow::of(s)) && turned[at].is_none() {
                turned[at] = Some(page.turned(Flow::of(s)));
            }
        }
        if turned.iter().all(Option::is_none) {
            return None;
        }
        let of = |n: Option<NodeId>| n.and_then(|n| page.style(n)).map_or(Flow::Horizontal, Flow::of);
        let html = doc.children(doc.root()).find(|&n| page.style(n).is_some());
        let body = html.and_then(|h| doc.children(h).find(|&n| page.style(n).is_some_and(|s| s.get(Property::Display) != Value::Keyword(Keyword::None))));
        let root = if of(html).vertical() { of(html) } else { of(body) };
        let mut out = Flows { page, turned, root, window };
        if let Some(at) = place(root) && out.turned[at].is_none() {
            out.turned[at] = Some(page.turned(root));
        }
        Some(out)
    }

    fn styles(&self, flow: Flow) -> &Styles {
        place(flow).and_then(|at| self.turned[at].as_ref()).unwrap_or(self.page)
    }
}

fn place(flow: Flow) -> Option<usize> {
    match flow {
        Flow::Rl => Some(0),
        Flow::Lr => Some(1),
        Flow::Up => Some(2),
        _ => None,
    }
}

/// The flow of the content of a box.
fn own(cx: &Cx, node: NodeId) -> Flow {
    let Some(flows) = cx.flows else { return Flow::Horizontal };
    if Some(node) == cx.tree.root() {
        return flows.root;
    }
    match flows.page.style(node) {
        Some(s) if s.has(groups::LAYOUT) && !combined(s) => Flow::of(s),
        _ => Flow::Horizontal,
    }
}

/// Do the lines of the box go another way than those of the box around it? Then its margins and its floats stay its own.
#[cold]
pub(crate) fn differs(cx: &Cx, node: NodeId) -> bool {
    cx.tree.box_parent(node).is_none_or(|p| own(cx, p) != own(cx, node))
}

fn within<T>(cx: &mut Cx, flow: Flow, run: impl FnOnce(&mut Cx) -> T) -> T {
    let before = (cx.tree.styles, cx.flow);
    cx.turns += 1;
    if let Some(flows) = cx.flows {
        (cx.tree.styles, cx.flow) = (flows.styles(flow), flow);
    }
    let out = run(cx);
    cx.turns -= 1;
    (cx.tree.styles, cx.flow) = before;
    out
}

/// `intrinsic::sizes` of a box whose flow is not the one that runs. `None` for any other box.
#[cold]
#[inline(never)]
pub(crate) fn sizes(cx: &mut Cx, node: NodeId) -> Option<(f32, f32)> {
    let flow = own(cx, node);
    if flow == cx.flow {
        return None;
    }
    if flow.vertical() == cx.flow.vertical() {
        return Some(within(cx, flow, |cx| intrinsic::sizes(cx, node)));
    }
    // The width is the sum of its lines: it is known after a layout. A box is laid out once for this, so nested boxes do not double the work.
    if let Some(&w) = cx.across.get(&(node.index() as u32)) {
        return Some((w, w));
    }
    if cx.depth >= block::MAX_DEPTH {
        return Some((0.0, 0.0));
    }
    let (from, waiting, number, marker) = (cx.out.len(), cx.waiting, cx.number, cx.marker.take());
    cx.depth += 1;
    let (border, padding) = block::border_padding(cx, cx.tree.style(node), 0.0);
    // An item of a flex or grid container with a height has that room for its lines.
    let height = cx.tree.box_parent(node).filter(|&p| cx.tree.is_flex_or_grid(Some(p))).and_then(|p| match cx.tree.style(p).get(Property::Height) {
        Value::Length(bare_css::values::Length::Px(h)) => Some(h),
        _ => None,
    });
    let done = sized(cx, node, Space { width: 0.0, height }, None, None, None);
    cx.depth -= 1;
    let w = done.map_or(0.0, |d| (cx.out[d.fragment].rect.w - border.horizontal() - padding.horizontal()).max(0.0));
    cx.out.truncate(from);
    (cx.waiting, cx.number, cx.marker) = (waiting, number, marker);
    cx.across.insert(node.index() as u32, w);
    Some((w, w))
}

/// `block::sized_with` for a box whose flow is not the one that runs. `None` for any other box.
#[cold]
#[inline(never)]
pub(crate) fn sized(cx: &mut Cx, node: NodeId, space: Space, forced: Option<(f32, f32, f32)>, tall: Option<f32>, sides: Option<(Sides, Sides)>) -> Option<Done> {
    let (flow, around) = (own(cx, node), cx.flow);
    if flow == around {
        return None;
    }
    let style = cx.tree.style(node);
    let (border, padding) = sides.unwrap_or_else(|| block::border_padding(cx, style, space.width));
    let (bp_x, bp_y) = (border.horizontal() + padding.horizontal(), border.vertical() + padding.vertical());
    let margin = |cx: &Cx, p| block::resolve(cx, style.get(p), Some(space.width));
    let (mt, mb) = (margin(cx, Property::MarginTop).unwrap_or(0.0), margin(cx, Property::MarginBottom).unwrap_or(0.0));
    let across = flow.vertical() != around.vertical();
    let marker = cx.marker.take();
    let done = if across {
        let border_box = style.get(Property::BoxSizing) == Value::Keyword(Keyword::BorderBox);
        let content = |v: f32| if border_box { (v - bp_y).max(0.0) } else { v };
        let height = tall.or_else(|| block::resolve(cx, style.get(Property::Height), space.height).map(content));
        let lo = block::resolve(cx, style.get(Property::MinHeight), space.height).map_or(0.0, content);
        let hi = block::resolve(cx, style.get(Property::MaxHeight), space.height).map_or(f32::INFINITY, content);
        let line = match height {
            Some(h) => h,
            None => {
                // A flex container that stretches the box lays it out again: the lines depend on the height.
                cx.unknown.set(cx.unknown.get() + 1);
                let window = cx.flows.map_or((0.0, 0.0), |f| f.window);
                let room = (space.height.unwrap_or(if around.vertical() { window.0 } else { window.1 }) - mt - mb - bp_y).max(0.0);
                if Some(node) == cx.tree.root() {
                    room
                } else {
                    let (min, max) = within(cx, flow, |cx| intrinsic::sizes(cx, node));
                    max.min(min.max(room))
                }
            }
        };
        let line = line.min(hi).max(lo);
        let table = block::context(cx, node) == block::Context::Table;
        let inner = Space { width: if table { line + bp_y } else { space.width }, height: Some(space.width) };
        let turned = sides.map(|(b, p)| (sides_in(flow, around, b), sides_in(flow, around, p)));
        within(cx, flow, |cx| block::sized_with(cx, node, inner, Some((line, 0.0, 0.0)), forced.map(|f| f.0), Pos::default(), turned))
    } else {
        let w = forced.map_or_else(|| block::widths(cx, node, style, space.width, bp_x).0, |f| f.0);
        let turned = sides.map(|(b, p)| (sides_in(flow, around, b), sides_in(flow, around, p)));
        within(cx, flow, |cx| block::sized_with(cx, node, space, Some((w, 0.0, 0.0)), tall, Pos::default(), turned))
    };
    cx.marker = marker;
    turn(cx, done.fragment, flow, around);
    if cx.tree.position(node) == Keyword::Relative {
        let offset = block::relative_offset(cx, style, space);
        cx.set_rel(node, offset);
    }
    let r = cx.out[done.fragment].rect;
    let (_, ml, mr) = forced.unwrap_or_else(|| {
        let (l, r_) = (margin(cx, Property::MarginLeft), margin(cx, Property::MarginRight));
        block::solve_margins(l, r_, space.width, bp_x, Some(r.w - bp_x))
    });
    // The first line of a `vertical-rl` page is at the right of the window.
    let x = if flow == Flow::Rl && Some(node) == cx.tree.root() { ml.max(space.width - r.w - margin(cx, Property::MarginRight).unwrap_or(0.0)) } else { ml };
    (cx.out[done.fragment].rect.x, cx.out[done.fragment].rect.y) = (x, 0.0);
    Some(Done {
        fragment: done.fragment,
        margin_top: mt,
        margin_bottom: mb,
        margin_left: ml,
        margin_right: mr,
        height: r.h,
        content: if across { r.h - bp_y } else { done.content },
        baseline: if across { None } else { done.baseline },
        ..Done::default()
    })
}

/// The sides of a box, from the flow `around` to `flow`.
fn sides_in(flow: Flow, around: Flow, s: Sides) -> Sides {
    use Property::{MarginBottom, MarginLeft, MarginRight, MarginTop};
    let at = |p: Property| {
        let page = flow.page(p);
        match [MarginTop, MarginRight, MarginBottom, MarginLeft].into_iter().find(|&q| around.page(q) == page) {
            Some(MarginTop) => s.top,
            Some(MarginRight) => s.right,
            Some(MarginBottom) => s.bottom,
            _ => s.left,
        }
    };
    Sides { top: at(MarginTop), right: at(MarginRight), bottom: at(MarginBottom), left: at(MarginLeft) }
}

/// The place on the page of `r` in a box of the size `(w, h)`, all in `flow`.
fn to_page(flow: Flow, r: Rect, (w, h): (f32, f32)) -> Rect {
    match flow {
        Flow::Rl => Rect { x: h - r.y - r.h, y: r.x, w: r.h, h: r.w },
        Flow::Lr => Rect { x: r.y, y: r.x, w: r.h, h: r.w },
        Flow::Up => Rect { x: r.y, y: w - r.x - r.w, w: r.h, h: r.w },
        _ => r,
    }
}

/// The other way: `(w, h)` is the size of the box on the page.
fn from_page(flow: Flow, r: Rect, (w, h): (f32, f32)) -> Rect {
    match flow {
        Flow::Rl => Rect { x: r.y, y: w - r.x - r.w, w: r.h, h: r.w },
        Flow::Lr => Rect { x: r.y, y: r.x, w: r.h, h: r.w },
        Flow::Up => Rect { x: h - r.y - r.h, y: r.x, w: r.h, h: r.w },
        _ => r,
    }
}

/// Take the box at the fragment `at`, and all that is inside it, from one flow to the other. The last fragment of the box is the last one of the list.
fn turn(cx: &mut Cx, at: usize, from: Flow, to: Flow) {
    let page = |f: Flow, (w, h): (f32, f32)| if f.vertical() { (h, w) } else { (w, h) };
    let mut open: Vec<(u32, (f32, f32))> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for i in at..cx.out.len() {
        while open.last().is_some_and(|o| o.0 as usize <= i) {
            open.pop();
        }
        let f = cx.out[i];
        let size = (f.rect.w, f.rect.h);
        let around = open.last().map_or(size, |o| o.1);
        cx.out[i].rect = from_page(to, to_page(from, f.rect, around), page(from, around));
        if f.end as usize > i + 1 {
            open.push((f.end, size));
        }
        let key = f.node.index() as u32;
        if f.kind != fragment::Kind::Box || cx.tree.kind(f.node) == Kind::Inline || !seen.insert(key) {
            continue;
        }
        if i > at && let Some(&(dx, dy)) = cx.rel.get(&key) {
            let zero = (0.0, 0.0);
            let r = from_page(to, to_page(from, Rect { x: dx, y: dy, w: 0.0, h: 0.0 }, zero), zero);
            cx.set_rel(f.node, (r.x, r.y));
        }
        if from.vertical() != to.vertical() && let Some(&(right, bottom, _)) = cx.bars.get(&key) {
            cx.set_bars(f.node, (bottom, right, 0.0));
        }
    }
}
