//! Fragments: the result of layout. A fragment is one rectangle on the page: the box of an element, a piece of text in
//! one line, or a list marker. Paint (module 5) draws them in order.
//!
//! Chrome (LayoutNG) writes the same kind of result: an immutable "fragment tree", where each fragment holds its size
//! and the place of its children relative to itself. Firefox writes the place and size into the frame (the box) itself.
//!
//! We keep all fragments in one `Vec`, in tree order (a parent, then its children), so paint reads them front to back
//! with no pointers. `end` is the place after the last fragment inside this one, so a whole subtree can be skipped
//! (for example, a box that is outside the window). While layout runs, a place is relative to the parent fragment:
//! a block can move after its children are done (margin collapsing moves it), and its children move with it for free.
//! At the end, `absolute` turns all places into page coordinates, in one pass.

use bare_html::dom::NodeId;

/// A rectangle in CSS pixels. `x` and `y` are its top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// What a fragment shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// The border box of an element: a block, an inline box (one piece for each line it is on), or an atomic inline.
    Box,
    /// A piece of a text node on one line: the bytes `start..end` of the node's text. Paint reads them from the DOM, and
    /// shows a run of collapsible spaces as one space (`text::shown`).
    Text { start: u32, end: u32 },
    /// The marker of a list item (`•`, `3.`). `number` is the place of the item in its list. `boxes::marker_text`
    /// gives the text.
    Marker { number: i32 },
    /// The static position of a box with `position: absolute` or `fixed`: where its margin box would start with
    /// `position: static`. Zero size. Layout uses it to place the box, and takes it out at the end.
    Static,
}

/// One rectangle of the result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fragment {
    pub rect: Rect,
    /// The element, or the text node. For a marker, the list item.
    pub node: NodeId,
    pub kind: Kind,
    /// The place after the last fragment inside this one. A fragment with nothing inside has `end` = its place + 1.
    pub end: u32,
}

/// A move by a part of a pixel (`Layout::slides`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slide {
    pub frag: u32,
    pub dx: f32,
    pub dy: f32,
}

/// The result of layout.
pub struct Layout {
    /// All fragments, in tree order, with places on the page.
    pub fragments: Vec<Fragment>,
    /// The size of the page: the width of the window, and the bottom of the root element's margin box. The page scrolls
    /// if `height` is more than the window.
    pub width: f32,
    pub height: f32,
    /// The size of the window that layout used (the window minus the page bars): the scrollport of the page.
    pub view: (f32, f32),
    /// The scrollbars of the `overflow: auto` boxes that needed them: (right, bottom), by `NodeId::index`. `scroll.rs` reads it.
    pub bars: crate::Fast<(bool, bool)>,
    /// The work that layout did again, in fragments (`Cx::work`). 0 for a page that lays nothing out twice.
    pub work: u64,
    /// The used tracks of the grid container that `layout_probing` was asked about. `None` for any other layout.
    pub tracks: Option<Tracks>,
    /// What the next layout of a window can use again (`crate::layout_kept`). `None` for the other layouts.
    pub kept: Option<crate::keep::Kept>,
    /// The boxes that `transform` turns, flips, scales or skews (`turns.rs`), by `NodeId::index`. Empty on most pages. The fragments of such
    /// a box and of what it holds stay where they are without the transform; paint and the hit test apply the matrix.
    pub turns: Vec<Turn>,
    /// The boxes that a transform moves by a part of a pixel, in the order of the fragments. The fragments have moved. Paint reads the move,
    /// because Chrome puts what such a box holds on whole pixels before the move.
    pub slides: Vec<Slide>,
    /// The faces of the page's `@font-face` rules that text needed and that were not loaded: numbers of the face set. Empty on a page with no
    /// web font. The page asks the loader for them (`Page::font_request`). Layout starts no download itself.
    pub font_requests: Vec<u16>,
}

/// A box that a matrix warps. `m` maps a point of the page (as the fragments have it, before this transform and those around the box)
/// to its place after the transform (`bare_css::transform::Mat`). The move is in whole pixels for a turn by a quarter or a flip. A matrix
/// that cannot be undone (`scale(0)`, the hidden back of a box) shows nothing of the box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turn {
    pub node: u32,
    /// The place of the fragment of the box in `Layout::fragments`.
    pub frag: u32,
    pub m: bare_css::transform::Mat,
}

impl Layout {
    /// The turn of the box `node`, if it has one.
    #[inline]
    pub fn turn_of(&self, node: NodeId) -> Option<&Turn> {
        let k = self.turns.binary_search_by_key(&(node.index() as u32), |t| t.node).ok()?;
        Some(&self.turns[k])
    }
}

/// The tracks of a grid container after layout, rows (0) and columns (1): their sizes, how many implicit tracks come before the
/// explicit ones, and the names of the explicit lines as (name, line number from 1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tracks {
    pub sizes: [Vec<f32>; 2],
    pub before: [usize; 2],
    pub names: [Vec<(String, i32)>; 2],
}

/// Turn the places of all fragments from "relative to the parent fragment" into page coordinates.
pub fn absolute(fragments: &mut [Fragment]) {
    // The open fragments: (the place after their last child, their corner on the page).
    let mut open: Vec<(u32, f32, f32)> = Vec::new();
    for (i, f) in fragments.iter_mut().enumerate() {
        while open.last().is_some_and(|&(end, _, _)| end as usize <= i) {
            open.pop();
        }
        let (dx, dy) = open.last().map_or((0.0, 0.0), |&(_, x, y)| (x, y));
        f.rect.x += dx;
        f.rect.y += dy;
        if f.end as usize > i + 1 {
            open.push((f.end, f.rect.x, f.rect.y));
        }
    }
}

/// Take out the `Static` fragments. They have nothing inside, so each `end` goes down by the number of them before it.
pub fn drop_statics(fragments: &mut Vec<Fragment>) {
    // `before[i]`: how many `Static` fragments come before the place `i`.
    let mut before = Vec::with_capacity(fragments.len() + 1);
    let mut n = 0u32;
    for f in fragments.iter() {
        before.push(n);
        n += (f.kind == Kind::Static) as u32;
    }
    before.push(n);
    if n == 0 {
        return;
    }
    fragments.retain(|f| f.kind != Kind::Static);
    for f in fragments.iter_mut() {
        f.end -= before[f.end as usize];
    }
}

/// Move the fragments from `from` to the end by `dx`, `dy`. Only the top ones move: the ones inside them are relative.
pub fn shift(fragments: &mut [Fragment], from: usize, dx: f32, dy: f32) {
    let mut i = from;
    while i < fragments.len() {
        fragments[i].rect.x += dx;
        fragments[i].rect.y += dy;
        i = fragments[i].end as usize;
    }
}

/// The baseline of the first line of text inside `out[at..end]`, from the top of the border box of the fragment `at` (`boxed`),
/// or from the top of the run of lines that starts there. `None` with no text. A block gives the baseline of its last line
/// (`block::Done::baseline`): this is for the first one.
pub(crate) fn first_baseline(tree: &crate::boxes::Tree, out: &[Fragment], at: usize, end: usize, boxed: bool) -> Option<f32> {
    // The fragments are in preorder with rects relative to the parent: walk down the first branch with text.
    fn find(tree: &crate::boxes::Tree, out: &[Fragment], mut i: usize, end: usize, y: f32) -> Option<f32> {
        while i < end {
            let f = &out[i];
            if let Kind::Text { .. } = f.kind {
                return Some(y + f.rect.y + crate::font::Metrics::of(tree.style(f.node)).ascent);
            }
            if f.end as usize > i + 1
                && let Some(b) = find(tree, out, i + 1, f.end as usize, y + f.rect.y)
            {
                return Some(b);
            }
            i = f.end as usize;
        }
        None
    }
    find(tree, out, at + boxed as usize, end, 0.0)
}
