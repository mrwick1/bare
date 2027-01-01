//! Layout: find the place and the size of every box on the page, from the DOM and the computed styles.
//!
//! `layout` is the way in. It walks the DOM once, from the `html` element down (`block.rs`, `inline.rs`), and writes a
//! list of fragments (`fragment.rs`): one rectangle for each box and each piece of text on a line.

pub mod advances;
pub mod anchors;
pub mod block;
pub mod boxes;
pub mod turns;
pub mod columns;
pub mod containers;
#[cfg(test)]
mod align_clear_tests;
#[cfg(test)]
mod align_rest_tests;
#[cfg(test)]
mod flex_known_tests;
#[cfg(test)]
mod keep_absolute_tests;
#[cfg(test)]
mod keep_floats_tests;
#[cfg(test)]
mod chrome_sizes_tests;
#[cfg(test)]
mod hanging_space_tests;
#[cfg(test)]
mod button_width_tests;
#[cfg(test)]
mod select_room_tests;
#[cfg(test)]
mod shared_space_tests;
#[cfg(test)]
mod nowrap_atomic_tests;
#[cfg(test)]
mod static_place_tests;
#[cfg(test)]
mod picture_padding_tests;
#[cfg(test)]
mod boxes_contents_tests;
mod breaks;
#[cfg(test)]
mod breaks_malayalam_tests;
pub mod controls;
pub mod flex;
#[cfg(test)]
mod generated_tests;
#[cfg(test)]
mod text_css_tests;
#[cfg(test)]
mod text_balance_tests;
#[cfg(test)]
mod columns_tests;
#[cfg(test)]
mod turns_tests;
#[cfg(test)]
mod grid_math_tests;
#[cfg(test)]
mod grid_small_fr_tests;
#[cfg(test)]
mod grid_subgrid_tests;
pub mod shape_outside;
#[cfg(test)]
mod shape_outside_tests;
pub mod face_tables;
pub mod outline;
mod face_analysis;
mod face_wide;
#[cfg(test)]
mod face_analysis_work_tests;
pub mod floats;
// `pub mod` makes the module visible to other crates: `bare_layout::boxes`.
pub mod font;
pub mod fragment;
pub mod grid;
pub mod inline;
pub mod intrinsic;
pub mod keep;
mod keep_items;
#[cfg(test)]
mod keep_items_tests;
#[cfg(test)]
mod keep_static_tests;
#[cfg(test)]
mod keep_vertical_tests;
#[cfg(test)]
mod list_number_tests;
mod memo;
pub mod scroll;
pub mod flow;
#[cfg(test)]
mod text_grid_tests;
#[cfg(test)]
mod text_break_tests;
#[cfg(test)]
mod flow_tests;
pub mod shape;
pub mod sticky;
pub mod table;
pub mod web;
#[cfg(test)]
mod web_tests;
#[cfg(test)]
mod web_wait_tests;
#[cfg(test)]
mod word_width_tests;
#[cfg(test)]
mod keep_fonts_tests;
#[cfg(test)]
mod web_chrome_tests;
#[cfg(test)]
mod web_features_tests;
pub mod text;

use bare_css::cascade::Styles;
use bare_html::dom::{Atom, Document, Fnv, NodeData, NodeId};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use block::{Pos, Space};
use fragment::{Fragment, Layout};

/// What all of layout shares while it runs.
pub struct Cx<'a> {
    pub tree: boxes::Tree<'a>,
    /// The fragments so far.
    pub out: Vec<Fragment>,
    /// How many blocks deep the walk is now. See `block::MAX_DEPTH`.
    pub depth: usize,
    /// A list item whose marker is not placed yet. The first line inside it takes it.
    pub marker: Option<NodeId>,
    /// The number of the last list item, for its marker.
    pub number: i32,
    /// The intrinsic widths of the boxes measured so far, by `NodeId::index` (`intrinsic.rs`).
    pub sizes: Fast<(f32, f32)>,
    /// How many intrinsic measures are running, one inside the other.
    pub measuring: u32,
    /// Empty lists of fragments, to use again for the next inline-block (`inline.rs`): no new allocation for each one.
    pub spare: Vec<Vec<Fragment>>,
    /// The floats of the block formatting context that is laid out now (`floats.rs`).
    pub floats: floats::Floats,
    /// See `Layout::bars`.
    pub bars: Fast<fragment::Bars>,
    /// See `Layout::lines`. A block that is kept from the last layout keeps its lines here.
    pub lines: Lines,
    /// How many layouts run again inside one another because a box found that it needs a scrollbar (`block::sized`).
    pub again: u32,
    /// The offsets of the boxes with `position: relative`, by `NodeId::index`. They move at the end of layout.
    pub rel: Fast<(f32, f32)>,
    /// The page has a box with `position: fixed`.
    pub fixed: bool,
    /// The static positions that wait for their containing block. With none, no walk is needed.
    pub waiting: u32,
    /// How many percents met a base that is not known (`block::resolve`). A flex item whose layout met none does not
    /// depend on its height: to stretch it, layout changes only its height (`flex.rs`).
    pub unknown: std::cell::Cell<u32>,
    /// The work that layout did more than once, in fragments: those of a layout that a flex or grid container threw away to lay the
    /// item out again, those of a scrollbar pass that was thrown away, and those that a kept layout put back (`memo.rs`). A page that
    /// lays nothing out twice has 0. Layout stops going deeper when it passes `budget` (`layout_within`).
    pub work: u64,
    pub budget: u64,
    /// How many boxes so far could run their content again for a scrollbar (`block::sized`). A layout that adds none does not read `bars`.
    pub scrolls: u32,
    /// How many flex and grid items so far were laid out (`Cx::lay_item`). A box that lays out none inside is cheap to run again: it is not kept.
    pub(crate) items: u32,
    /// `lay_item` keeps and finds results once `work` is this much (`memo.rs`).
    pub(crate) memo_from: u64,
    /// How many `lay_item` calls are running. Only inside one is `fx` written, because only a result of `lay_item` is put back.
    pub(crate) open: u32,
    /// What layout wrote by node (`rel`, `bars`), in order, and the results kept for boxes that run again (`memo.rs`).
    pub(crate) fx: Vec<memo::Effect>,
    pub(crate) memo: memo::Memo,
    /// The grid container whose track sizes the caller wants (`layout_probing`), and what its last layout found.
    pub(crate) probe: Option<NodeId>,
    pub(crate) tracks: Option<fragment::Tracks>,
    /// Give every inline box its own fragment, and every `br` a zero-width one (`layout_uncull`).
    pub(crate) uncull: bool,
    /// The lines are only counted (`inline::balance`): a box in a line needs its width, not its layout.
    pub(crate) counting: bool,
    /// The results kept for the next layout, and the ones of the last layout (`keep.rs`). `None` outside the window.
    pub(crate) keep: Option<keep::Keep<'a>>,
    /// Is the next `block::sized` for a stable block, and where was it in the last layout (`keep.rs`)?
    pub(crate) next: keep::Next,
    /// How many static positions layout wrote so far, and how many offsets and scrollbars it wrote by node (`keep.rs`).
    pub(crate) statics: u32,
    pub(crate) sets: u32,
    /// What a grid gives to a subgrid, and gets back (`grid/subgrid.rs`).
    pub(crate) subs: grid::Subs,
    /// The styles for vertical text, when the page has some, the flow that runs now, and the widths of the boxes of another flow (`flow.rs`).
    pub(crate) flows: Option<&'a flow::Flows<'a>>,
    pub(crate) flow: bare_css::flow::Flow,
    /// How many boxes around this one have another flow than the box around them (`flow::within`).
    pub(crate) turns: u32,
    pub(crate) across: Fast<f32>,
}

/// A table by `NodeId::index`. The page picks the keys, and it can only slow down its own layout, so the fast hash of `Document` is enough.
pub type Fast<V> = HashMap<u32, V, BuildHasherDefault<Fnv>>;

/// The parts of a pixel at the tops of lines, by text node and by the first byte of the text on the line (`Layout::lines`).
pub type Lines = HashMap<(u32, u32), f32, BuildHasherDefault<Fnv>>;

/// Lay out a page in a window of `viewport` (width, height) CSS pixels.
pub fn layout(doc: &Document, styles: &Styles, viewport: (f32, f32)) -> Layout {
    layout_within(doc, styles, viewport, u64::MAX)
}

/// `layout`, but it stops going deeper once it has done `budget` units of work (`Cx::work`). The fragments are then
/// incomplete: the caller must look at `Layout::work` and throw the result away when it is more than `budget`. Layout
/// cannot be interrupted, so this is how a caller bounds the time of a page that it does not trust.
pub fn layout_within(doc: &Document, styles: &Styles, viewport: (f32, f32), budget: u64) -> Layout {
    layout_probing(doc, styles, viewport, budget, None)
}

/// `layout_within`, and the used track sizes of the grid container `probe` go in `Layout::tracks` (for the resolved value of
/// `grid-template-columns`). The kept results of `memo.rs` are off then, so the sizes are those of the last real layout of the container.
pub fn layout_probing(doc: &Document, styles: &Styles, viewport: (f32, f32), budget: u64, probe: Option<NodeId>) -> Layout {
    layout_with(doc, styles, viewport, budget, probe, false, None)
}

/// `layout_within` for a window that lays out the same page again and again. The result keeps what the next layout can use again
/// (`Layout::kept`). Give the `kept` of the last layout and the `dirty` nodes (by `NodeId::index`: the changed nodes and all their
/// ancestors) to use its results where nothing changed; with `dirty: None` all is laid out again. The fragments are the same as
/// those of `layout_within`.
pub fn layout_kept(doc: &Document, styles: &Styles, viewport: (f32, f32), budget: u64, kept: Option<keep::Kept>, dirty: Option<&[bool]>) -> Layout {
    layout_with(doc, styles, viewport, budget, None, false, Some(keep::Keep::new(kept.unwrap_or_default(), dirty, viewport)))
}

/// The layout after a change of transforms only (`Change::Move`): `kept` is of the last layout, and it `fits` this window. No box has another
/// size or another place in the flow, so nothing is laid out: the boxes get their moves and their turns again.
pub fn layout_moved(doc: &Document, styles: &Styles, mut kept: keep::Kept) -> Layout {
    let _observe = bare_observe::process::span("layout", "moved");
    let viewport = kept.viewport();
    let flows = flow::Flows::new(doc, styles, viewport);
    let mut cx = context(doc, styles, kept.room(0), Lines::default(), flows.as_ref(), u64::MAX, None, false, None);
    let height = kept.again(&mut cx);
    let by_node = std::mem::take(&mut kept.by_node);
    Layout { by_node, ..placed(cx, viewport, height, Some(kept)) }
}

/// `layout_within`, but no inline box is culled: each has a fragment on each line, even with nothing to paint, and each `br` has
/// a text fragment of 0 width (`Kind::Text { start: 0, end: 1 }` on the `br`). `getClientRects` reads the place of an empty `span` and of a `br` there.
pub fn layout_uncull(doc: &Document, styles: &Styles, viewport: (f32, f32), budget: u64) -> Layout {
    layout_with(doc, styles, viewport, budget, None, true, None)
}

#[allow(clippy::too_many_arguments)]
fn context<'a>(doc: &'a Document, styles: &'a Styles, out: Vec<fragment::Fragment>, lines: Lines, flows: Option<&'a flow::Flows<'a>>, budget: u64, probe: Option<NodeId>, uncull: bool, keep: Option<keep::Keep<'a>>) -> Cx<'a> {
    Cx { lines, flows, flow: Default::default(), turns: 0, across: Fast::default(), tree: boxes::Tree::new(doc, styles), out, depth: 0, marker: None, number: 0, sizes: Fast::default(), measuring: 0, spare: Vec::new(), floats: Default::default(), bars: Fast::default(), again: 0, rel: Fast::default(), fixed: false, waiting: 0, unknown: Default::default(), work: 0, budget, scrolls: 0, items: 0, memo_from: if probe.is_some() { u64::MAX } else { memo::start().min(budget) }, open: 0, fx: Vec::new(), memo: Default::default(), probe, tracks: None, uncull, counting: false, keep, next: keep::Next::No, statics: 0, sets: 0, subs: Default::default() }
}

fn layout_with<'a>(doc: &'a Document, styles: &'a Styles, viewport: (f32, f32), budget: u64, probe: Option<NodeId>, uncull: bool, mut keep: Option<keep::Keep<'a>>) -> Layout {
        let _observe = bare_observe::process::span("layout", "layout");
    let out = keep.as_mut().map_or_else(|| Vec::with_capacity(doc.len()), |k| k.kept.room(doc.len()));
    let flows = flow::Flows::new(doc, styles, viewport);
    let lines = keep.as_mut().map_or_else(Lines::default, |k| std::mem::take(&mut k.kept.lines));
    let mut cx = context(doc, styles, out, lines, flows.as_ref(), budget, probe, uncull, keep);
    // Most pages make about one fragment for each DOM node: one for each element and each text on one line, none for
    // the `head` and for the spaces between blocks. Room for that many at once saves the copies of a `Vec` that grows.
    let mut height = 0.0;
    if let Some(root) = cx.tree.root() {
        // The root element sits in the window (the "initial containing block"). It makes its own block formatting
        // context, so its margins stay apart from the margins inside it.
        if let Some(k) = &cx.keep {
            cx.next = k.root(root);
        }
        let done = block::block(&mut cx, root, Space { width: viewport.0, height: Some(viewport.1) }, Pos::default());
        let root_box = cx.out[done.fragment].rect;
        cx.out[done.fragment].rect.y = done.margin_top;
        height = done.margin_top + done.height + done.margin_bottom;
        // The window is the containing block of the absolute boxes with no positioned block above them, and of the
        // `fixed` ones (the page is not scrolled). A positioned root took its own absolute boxes already.
        let window = fragment::Rect { x: -root_box.x, y: -done.margin_top, w: viewport.0, h: viewport.1 };
        let abs = cx.tree.position(root) == bare_css::values::Keyword::Static;
        if (abs || cx.fixed) && cx.waiting > 0 {
            block::out_of_flow(&mut cx, done.fragment, window, true, abs);
        }
        cx.out[done.fragment].end = cx.out.len() as u32;
    }
    let kept = cx.keep.take().map(|k| k.finish(&cx.out, &cx.rel, &cx.bars, &cx.lines, height, doc.pseudo_texts(), styles.letters()));
    if cx.statics > 0 {
        fragment::drop_statics(&mut cx.out);
    }
    placed(cx, viewport, height, kept)
}

/// The end of a layout: the fragments of `cx`, relative to their parents, get their offsets, their transforms and their places on the page.
fn placed(mut cx: Cx, viewport: (f32, f32), height: f32, kept: Option<keep::Kept>) -> Layout {
    // `position: relative` moves a block with all that is inside it. Inline boxes moved when their line was written.
    if !cx.rel.is_empty() {
        for f in &mut cx.out {
            if f.kind == fragment::Kind::Box
                && let Some(&(dx, dy)) = cx.rel.get(&(f.node.index() as u32))
                && !matches!(cx.tree.kind(f.node), boxes::Kind::Inline)
            {
                f.rect.x += dx;
                f.rect.y += dy;
            }
        }
    }
    // The transforms: a plain move moves the box, and all that is inside it, in the same way. The layout of the others does not change.
    let (turned, slides) = turns::moves(&mut cx);
    fragment::absolute(&mut cx.out);
    let turns = turns::turns(&cx, turned);
    let font_requests = if web::active() { web::take_requests() } else { Vec::new() };
    Layout { fragments: cx.out, width: viewport.0, height, view: viewport, bars: cx.bars, lines: cx.lines, work: cx.work, tracks: cx.tracks, kept, turns, slides, font_requests, by_node: Default::default(), plain: Default::default() }
}

/// The fragments as text, one on each line, for tests and for `bare --layout`: the name (with `#id` if the element has
/// one), then `x,y wxh`. Text fragments show their text.
pub fn dump(doc: &Document, layout: &Layout) -> String {
    let mut out = String::new();
    let mut ends: Vec<u32> = Vec::new();
    for (i, f) in layout.fragments.iter().enumerate() {
        while ends.last().is_some_and(|&e| e as usize <= i) {
            ends.pop();
        }
        out += &"  ".repeat(ends.len());
        let r = f.rect;
        let what = match (f.kind, doc.data(f.node)) {
            (fragment::Kind::Box, &NodeData::Element { name, .. }) => match doc.attr(f.node, Atom::ID) {
                Some(id) => format!("{}#{id}", doc.atom_str(name)),
                None => doc.atom_str(name).to_string(),
            },
            (fragment::Kind::Text { start, end }, &NodeData::Text(span)) => format!("{:?}", &doc.text(span)[start as usize..end as usize]),
            (fragment::Kind::Marker { number }, _) => format!("marker {number}"),
            _ => String::from("?"),
        };
        out += &format!("{what} {},{} {}x{}\n", r.x, r.y, r.w, r.h);
        if f.end as usize > i + 1 {
            ends.push(f.end);
        }
    }
    out
}
