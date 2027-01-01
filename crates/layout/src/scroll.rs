//! Scroll containers: where they are, how big their content is, and how far they can scroll.
//!
//! Layout makes fragments at the places they have with no scroll offset. This pass reads the fragments once and finds,
//! for each box that clips (`overflow` other than `visible` on an axis) and for the page itself, the size of its
//! scrollable overflow: the union of the border boxes of everything inside it, and its own padding box. Scrolling later
//! changes only an offset. It never lays out again. Paint (`bare-paint`) and hit testing add the offset, and the
//! window and the script API clamp it with the numbers found here.
//!
//! Chrome gives the same answer from its `LayoutBox::ScrollableOverflowRect`. Differences are listed in
//! `docs/internal/resources.md`, "Scrolling".
//!
//! Rules:
//! - A `position: fixed` box and everything in it does not scroll with the page and does not make the page longer. A
//!   scroll container inside it is still found.
//! - What a scroll container holds does not count for the boxes around it (it clips). Its own border box does.
//! - The scrollbars come from layout (`Layout::bars`, which it found when it laid the box out): `overflow: scroll`
//!   always has them, `auto` only when the content did not fit.

use crate::block::SCROLLBAR;
use crate::boxes::Tree;
use crate::fragment::{Kind, Layout, Rect};
use crate::sticky::{self, Sticky};
use bare_css::cascade::Styles;
use bare_css::cascade::ComputedStyle;
use bare_css::color::Color;
use bare_css::grid::Grid;
use bare_css::rare::{Atom, Rare, groups};
use bare_css::values::{Keyword, Property, Value};
use bare_html::dom::{Document, NodeData, NodeId};
use std::collections::HashMap;

/// The place in the list of the stand-in for a fixed box in `areas`.
const FIXED: usize = usize::MAX;

/// How thick the scrollbars of a box with this style are: `scrollbar-width`. `thin` is two thirds, as in Chrome.
pub fn thickness(style: &ComputedStyle) -> f32 {
    if !style.has(groups::BOX) {
        return SCROLLBAR;
    }
    match style.picture(Property::ScrollbarWidth) {
        Value::Keyword(Keyword::None) => 0.0,
        Value::Keyword(Keyword::Thin) => 10.0,
        _ => SCROLLBAR,
    }
}

/// How the scrollbars of a box look: `scrollbar-width`, and the colors of `scrollbar-color` or of the scheme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub width: f32,
    pub track: Color,
    pub thumb: Color,
}

impl Bar {
    fn new(width: f32, track: u8, thumb: u8) -> Bar {
        let gray = |v| Color { r: v, g: v, b: v, a: 255 };
        Bar { width, track: gray(track), thumb: gray(thumb) }
    }

    pub fn of(styles: &Styles, style: &ComputedStyle) -> Bar {
        let width = thickness(style);
        if style.picture_set() == 0 {
            return Bar::new(width, 0xfc, 0x8b);
        }
        let set = style.pictures();
        if let Some(Value::Grid(i)) = set.find(Property::ScrollbarColor)
            && let Grid::Rare(Rare(l)) = styles.grid(i)
            && let [thumb, track] = &l[..]
        {
            let current = style.color(Property::TextColor);
            let color = |a: &Atom| match a {
                Atom::Color(c) => c.unwrap_or(current),
                Atom::Mix(e) => e.resolve(current),
                _ => current,
            };
            return Bar { width, track: color(track), thumb: color(thumb) };
        }
        if styles.dark(style) { Bar::new(width, 0x2c, 0x9f) } else { Bar::new(width, 0xfc, 0x8b) }
    }

    /// The bars of the window. The root element gives their look.
    pub fn page(doc: &Document, styles: &Styles) -> Bar {
        let root = doc.children(doc.root()).find(|&n| matches!(doc.data(n), NodeData::Element { .. }));
        root.and_then(|n| styles.style(n)).map_or(Bar::new(SCROLLBAR, 0xfc, 0x8b), |s| Bar::of(styles, s))
    }
}

/// One scroll container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub node: NodeId,
    /// The place of its box in `Layout::fragments`.
    pub frag: u32,
    /// The padding box, in page coordinates.
    pub pad: Rect,
    /// A scrollbar on the right (vertical) and at the bottom (horizontal).
    pub bars: (bool, bool),
    pub bar: Bar,
    /// The size of the scrollable overflow: `scrollWidth` and `scrollHeight`.
    pub content: (f32, f32),
}

impl Area {
    /// The size that the content sees: the padding box without the scrollbars (`clientWidth` and `clientHeight`).
    pub fn client(&self) -> (f32, f32) {
        ((self.pad.w - if self.bars.0 { self.bar.width } else { 0.0 }).max(0.0), (self.pad.h - if self.bars.1 { self.bar.width } else { 0.0 }).max(0.0))
    }

    /// The most that it can scroll along each axis.
    pub fn max(&self) -> (f32, f32) {
        let c = self.client();
        ((self.content.0 - c.0).max(0.0), (self.content.1 - c.1).max(0.0))
    }
}

/// The place in a list, by the index of the node. The page cannot choose these numbers, so a fast hash does.
pub(crate) type Places = HashMap<u32, u32, std::hash::BuildHasherDefault<bare_html::dom::Fnv>>;

/// All the scroll containers of a layout, and the size of the page content.
#[derive(Debug)]
pub struct Areas {
    pub list: Vec<Area>,
    index: Places,
    /// The scrollable overflow of the page: the width of the layout and the bottom of the content, or more if something reaches further.
    /// It can be less than the window.
    pub page: (f32, f32),
    /// What the root element or the first `body` gives to the window: `overflow-x` and `overflow-y`.
    pub page_overflow: (Keyword, Keyword),
    /// How the scrollbars of the window look.
    pub page_bar: Bar,
    /// The boxes with `position: sticky`, in the order of the fragments (`sticky.rs`). Empty for most pages.
    pub sticky: Vec<Sticky>,
    /// The fragments of the `position: fixed` boxes that no other fixed box holds, in order. A hit test uses them to know that a clipped
    /// box still has something that no clip cuts.
    pub fixed: Vec<u32>,
    pub(crate) sticky_index: Places,
}

impl Areas {
    pub fn get(&self, node: NodeId) -> Option<&Area> {
        self.index.get(&(node.index() as u32)).map(|&i| &self.list[i as usize])
    }
}

/// The `overflow-x` and `overflow-y` that the window gets (CSS Overflow 3, 3.3): the root element's, or the first
/// `body`'s if the root has `visible`.
pub fn page_overflow(doc: &Document, styles: &Styles) -> (Keyword, Keyword) {
    let Some(root) = doc.children(doc.root()).find(|&n| matches!(doc.data(n), NodeData::Element { .. })) else { return (Keyword::Visible, Keyword::Visible) };
    let get = |n| {
        let Some(s) = styles.style(n) else { return (Keyword::Visible, Keyword::Visible) };
        let k = |p| match s.get(p) {
            bare_css::values::Value::Keyword(k) => k,
            _ => Keyword::Visible,
        };
        (k(Property::OverflowX), k(Property::OverflowY))
    };
    let r = get(root);
    if r != (Keyword::Visible, Keyword::Visible) {
        return r;
    }
    let body = doc.children(root).find(|&c| matches!(doc.data(c), NodeData::Element { .. }) && doc.element_name(c) == "body");
    body.map_or(r, get)
}

/// A scroll container that the walk of `areas` is in.
struct Open {
    /// Where its fragments end, and its place in `Areas::list`.
    end: u32,
    area: usize,
    /// The corner that everything inside it reaches.
    right: f32,
    bottom: f32,
    /// The corner that the margins of its own children reach. Its end padding comes after them, and only after them (Blink `InflowBounds`).
    flow: (f32, f32),
    pad: (f32, f32),
    /// The next fragment that is its own child. 0: it only clips.
    next: u32,
    /// Flex, grid or a table: no margin inside collapses. Else layout has found the end of the content (`Layout::bars`).
    items: bool,
}

/// What the style of a child adds to its border box in the inflow bounds: its margins, without the move of `position: relative`.
#[derive(Clone, Copy)]
struct Grown {
    by: (f32, f32),
    kind: crate::boxes::Kind,
    /// It is out of the flow.
    out: bool,
}

impl Grown {
    #[inline(never)]
    fn of(tree: &Tree, node: NodeId, style: &ComputedStyle) -> Grown {
        let (kind, position) = (tree.kind(node), tree.position(node));
        let mut by = if kind == crate::boxes::Kind::Inline { (0.0, 0.0) } else { (style.px(Property::MarginRight), style.px(Property::MarginBottom)) };
        if position == Keyword::Relative {
            let auto = |p| style.get(p) == bare_css::values::Value::Keyword(Keyword::Auto);
            let moved = |a, b| if auto(a) { -style.px(b) } else { style.px(a) };
            by = (by.0 - moved(Property::Left, Property::Right), by.1 - moved(Property::Top, Property::Bottom));
        }
        Grown { by, kind, out: matches!(position, Keyword::Absolute | Keyword::Fixed) }
    }
}

impl Open {
    fn new(end: u32, area: usize) -> Open {
        Open { end, area, right: 0.0, bottom: 0.0, flow: (0.0, 0.0), pad: (0.0, 0.0), next: 0, items: false }
    }

    /// `last`: the style of the last child, and what it adds. The rows of a long list share one.
    fn child<'a>(&mut self, tree: &Tree<'a>, i: usize, f: &crate::Fragment, last: &mut Option<(&'a ComputedStyle, Grown)>) {
        self.next = f.end;
        let (mut right, mut bottom, mut float) = (f.rect.x + f.rect.w, f.rect.y + f.rect.h, false);
        if f.kind == Kind::Box {
            let style = tree.style(f.node);
            let g = match *last {
                // An `<img>` and a `<span>` can share a style, and are not the same kind.
                Some((s, g)) if std::ptr::eq(s, style) && !matches!(g.kind, crate::boxes::Kind::Inline | crate::boxes::Kind::Atomic) => g,
                _ => last.insert((style, Grown::of(tree, f.node, style))).1,
            };
            if g.out {
                return;
            }
            if g.kind == crate::boxes::Kind::Inline {
                // The boxes on its lines are on the lines of the container.
                self.next = i as u32 + 1;
            }
            (right, bottom, float) = (right + g.by.0, bottom + g.by.1, g.kind == crate::boxes::Kind::Float);
        }
        self.flow.0 = self.flow.0.max(right);
        if self.items || float {
            self.flow.1 = self.flow.1.max(bottom);
        }
    }
}

/// How far the boxes inside the fragment `at` reach: `scrollWidth` and `scrollHeight` of a box that is no scroll container.
pub fn reach(doc: &Document, styles: &Styles, layout: &Layout, at: usize) -> (f32, f32) {
    let tree = Tree::new(doc, styles);
    let (mut right, mut bottom, mut i) = (0.0f32, 0.0f32, at + 1);
    while i < layout.fragments[at].end as usize {
        let f = &layout.fragments[i];
        let boxed = f.kind == Kind::Box;
        if boxed && tree.position(f.node) == Keyword::Fixed {
            i = f.end as usize;
            continue;
        }
        (right, bottom) = (right.max(f.rect.x + f.rect.w), bottom.max(f.rect.y + f.rect.h));
        i = if boxed && tree.overflow(f.node) != (Keyword::Visible, Keyword::Visible) { f.end as usize } else { i + 1 };
    }
    (right, bottom)
}

/// Find the scroll containers of `layout`, and the size of its page. One pass over the fragments.
pub fn areas(doc: &Document, styles: &Styles, layout: &Layout) -> Areas {
    let tree = Tree::new(doc, styles);
    let frags = &layout.fragments;
    let mut out = Areas { list: Vec::new(), index: Places::default(), page: (layout.width, layout.height), page_overflow: page_overflow(doc, styles), page_bar: Bar::page(doc, styles), sticky: Vec::new(), fixed: Vec::new(), sticky_index: Places::default() };
    // The sticky boxes that are open: (their end, their place in `out.sticky`).
    let mut sticks: Vec<(u32, u32)> = Vec::new();
    let mut open: Vec<Open> = Vec::new();
    let mut last = None;
    // `contain` and columns can cut a box that has `overflow: visible`.
    let marked = styles.groups() & groups::LAYOUT != 0;
    let visible = Value::Keyword(Keyword::Visible);
    let plain = |s: &ComputedStyle| s.get(Property::OverflowX) == visible && s.get(Property::OverflowY) == visible && !matches!(s.get(Property::Position), Value::Keyword(Keyword::Fixed | Keyword::Sticky));
    let finish = |out: &mut Areas, o: Open| {
        if o.area == FIXED {
            return;
        }
        let a = &mut out.list[o.area];
        let c = a.client();
        a.content = ((o.right.max(o.flow.0 + o.pad.0) - a.pad.x).max(c.0), (o.bottom.max(o.flow.1 + o.pad.1) - a.pad.y).max(c.1));
    };
    let mut i = 0;
    while i < frags.len() {
        while open.last().is_some_and(|o| o.end as usize <= i) {
            let o = open.pop().expect("checked");
            finish(&mut out, o);
        }
        let f = frags[i];
        let (right, bottom) = (f.rect.x + f.rect.w, f.rect.y + f.rect.h);
        // Nearly all boxes: not fixed, not sticky, and they cut nothing. One look at the style says so.
        let own = (f.kind == Kind::Box && i > 0).then(|| tree.style(f.node)).filter(|s| marked || !plain(s));
        if own.is_some() {
            match tree.position(f.node) {
                Keyword::Fixed if tree.kind(f.node) != crate::boxes::Kind::Inline => {
                    // Its content counts for no box around it, but a container inside it scrolls: walk it with a stand-in that takes the extents.
                    if !open.iter().any(|o| o.area == FIXED) {
                        out.fixed.push(i as u32);
                    }
                    open.push(Open::new(f.end, FIXED));
                }
                // The pieces of an inline box on the other lines move with the first one (`sticky::finish` reads them all).
                Keyword::Sticky if tree.kind(f.node) != crate::boxes::Kind::Inline || !out.sticky_index.contains_key(&(f.node.index() as u32)) => {
                    while sticks.last().is_some_and(|s| s.0 as usize <= i) {
                        sticks.pop();
                    }
                    let k = out.sticky.len() as u32;
                    let rect = Rect::default();
                    // A box with `overflow: clip` or `contain: paint` cuts, but it does not scroll.
                    let scrolls = |o: &&Open| o.area == FIXED || tree.scrolls(out.list[o.area].node);
                    let scroller = open.iter().rev().find(scrolls).filter(|o| o.area != FIXED).map_or(sticky::NONE, |o| o.area as u32);
                    out.sticky.push(Sticky { node: f.node, frag: i as u32, parent: sticks.last().map_or(sticky::NONE, |s| s.1), scroller, view: rect, rect, cb: rect, margin: [0.0; 4], inset: [None; 4] });
                    out.sticky_index.insert(f.node.index() as u32, k);
                    sticks.push((f.end, k));
                }
                _ => {}
            }
        }
        match open.last_mut() {
            Some(top) => {
                top.right = top.right.max(right);
                top.bottom = top.bottom.max(bottom);
                if top.next == i as u32 {
                    top.child(&tree, i, &f, &mut last);
                }
            }
            None => {
                out.page.0 = out.page.0.max(right);
                out.page.1 = out.page.1.max(bottom);
            }
        }
        if let Some(style) = own {
            let (ox, oy) = tree.overflow(f.node);
            let clips = |k| !matches!(k, Keyword::Visible);
            if clips(ox) || clips(oy) {
                let w = |p| style.px(p).max(0.0);
                let (l, t, r, b) = (w(Property::BorderLeftWidth), w(Property::BorderTopWidth), w(Property::BorderRightWidth), w(Property::BorderBottomWidth));
                let pad = Rect { x: f.rect.x + l, y: f.rect.y + t, w: (f.rect.w - l - r).max(0.0), h: (f.rect.h - t - b).max(0.0) };
                let bar = Bar::of(styles, style);
                let none = bar.width == 0.0;
                let auto = |k, at| match k {
                    Keyword::Scroll => !none,
                    Keyword::Auto => at,
                    _ => false,
                };
                let found = layout.bars.get(&(f.node.index() as u32)).copied().unwrap_or_default();
                let bars = (auto(oy, found.0), auto(ox, found.1));
                let k = out.list.len();
                out.index.insert(f.node.index() as u32, k as u32);
                out.list.push(Area { node: f.node, frag: i as u32, pad, bars, bar, content: (pad.w, pad.h) });
                let mut o = Open { right: pad.x, bottom: pad.y, ..Open::new(f.end, k) };
                if tree.scrolls(f.node) {
                    o.next = i as u32 + 1;
                    o.pad = (w(Property::PaddingRight), w(Property::PaddingBottom));
                    o.items = crate::block::context_of(style) != crate::block::Context::Flow;
                    o.flow = (pad.x, f.rect.y + found.2);
                }
                open.push(o);
            }
        }
        i += 1;
    }
    while let Some(o) = open.pop() {
        finish(&mut out, o);
    }
    if !out.sticky.is_empty() {
        sticky::finish(&mut out, &tree, layout);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};

    #[test]
    fn a_box_that_only_clips_is_no_scroll_container_for_a_sticky_box() {
        for css in ["contain:paint", "overflow:clip"] {
            let (_, a) = run(&format!("<body style='margin:0'><div style='height:100px'></div><div style='{css}'><p style='margin:0;position:sticky;top:24px'>x</p></div>"), (400.0, 300.0));
            assert_eq!(a.sticky[0].scroller, sticky::NONE, "{css}");
            assert_eq!(a.sticky[0].view.h, 300.0, "{css}");
        }
    }

    fn run(html: &str, vp: (f32, f32)) -> (Document, Areas) {
        let mut doc = bare_html::tree::parse(html);
        let mut rules = RuleSet::new(vp);
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        for source in bare_css::cascade::sources(&doc, vp) {
            if let Source::Inline(text) = source {
                rules.add(&mut doc, &text, Origin::Author);
            }
        }
        let styles = rules.compute(&doc);
        let layout = crate::layout(&doc, &styles, vp);
        let a = areas(&doc, &styles, &layout);
        (doc, a)
    }

    fn by_id<'a>(doc: &Document, a: &'a Areas, id: &str) -> &'a Area {
        let mut stack = vec![doc.root()];
        while let Some(n) = stack.pop() {
            if doc.attr(n, bare_html::dom::Atom::ID) == Some(id) {
                return a.get(n).expect("a scroll container");
            }
            stack.extend(doc.children(n));
        }
        panic!("no element with id {id}")
    }

    #[test]
    fn a_box_that_scrolls_knows_its_content_and_its_bar() {
        let (doc, a) = run("<style>body{margin:0} #s{overflow:auto;width:100px;height:50px} #c{height:200px;width:40px}</style><div id=s><div id=c></div></div>", (300.0, 300.0));
        let s = by_id(&doc, &a, "s");
        assert_eq!(s.bars, (true, false), "the content is taller: a bar on the right");
        assert_eq!(s.content, (85.0, 200.0), "the client width is 100 - 15");
        assert_eq!(s.max(), (0.0, 150.0));
        assert_eq!(s.client(), (85.0, 50.0));
    }

    #[test]
    fn hidden_scrolls_with_no_bar_and_scroll_always_has_one() {
        let (doc, a) = run("<style>body{margin:0} div{width:100px;height:50px} #h{overflow:hidden} #x{overflow:scroll} p{margin:0;height:80px;width:300px}</style><div id=h><p></p></div><div id=x></div>", (400.0, 400.0));
        let h = by_id(&doc, &a, "h");
        assert_eq!((h.bars, h.content), ((false, false), (300.0, 80.0)));
        let x = by_id(&doc, &a, "x");
        assert_eq!(x.bars, (true, true));
        assert_eq!(x.max(), (0.0, 0.0));
    }

    #[test]
    fn the_page_is_as_tall_as_its_content_and_fixed_boxes_do_not_count() {
        let (_, a) = run("<style>body{margin:0} #t{height:900px} #f{position:fixed;top:2000px;height:50px;width:50px}</style><div id=t></div><div id=f></div>", (300.0, 300.0));
        assert_eq!(a.page, (300.0, 900.0));
        let (_, b) = run("<style>body{margin:0} pre{margin:0}</style><pre>0123456789012345678901234567890123456789012345678901234567890123456789</pre>", (300.0, 300.0));
        assert_eq!(b.page.0, 70.0 * 7.8, "a `pre` has 13 px letters, and a long line is wider than the window: the page scrolls sideways");
    }

    #[test]
    fn what_a_container_holds_does_not_count_for_the_page() {
        let (_, a) = run("<style>body{margin:0} #s{overflow:hidden;height:40px} #c{height:5000px}</style><div id=s><div id=c></div></div>", (300.0, 300.0));
        assert_eq!(a.page.1, 40.0, "the box is 40 px tall: its 5000 px inside are clipped");
    }

    #[test]
    fn the_window_gets_the_overflow_of_the_root_or_the_body() {
        let (_, a) = run("<style>body{overflow:hidden}</style><p>x", (300.0, 300.0));
        assert_eq!(a.page_overflow, (Keyword::Hidden, Keyword::Hidden));
        let (_, a) = run("<style>html{overflow-y:scroll}</style><p>x", (300.0, 300.0));
        assert_eq!(a.page_overflow.1, Keyword::Scroll);
    }
}
