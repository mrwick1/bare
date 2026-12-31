//! Scrolling in the browser host: the page and the scroll containers, the script API, and the `scroll` event.
//!
//! How it works
//! - Layout never changes for a scroll. `bare_layout::scroll::areas` finds the containers and their content size once per layout
//!   (`Frame::areas`). The offsets live here (`Dom::scrolling`, a `bare_paint::Scroll`): the page, and one pair per container.
//!   Paint and hit testing add them (`bare-paint`). A scroll step is: change an offset, draw the display list again.
//! - The rectangles of `getBoundingClientRect` come from `Geo::client_rect`. For a culled inline (no box fragment) they come from
//!   `browser_rects` (`getClientRects` is there too), which moves them with `Geo::shift`.
//! - The page bars. The window has a vertical bar when the page is taller than the window and a horizontal one when it is wider
//!   (`overflow: scroll` always, `hidden` never). A bar takes 15 px of the layout width or height, so the layout runs again at the
//!   smaller size. The state is kept (`Dom::layout_areas`): a page that does not change its bars is laid out once.
//! - Who may scroll. A wheel or a key scrolls what the user may scroll: `overflow: auto|scroll` only. A script scrolls `hidden` boxes
//!   too. Offsets are whole pixels and are clamped to `0..=scrollWidth - clientWidth` (and the same for the height).
//! - The wheel goes to the innermost container under the pointer that can move that way, and to the page when none can
//!   (scroll chaining). Keys scroll the page when the focus is not a field that uses the key: arrows 40 px, Page keys
//!   `max(h * 0.875, h - 40)` rounded down, Space and Shift+Space a page, Home and End the ends. Chrome gave these numbers
//!   (`tools/ui/chrome_scroll.mjs`).
//! - Script API: `scrollTop`, `scrollLeft` (get and set), `scrollWidth`, `scrollHeight`, `clientWidth`, `clientHeight`, `clientTop`,
//!   `clientLeft`, `getBoundingClientRect`, `scrollTo`, `scrollBy`, `scroll`, `scrollIntoView` on elements; `scrollX`, `scrollY`,
//!   `pageXOffset`, `pageYOffset`, `innerWidth`, `innerHeight`, `scrollTo`, `scrollBy`, `scroll` on the window; `document.scrollingElement`.
//!   Reading an offset costs nothing (the offsets are clamped when they are set and at each frame). The other reads and every write
//!   run the cascade and one layout, like `offsetWidth`.
//! - The `scroll` event. A change of an offset queues the target once, in the order of the changes. One task (`Task::Scroll`, 16 ms
//!   after the first change) sends one `scroll` event to each queued target. The window sends them right after the input that
//!   scrolled. The page's event is sent to the document and bubbles to the window; an element's does not bubble.
//!
//! Gates and differences (recorded, none is faked)
//! - `position: sticky` is modelled (`bare_layout::sticky`): the reads below give the stuck place for the offsets of that moment. `scroll-snap`, `scroll-behavior`,
//!   `scroll-padding` and `scroll-margin` are in `browser_scroll_snap.rs`. A scroll of the user is instant (Chrome animates a key scroll, then
//!   ends at the same place).
//! - `scrollWidth` and `scrollHeight` of an element that does not clip are its padding box (its overflow is not counted).
//! - The keys scroll the page only, not the container that holds the focus. A script `focus()` does not scroll; Tab does.
//! - `getBoundingClientRect` is a plain object with the eight fields, like `ResizeObserver` entries. Transforms are not in the engine.
//! - `100vh` and `vw` use the window minus the bars; Chrome uses the window.

#[path = "browser_scroll_snap.rs"]
mod snap;

use crate::eng::{Eng, Ops};
use crate::browser::*;
use crate::browser_geometry::{Lay, border_box};
use crate::browser_scoped::*;
use bare_js_api::{Args, Local, Type};
use bare_css::cascade::Styles;
use bare_css::values::{Keyword, Property, Value as Cv};
use bare_html::dom::{Document, NodeData, NodeId};
use bare_layout::fragment::{Layout, Rect};
use bare_layout::keep::Kept;
use bare_layout::scroll::{self, Areas};
use bare_paint::Scroll;
use std::cell::{Ref, RefCell};
use std::rc::Rc;

/// The width of a classic scrollbar.
/// An arrow key moves 40 px (Chrome: `kPixelsPerLineStep`).
pub const LINE: f32 = 40.0;

/// A key that scrolls the page, found by the key default and used by the window (which has the layout).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollKey {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

#[derive(Default)]
struct Inner {
    scroll: Scroll,
    /// The bars of the page at the last layout: vertical, horizontal.
    bars: (bool, bool),
    /// Was the page laid out? Then `bars` are its bars.
    laid: bool,
    /// Targets with a `scroll` event to send: `None` is the document.
    pending: Vec<Option<NodeId>>,
    queued: bool,
    key: Option<ScrollKey>,
    /// Counts the changes of an offset: a key for `IntersectionObserver` (`browser_intersection.rs`).
    epoch: u64,
    /// The smooth scroll that runs, and whether a window shows the page (only then a scroll is smooth).
    glide: Option<snap::Glide>,
    window: bool,
}

#[derive(Default)]
pub(crate) struct Scrolling {
    s: RefCell<Inner>,
}

/// Everything a scroll decision reads: the page at one time.
pub(crate) struct Geo<'a> {
    pub doc: &'a Document,
    pub styles: &'a Styles,
    pub layout: &'a Layout,
    pub areas: &'a Areas,
    /// The window size, and the page bars.
    pub window: (f32, f32),
    pub bars: (bool, bool),
    /// The room for the `extents` of the fragments, with a layout that is kept (`Lay::extents`).
    pub extents: Option<&'a std::cell::OnceCell<Vec<[f32; 4]>>>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Align {
    Start,
    Center,
    End,
    Nearest,
    /// Chrome's focus rule: no move when it is all in view, centered when none of it is, else nearest.
    IfNeeded,
}

fn keyword(styles: &Styles, n: NodeId, p: Property) -> Keyword {
    match styles.style(n).map(|s| s.get(p)) {
        Some(Cv::Keyword(k)) => k,
        _ => Keyword::Visible,
    }
}

fn round(v: f32) -> f32 {
    (v + 0.5).floor()
}

impl Geo<'_> {
    /// The elements at the window point (`x`, `y`), the topmost first. The bounds of the boxes are made one time for a layout that is kept, so a script
    /// that asks for many points reads the boxes around each point, not the page.
    pub(crate) fn hits(&self, s: &Scroll, x: f32, y: f32) -> Vec<NodeId> {
        let ext = self.extents.map(|e| {
            &e.get_or_init(|| {
                let mut out = Vec::new();
                bare_paint::display::extents(self.styles, self.layout, &mut out);
                out
            })[..]
        });
        bare_paint::hit::hits_scrolled(self.doc, self.styles, self.layout, self.areas, s, ext, x, y)
    }

    /// The size the page content sees: the window without the bars.
    pub fn view(&self) -> (f32, f32) {
        let bar = self.areas.page_bar.width;
        ((self.window.0 - if self.bars.0 { bar } else { 0.0 }).max(0.0), (self.window.1 - if self.bars.1 { bar } else { 0.0 }).max(0.0))
    }

    pub fn page_max(&self) -> (f32, f32) {
        let v = self.view();
        (round(self.areas.page.0 - v.0).max(0.0), round(self.areas.page.1 - v.1).max(0.0))
    }

    fn max_of(&self, n: NodeId) -> (f32, f32) {
        self.areas.get(n).map_or((0.0, 0.0), |a| {
            let m = a.max();
            (round(m.0), round(m.1))
        })
    }

    /// Does the user scroll this box? (`auto` or `scroll` on the axis.)
    fn user(&self, n: NodeId) -> (bool, bool) {
        let k = |p| matches!(keyword(self.styles, n, p), Keyword::Auto | Keyword::Scroll);
        (k(Property::OverflowX), k(Property::OverflowY))
    }

    /// Can the user scroll this box: `overflow: scroll`, or `auto` with more content than room?
    pub fn has_bar(&self, n: NodeId) -> bool {
        let (max, k) = (self.max_of(n), |p| keyword(self.styles, n, p));
        self.areas.get(n).is_some() && [(max.0, k(Property::OverflowX)), (max.1, k(Property::OverflowY))].iter().any(|&(m, k)| k == Keyword::Scroll || k == Keyword::Auto && m > 0.0)
    }

    fn page_user(&self) -> (bool, bool) {
        let (x, y) = self.areas.page_overflow;
        let k = |k| !matches!(k, Keyword::Hidden | Keyword::Clip);
        (k(x), k(y))
    }

    /// Put every offset in range, and forget a box that is not a scroll container any more. Gives whether something moved.
    pub fn clamp(&self, s: &mut Scroll) -> bool {
        let before = s.clone();
        let m = self.page_max();
        (s.x, s.y) = (s.x.clamp(0.0, m.0), s.y.clamp(0.0, m.1));
        s.nodes.retain(|n, _| self.areas.get(*n).is_some());
        for (n, o) in s.nodes.iter_mut() {
            let m = self.max_of(*n);
            *o = (o.0.clamp(0.0, m.0), o.1.clamp(0.0, m.1));
        }
        s.nodes.retain(|_, o| *o != (0.0, 0.0));
        *s != before
    }

    /// Scroll by a wheel or a touchpad: the innermost box from `from` that can move that way, else the page.
    pub fn wheel(&self, s: &mut Scroll, from: Option<NodeId>, dx: f32, dy: f32) -> bool {
        let moves = |cur: f32, max: f32, d: f32, user: bool| user && ((d > 0.0 && cur < max) || (d < 0.0 && cur > 0.0));
        let mut cur = from;
        while let Some(n) = cur {
            if self.areas.get(n).is_some() {
                let (o, m, u) = (s.of(n), self.max_of(n), self.user(n));
                let (mx, my) = (moves(o.0, m.0, dx, u.0), moves(o.1, m.1, dy, u.1));
                if mx || my {
                    let to = (if mx { (o.0 + dx).clamp(0.0, m.0) } else { o.0 }, if my { (o.1 + dy).clamp(0.0, m.1) } else { o.1 });
                    s.nodes.insert(n, self.snap(Some(n), o, (round(to.0), round(to.1)), true));
                    return s.of(n) != o;
                }
            }
            cur = self.doc.parent(n);
        }
        let (m, u) = (self.page_max(), self.page_user());
        let (mx, my) = (moves(s.x, m.0, dx, u.0), moves(s.y, m.1, dy, u.1));
        if !(mx || my) {
            return false;
        }
        let old = (s.x, s.y);
        if mx {
            s.x = round((s.x + dx).clamp(0.0, m.0));
        }
        if my {
            s.y = round((s.y + dy).clamp(0.0, m.1));
        }
        (s.x, s.y) = self.snap(None, old, (s.x, s.y), true);
        (s.x, s.y) != old
    }

    /// Scroll the page by a key. Gives whether it moved.
    pub fn key(&self, s: &mut Scroll, k: ScrollKey) -> bool {
        let (m, v) = (self.page_max(), self.view());
        if !self.page_user().1 && !matches!(k, ScrollKey::Left | ScrollKey::Right) {
            return false;
        }
        let page = (v.1 * 0.875).floor().max(v.1 - LINE);
        let (x, y) = (s.x, s.y);
        match k {
            ScrollKey::Up => s.y -= LINE,
            ScrollKey::Down => s.y += LINE,
            ScrollKey::Left => s.x -= LINE,
            ScrollKey::Right => s.x += LINE,
            ScrollKey::PageUp => s.y -= page,
            ScrollKey::PageDown => s.y += page,
            ScrollKey::Home => s.y = 0.0,
            ScrollKey::End => s.y = m.1,
        }
        (s.x, s.y) = self.snap(None, (x, y), (s.x.clamp(0.0, m.0), s.y.clamp(0.0, m.1)), true);
        (s.x, s.y) != (x, y)
    }

    /// The border box of `n` in the layout: its fragments, or for a shape of an `<svg>` its box in the drawing.
    fn box_of(&self, n: NodeId) -> Option<Rect> {
        border_box(self.layout, n).or_else(|| crate::browser_svg::layout_box(self, n))
    }

    /// The border box of `n` in window coordinates (what `getBoundingClientRect` gives), with the offsets of the page and of the
    /// containers around it taken off. A box in a fixed box does not move with the page. `None`: no box.
    pub fn client_rect(&self, s: &Scroll, n: NodeId) -> Option<Rect> {
        let mut r = self.turned(n, self.box_of(n)?);
        let (dx, dy) = self.shift(s, n);
        (r.x, r.y) = (r.x + dx, r.y + dy);
        Some(r)
    }

    /// The box `r` of `n` or of a piece of its text as the transforms that turn or flip `n` and the boxes around it show it: the box of its four corners
    /// (`getBoundingClientRect` of a turned box, as in Chrome). `r` itself on a page with no such transform.
    pub fn turned(&self, n: NodeId, r: Rect) -> Rect {
        if self.layout.turns.is_empty() {
            return r;
        }
        let mut b = [r.x, r.y, r.x + r.w, r.y + r.h];
        let mut cur = Some(n);
        while let Some(a) = cur {
            if let Some(t) = self.layout.turn_of(a) {
                b = bare_css::transform::bounds(t.m, b);
            }
            cur = self.doc.parent(a);
        }
        Rect { x: b[0], y: b[1], w: b[2] - b[0], h: b[3] - b[1] }
    }

    /// How far a box or a piece of text of `n` moves from its place in the layout to its place in the window: the sticky offset, minus the
    /// offsets of the page and of the containers around it. A box in a fixed box does not move with the page.
    pub fn shift(&self, s: &Scroll, n: NodeId) -> (f32, f32) {
        let (sx, sy) = self.stuck(s, n);
        let (mut dx, mut dy) = (0.0, 0.0);
        let mut fixed = keyword(self.styles, n, Property::Position) == Keyword::Fixed;
        let mut cur = self.doc.parent(n);
        while let Some(a) = cur.filter(|_| !fixed) {
            if self.areas.get(a).is_some() {
                let o = s.of(a);
                (dx, dy) = (dx + o.0.round(), dy + o.1.round());
            }
            fixed = keyword(self.styles, a, Property::Position) == Keyword::Fixed;
            cur = self.doc.parent(a);
        }
        if !fixed {
            (dx, dy) = (dx + s.x.round(), dy + s.y.round());
        }
        (sx - dx, sy - dy)
    }

    /// How far `position: sticky` moves `n` from its normal place for these offsets: the offset of the nearest sticky box at or above it, which
    /// holds the offsets of the sticky boxes above that one. A box in a fixed box is not moved.
    pub fn stuck(&self, s: &Scroll, n: NodeId) -> (f32, f32) {
        stuck(self.doc, self.styles, self.areas, s, n)
    }

    /// Scroll the containers around `n` and then the page so that `n` shows: `ax` along the line, `ay` across it.
    pub fn reveal(&self, s: &mut Scroll, n: NodeId, ax: Align, ay: Align) -> bool {
        let Some(mut r) = self.box_of(n) else { return false };
        let (sx, sy) = self.stuck(s, n);
        let m = self.margins(n);
        r = Rect { x: r.x + sx - m[3], y: r.y + sy - m[0], w: r.w + m[1] + m[3], h: r.h + m[0] + m[2] };
        // The focus and a driver want to see the box: it does not snap away.
        let snaps = ay != Align::IfNeeded;
        let before = s.clone();
        let mut path = Vec::new();
        let mut cur = self.doc.parent(n);
        let mut fixed = keyword(self.styles, n, Property::Position) == Keyword::Fixed;
        while let Some(a) = cur.filter(|_| !fixed) {
            if self.areas.get(a).is_some() {
                path.push(a);
            }
            fixed = keyword(self.styles, a, Property::Position) == Keyword::Fixed;
            cur = self.doc.parent(a);
        }
        for a in path {
            let area = self.areas.get(a).expect("listed");
            let (o, m, c) = (s.of(a), self.max_of(a), area.client());
            let p = self.paddings(Some(a), c);
            let to = (
                (align(r.x, r.w, area.pad.x + o.0 + p[3], c.0 - p[1] - p[3], ax) - area.pad.x - p[3]).clamp(0.0, m.0),
                (align(r.y, r.h, area.pad.y + o.1 + p[0], c.1 - p[0] - p[2], ay) - area.pad.y - p[0]).clamp(0.0, m.1),
            );
            let to = (round(to.0), round(to.1));
            let to = if snaps { self.snap(Some(a), o, to, false) } else { to };
            s.nodes.insert(a, to);
            // What the container moved is out of the way of the box for the next container.
            (r.x, r.y) = (r.x - (to.0 - o.0), r.y - (to.1 - o.1));
        }
        if !fixed {
            let (m, v) = (self.page_max(), self.view());
            let (p, old) = (self.paddings(None, v), (s.x, s.y));
            s.x = round((align(r.x, r.w, s.x + p[3], v.0 - p[1] - p[3], ax) - p[3]).clamp(0.0, m.0));
            s.y = round((align(r.y, r.h, s.y + p[0], v.1 - p[0] - p[2], ay) - p[0]).clamp(0.0, m.1));
            if snaps {
                (s.x, s.y) = self.snap(None, old, (s.x, s.y), false);
            }
        }
        s.nodes.retain(|_, o| *o != (0.0, 0.0));
        *s != before
    }
}

/// The new start of the view (`view0`, length `vlen`) so that the span `start..start + len` shows as `how` says.
fn align(start: f32, len: f32, view0: f32, vlen: f32, how: Align) -> f32 {
    let end = start + len;
    let inside = start >= view0 && end <= view0 + vlen;
    let apart = end <= view0 || start >= view0 + vlen;
    let nearest = || {
        if start < view0 && end > view0 + vlen {
            view0
        } else if start < view0 || (len > vlen && start > view0) {
            start
        } else if end > view0 + vlen {
            end - vlen
        } else {
            view0
        }
    };
    match how {
        Align::Start => start,
        Align::End => end - vlen,
        Align::Center => start + len / 2.0 - vlen / 2.0,
        Align::Nearest => nearest(),
        Align::IfNeeded if inside => view0,
        Align::IfNeeded if apart => start + len / 2.0 - vlen / 2.0,
        Align::IfNeeded => nearest(),
    }
}

/// How far `position: sticky` moves `n` from its normal place for the offsets `s`: the offset of the nearest sticky box at or above it, which
/// holds the offsets of the sticky boxes above that one. A box in a fixed box is not moved.
fn stuck(doc: &Document, styles: &Styles, areas: &Areas, s: &Scroll, n: NodeId) -> (f32, f32) {
    if areas.sticky.is_empty() {
        return (0.0, 0.0);
    }
    let mut cur = Some(n);
    while let Some(a) = cur {
        if keyword(styles, a, Property::Position) == Keyword::Fixed {
            break;
        }
        if let Some(k) = areas.sticky_of(a) {
            return areas.stuck(k, (s.x, s.y), &|c| s.of(c)).1;
        }
        cur = doc.parent(a);
    }
    (0.0, 0.0)
}

/// A page with this many nodes starts with a vertical bar (`Dom::layout_areas_from`), and keeps it when its content is this many windows high.
const LONG_PAGE: (usize, f32) = (1000, 3.0);

/// The page bars that `areas` needs when the window is `vp` and the bars are `bars` now.
fn need_bars(a: &Areas, vp: (f32, f32), bars: (bool, bool)) -> (bool, bool) {
    let want = |k: Keyword, content: f32, avail: f32| match k {
        Keyword::Scroll => true,
        Keyword::Auto | Keyword::Visible => content > avail + 0.01,
        _ => false,
    };
    let (ox, oy) = a.page_overflow;
    let bar = a.page_bar.width;
    (want(oy, a.page.1, vp.1 - if bars.1 { bar } else { 0.0 }), want(ox, a.page.0, vp.0 - if bars.0 { bar } else { 0.0 }))
}

impl<E: Eng> Dom<E> {
    /// One bounded layout of the page with its bars: the layout runs again at the smaller size when a bar appears or goes away.
    /// The bars are remembered, so a page that keeps them is laid out once. Gives the layout, the scroll containers and the bars.
    /// `keep`: the layout keeps what the next one can use again, and uses what the last one kept (`bare_layout::layout_kept`).
    pub(crate) fn layout_areas(&self, it: &mut E::Vm, styles: &Styles, keep: Option<(Option<Kept>, Option<&[bool]>)>) -> R<E, (Layout, Areas, (bool, bool))> {
        self.layout_areas_from(it, styles, keep, 0)
    }

    /// `layout_areas` after `n` layouts that gave another set of bars each.
    pub(crate) fn layout_areas_from(&self, it: &mut E::Vm, styles: &Styles, mut keep: Option<(Option<Kept>, Option<&[bool]>)>, mut n: u32) -> R<E, (Layout, Areas, (bool, bool))> {
        let vp = self.plat.s.borrow().viewport;
        let (mut bars, laid) = {
            let s = self.scrolling.s.borrow();
            (s.bars, s.laid)
        };
        let bar = scroll::Bar::page(&self.doc.borrow(), styles).width;
        // The first layout of a long page: it needs a vertical bar, so start with one (as Chrome does), and do not lay out the page at the full width first.
        let mut guess = !laid && {
            let doc = self.doc.borrow();
            doc.len() >= LONG_PAGE.0 && matches!(scroll::page_overflow(&doc, styles).1, Keyword::Scroll | Keyword::Auto | Keyword::Visible)
        };
        bars.0 |= guess;
        loop {
            let at = (vp.0 - if bars.0 { bar } else { 0.0 }, vp.1 - if bars.1 { bar } else { 0.0 });
            let mut layout = self.layout_at(it, styles, at, keep.take())?;
            let areas = scroll::areas(&self.doc.borrow(), styles, &layout);
            let mut need = need_bars(&areas, vp, bars);
            if std::mem::take(&mut guess) && !(need.0 && areas.page.1 >= vp.1 * LONG_PAGE.1) {
                // The page can fit in the window with no bar: start as every other page does.
                need = (false, false);
            } else {
                n += 1;
            }
            if need == bars || n >= 3 {
                let mut s = self.scrolling.s.borrow_mut();
                (s.bars, s.laid) = (bars, true);
                drop(s);
                return Ok((layout, areas, bars));
            }
            // Another size: nothing of this layout can be used again, but the next one keeps what it makes.
            if let Some(k) = layout.kept.take() {
                keep = Some((Some(k), None));
            }
            bars = need;
        }
    }

    /// The layout after a change of transforms only, from what the last one kept (`bare_layout::layout_moved`). When
    /// the window is not the one of the last layout, or the page gets or loses a bar, the page is laid out again.
    pub(crate) fn layout_moved(&self, it: &mut E::Vm, styles: &Styles, kept: Option<Kept>) -> R<E, (Layout, Areas, (bool, bool))> {
        let vp = self.plat.s.borrow().viewport;
        let bars = self.scrolling.s.borrow().bars;
        let bar = scroll::Bar::page(&self.doc.borrow(), styles).width;
        let at = (vp.0 - if bars.0 { bar } else { 0.0 }, vp.1 - if bars.1 { bar } else { 0.0 });
        let kept = match kept {
            Some(k) if k.fits(at) => k,
            other => return self.layout_areas(it, styles, Some((other, None))),
        };
        let t0 = crate::force::start();
        // A `::before` or `::after` can have a style with a new number.
        self.sync_generated(styles);
        let doc = self.doc.borrow();
        let mut layout = bare_layout::layout_moved(&doc, styles, kept);
        it.charge_o(layout.fragments.len() as u64 + 1)?;
        let areas = scroll::areas(&doc, styles, &layout);
        crate::force::layout("moved", t0, layout.fragments.len() as u64);
        let need = need_bars(&areas, vp, bars);
        if need == bars {
            return Ok((layout, areas, bars));
        }
        self.scrolling.s.borrow_mut().bars = need;
        self.layout_areas_from(it, styles, Some((layout.kept.take(), None)), 1)
    }

    /// `layout_areas` for a read (`offsetWidth`, `scrollWidth`, `getBoundingClientRect`): the layout of the last read is used again while its
    /// inputs are the same, so a loop of reads over a page that does not change lays it out once and charges one step for each later read.
    /// The styles are compared by address: the cascade hands out the same `Rc` while it is valid, and a new cascade drops this entry (so a new
    /// `Styles` on the address of a freed one is never read with the old layout), as a restyle in place that changes a size does. The hover,
    /// active and focus state is not an input: it changes a layout only through a style. Not used with a probe or `uncull`
    /// (they change what the layout holds).
    pub(crate) fn layout_shared(&self, it: &mut E::Vm, styles: &Rc<Styles>) -> R<E, Rc<Lay>> {
        let key = {
            let doc = self.doc.borrow();
            let g = &self.geometry;
            let vp = self.plat.s.borrow().viewport;
            (g.probe.get().is_none() && !g.uncull.get())
                .then(|| (Rc::as_ptr(styles) as usize, doc.style_revision(), doc.layout_revision(), doc.text_revision(), doc.len(), (vp.0.to_bits(), vp.1.to_bits()), (bare_layout::web::generation(), bare_layout::web::version())))
        };
        if let Some(k) = key
            && let Some(s) = self.geometry.shared.borrow().as_ref()
            && s.is(&k)
        {
            it.charge_o(1)?;
            crate::force::layout("hit", crate::force::start(), 0);
            return Ok(s.lay.clone());
        }
        let Some(key) = key else {
            let (layout, areas, bars) = self.layout_areas(it, styles, None)?;
            return Ok(Rc::new(Lay { layout, areas, bars, extents: Default::default() }));
        };
        let pictures = self.doc.borrow().css_pictures();
        let old = self.geometry.shared.borrow_mut().take().filter(|s| s.key.0 == key.0 && s.key.6 == key.6 && s.pictures == pictures);
        let turned = old.as_ref().is_some_and(|s| s.but_turned(&key));
        let (layout, areas, bars) = match old.and_then(|s| Some((s.log?, s.lay))) {
            // Only transforms changed.
            Some((_, lay)) if turned => {
                self.layout_moved(it, styles, Rc::try_unwrap(lay).ok().and_then(|mut l| l.layout.take_kept()))?
            }
            // The styles changed in place since the last layout. A page that does that does it again, so this layout keeps its results, and it uses
            // the ones of the last layout, if that kept any.
            Some((log, lay)) => {
                let mut kept = Rc::try_unwrap(lay).ok().and_then(|mut l| l.layout.take_kept());
                let mut moved = log.moved;
                if let Some(k) = &kept {
                    self.moved_texts(styles, k, &mut moved);
                }
                let dirty = kept.as_ref().map(|_| crate::browser_ui::dirty_boxes(&self.doc.borrow(), styles, &log.marks, &moved));
                // No box changed, as in `refresh_once`: a node out of the page, or an attribute that only the styles read. The form state can change the
                // text of a control, and no box is known for it: all is laid out again.
                let root = self.doc.borrow().root().index();
                if dirty.as_ref().is_some_and(|d| !d.get(root).is_some_and(|d| *d)) && !log.marks.iter().any(|m| matches!(m, bare_html::dom::Mark::Ui { .. })) {
                    self.layout_moved(it, styles, kept)?
                } else {
                    // A change that no box is known for: all is laid out again.
                    let dirty = dirty.filter(|d| !d.is_empty());
                    self.layout_areas(it, styles, Some((kept.take(), dirty.as_deref())))?
                }
            }
            // The first layout of a page can be the only one. A page that reads again after a new cascade goes on to read after each change: the
            // layout keeps its results at once.
            _ => {
                let again = self.geometry.stats.get().layouts > 0;
                self.layout_areas(it, styles, again.then_some((None, None)))?
            }
        };
        let lay = Rc::new(Lay { layout, areas, bars, extents: Default::default() });
        *self.geometry.shared.borrow_mut() = Some(crate::browser_geometry::Shared { key, lay: lay.clone(), attrs: bare_css::generated::reads_attrs(styles), pictures, stale: false, log: None });
        Ok(lay)
    }

    /// The `::before` and `::after` nodes of `styles`, unless `moved_texts` made them just now.
    pub(crate) fn sync_generated(&self, styles: &Styles) {
        if !self.geometry.synced.take()
            && let Ok(mut doc) = self.doc.try_borrow_mut()
        {
            bare_css::generated::sync(&mut doc, styles);
        }
    }

    /// Add the elements that have a `::before` or `::after` with another text than in the layout that made `kept` to `moved`. A counter or a quote counts the boxes
    /// before it, and `attr()` reads an attribute, so no change names these boxes. The same for the texts with another `::first-letter`.
    pub(crate) fn moved_texts(&self, styles: &Styles, kept: &Kept, moved: &mut Vec<NodeId>) {
        if (bare_css::generated::reads_text(styles) || bare_css::generated::has_letters(styles) || !kept.letters().is_empty())
            && let Ok(mut doc) = self.doc.try_borrow_mut()
        {
            bare_css::generated::sync(&mut doc, styles);
            self.geometry.synced.set(true);
            moved.extend(doc.pseudo_since(kept.texts()));
            moved.extend(styles.letters_since(kept.letters()).into_iter().filter_map(|n| doc.node_at(n as usize)));
        }
    }

    /// The page as scrolling sees it now: runs the cascade and the layout, then `f`. `f` may change the offsets: the changes are
    /// stored, and the targets are queued for a `scroll` event.
    pub(crate) fn with_geo<T>(&self, it: &mut E::Vm, f: impl FnOnce(&Geo, &mut Scroll) -> T) -> R<E, T> {
        self.with_geo_it(it, |g, s, _| f(g, s))
    }

    /// `with_geo`, and `f` may run one more layout (`layout_at`).
    pub(crate) fn with_geo_it<T>(&self, it: &mut E::Vm, f: impl FnOnce(&Geo, &mut Scroll, &mut E::Vm) -> T) -> R<E, T> {
        let styles = self.cascade_now(it)?;
        let lay = self.layout_shared(it, &styles)?;
        let doc = self.doc.borrow();
        let g = Geo { doc: &doc, styles: &styles, layout: &lay.layout, areas: &lay.areas, window: self.plat.s.borrow().viewport, bars: lay.bars, extents: Some(&lay.extents) };
        let mut s = self.scrolling.s.borrow().scroll.clone();
        g.clamp(&mut s);
        let out = f(&g, &mut s, it);
        drop(doc);
        self.store_scroll(s);
        Ok(out)
    }

    /// `stuck` for the stored offsets: what `offsetTop` and `offsetLeft` add to the place of a box.
    pub(crate) fn stuck_now(&self, styles: &Styles, areas: &Areas, n: NodeId) -> (f32, f32) {
        let s = self.scrolling.s.borrow();
        stuck(&self.doc.borrow(), styles, areas, &s.scroll, n)
    }

    /// Keep the new offsets and queue a `scroll` event for each target that moved.
    pub(crate) fn store_scroll(&self, new: Scroll) {
        let mut st = self.scrolling.s.borrow_mut();
        let old = std::mem::replace(&mut st.scroll, new);
        let now = &st.scroll;
        let mut moved = Vec::new();
        if (old.x, old.y) != (now.x, now.y) {
            moved.push(None);
        }
        let mut nodes: Vec<NodeId> = old.nodes.keys().chain(now.nodes.keys()).copied().collect();
        nodes.sort_by_key(|n| n.index());
        nodes.dedup();
        moved.extend(nodes.into_iter().filter(|&n| old.of(n) != now.of(n)).map(Some));
        st.epoch += !moved.is_empty() as u64;
        for t in moved {
            if !st.pending.contains(&t) {
                st.pending.push(t);
            }
        }
    }

    /// Put the stored offsets in range for this layout. A change queues a `scroll` event.
    pub(crate) fn clamp_scroll(&self, styles: &Styles, layout: &Layout, areas: &Areas, bars: (bool, bool)) {
        let doc = self.doc.borrow();
        let g = Geo { doc: &doc, styles, layout, areas, window: self.plat.s.borrow().viewport, bars, extents: None };
        let mut s = self.scrolling.s.borrow().scroll.clone();
        if g.clamp(&mut s) {
            drop(doc);
            self.store_scroll(s);
        }
    }

    pub(crate) fn scroll_epoch(&self) -> u64 {
        self.scrolling.s.borrow().epoch
    }

    /// Should the scheduler queue the `scroll` step now? Marks it queued when it says yes.
    pub(crate) fn scroll_wants_task(&self) -> bool {
        let mut st = self.scrolling.s.borrow_mut();
        if st.queued || st.pending.is_empty() {
            return false;
        }
        st.queued = true;
        true
    }

    /// Send one `scroll` event to each target that moved since the last time.
    pub(crate) fn flush_scroll(&self, it: &mut E::Vm) -> R<E, ()> {
        let list = {
            let mut st = self.scrolling.s.borrow_mut();
            st.queued = false;
            std::mem::take(&mut st.pending)
        };
        for t in list {
            let (target, bubbles) = match t {
                None => (self.doc.borrow().root(), true),
                Some(n) => (n, false),
            };
            let ev = self.new_event(it, "scroll", bubbles, false, false, None)?;
            self.st.borrow_mut().events.get_mut(&ev).expect("just made").trusted = true;
            self.dispatch(it, Target::Node(target), ev)?;
        }
        Ok(())
    }

    /// Scroll to the fragment of the document URL (HTML "scroll to the fragment"): the element whose id is the fragment, then the
    /// percent-decoded fragment, then the first `<a>` with that `name`, at the top of the view. `top` with no such element is the top
    /// of the page. No fragment or no target does nothing.
    pub(crate) fn scroll_to_fragment(&self, it: &mut E::Vm) -> R<E, ()> {
        let Some(frag) = self.cur_rec().ok().and_then(|r| r.frag) else { return Ok(()) };
        let decoded = String::from_utf8(crate::downloads::percent_decode(&frag)).unwrap_or_default();
        let target = {
            let doc = self.doc.borrow();
            let root = doc.root();
            let find = |hit: &dyn Fn(NodeId) -> bool| {
                let (mut cur, mut depth) = (root, 0);
                while let Some((n, d)) = crate::browser_dom::next_in(&doc, root, cur, depth) {
                    (cur, depth) = (n, d);
                    if hit(n) {
                        return Some(n);
                    }
                }
                None
            };
            let id = |want: &str| find(&|n| !want.is_empty() && doc.attr(n, bare_html::dom::Atom::ID) == Some(want));
            id(&frag).or_else(|| id(&decoded)).or_else(|| {
                find(&|n| !decoded.is_empty() && crate::browser_dom::is_named(&doc, n, &["a"]) && doc.attr(n, bare_html::dom::Atom::NAME) == Some(decoded.as_str()))
            })
        };
        match target {
            Some(n) => {
                if self.with_geo_smooth(it, None, |g, s| g.box_of(n).is_some() && { g.reveal(s, n, Align::Nearest, Align::Start); true })? {
                    return Ok(());
                }
                // An inline box that layout culled: its text rectangles, as `getBoundingClientRect` gives them. The page scrolls only.
                let r = crate::browser_rects::element_bounding(self, it, n)?;
                self.with_geo(it, |g, s| { s.y += r.y.round(); g.clamp(s); })
            }
            None if decoded.eq_ignore_ascii_case("top") => self.with_geo(it, |g, s| { (s.x, s.y) = (0.0, 0.0); g.clamp(s); }),
            None => Ok(()),
        }
    }

    fn root_element(&self) -> Option<NodeId> {
        let doc = self.doc.borrow();
        doc.children(doc.root()).find(|&n| matches!(doc.data(n), NodeData::Element { .. }))
    }

    /// The stored offset of `el`: the page for the root element, else the container's (zero for a box that is not one).
    fn offset_of(&self, el: NodeId) -> (f32, f32) {
        let st = self.scrolling.s.borrow();
        if Some(el) == self.root_element() { (st.scroll.x, st.scroll.y) } else { st.scroll.of(el) }
    }

    pub(crate) fn note_scroll_key(&self, k: ScrollKey) {
        self.scrolling.s.borrow_mut().key = Some(k);
    }

    /// Put the scroll key of an earlier call away (`None`), and say whether one is set (`Some(true)`).
    pub(crate) fn scroll_key_set(&self, clear: bool) -> bool {
        let mut st = self.scrolling.s.borrow_mut();
        if clear {
            st.key = None;
        }
        st.key.is_some()
    }
}

// ---------------------------------------------------------------------------------------------- script API

fn num<'s, E: Eng>(s: &mut Sc<'s, E>, v: Local<'s>) -> Res<'s, f32> {
    let n = s.to_number(v)?;
    Ok(if n.is_finite() { n as f32 } else { 0.0 })
}

/// The target of `scrollTo` and `scrollBy`: `(x, y)` or `{ left, top }`. A missing member is `cur`.
fn target_of<'s, E: Eng>(s: &mut Sc<'s, E>, a: Args<'s>, cur: (f32, f32), by: bool) -> Res<'s, (f32, f32)> {
    let base = if by { (0.0, 0.0) } else { cur };
    let (a0, a1) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    let pair = match a.len() {
        0 => base,
        1 if is_object::<E>(s, a0) => {
            let o = a0;
            let mut get = |name: &str, d0: f32| -> Res<'s, f32> {
                let v = s.get_str(o, name)?;
                if s.type_of(v) == Type::Undefined { Ok(d0) } else { num::<E>(s, v) }
            };
            (get("left", base.0)?, get("top", base.1)?)
        }
        1 => (num::<E>(s, a0)?, 0.0),
        _ => (num::<E>(s, a0)?, num::<E>(s, a1)?),
    };
    Ok(if by { (cur.0 + pair.0, cur.1 + pair.1) } else { pair })
}

/// The `behavior` of the options of a scroll call: smooth, instant, or `None` for what the CSS says.
fn behavior_of<'s, E: Eng>(s: &mut Sc<'s, E>, a: Args<'s>) -> Res<'s, Option<bool>> {
    let o = arg_s::<E>(s, a, 0);
    if !is_object::<E>(s, o) {
        return Ok(None);
    }
    let v = s.get_str(o, "behavior")?;
    Ok(match s.as_str(v).map(|t| t.to_string_lossy()).as_deref() {
        Some("smooth") => Some(true),
        Some("instant") => Some(false),
        _ => None,
    })
}

impl<E: Eng> Dom<E> {
    /// Scroll `el` (the root element is the page) to `to`. The caller has checked that `el` is in the document.
    /// `by`: it is a step, not a place. `smooth`: what the call says.
    fn scroll_apply(&self, it: &mut E::Vm, el: NodeId, to: (f32, f32), by: bool, smooth: Option<bool>) -> R<E, ()> {
        let root = Some(el) == self.root_element();
        self.with_geo_smooth(it, smooth, |g, s| {
            let m = if root { g.page_max() } else { g.max_of(el) };
            if !root && g.areas.get(el).is_none() {
                return;
            }
            let v = (round(to.0.clamp(0.0, m.0)), round(to.1.clamp(0.0, m.1)));
            let v = if root { g.snap(None, (s.x, s.y), v, by) } else { g.snap(Some(el), s.of(el), v, by) };
            if root {
                (s.x, s.y) = v;
            } else if v == (0.0, 0.0) {
                s.nodes.remove(&el);
            } else {
                s.nodes.insert(el, v);
            }
        })
    }

    /// Scroll `el` to the target of the arguments `a`, or by it when `by`.
    fn scroll_el<'s>(&self, s: &mut Sc<'s, E>, el: NodeId, a: Args<'s>, by: bool) -> Res<'s, ()> {
        let _caller = crate::force::tag("scrollTo/scrollBy");
        if !old::<E, _>(s, |it| self.in_document(it, el))? {
            return Ok(());
        }
        let to = target_of::<E>(s, a, self.offset_of(el), by)?;
        let how = behavior_of::<E>(s, a)?;
        old::<E, _>(s, |it| self.scroll_apply(it, el, to, by, how))
    }

    /// Scroll `el` to `to`, as `scrollTop` and `scrollLeft` do.
    fn scroll_pos<'s>(&self, s: &mut Sc<'s, E>, el: NodeId, to: (f32, f32)) -> Res<'s, ()> {
        let _caller = crate::force::tag("scrollTo/scrollBy");
        if !old::<E, _>(s, |it| self.in_document(it, el))? {
            return Ok(());
        }
        old::<E, _>(s, |it| self.scroll_apply(it, el, to, false, None))
    }
}

fn el_scroll_to<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.el_s(s, this)?;
    d.scroll_el(s, el, a, false)?;
    Ok(s.undefined())
}

fn el_scroll_by<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.el_s(s, this)?;
    d.scroll_el(s, el, a, true)?;
    Ok(s.undefined())
}

fn win_scroll_to<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    if let Some(r) = d.root_element() {
        d.scroll_el(s, r, a, false)?;
    }
    Ok(s.undefined())
}

fn win_scroll_by<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    if let Some(r) = d.root_element() {
        d.scroll_el(s, r, a, true)?;
    }
    Ok(s.undefined())
}

fn get_top<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.el_s(s, this)?;
    Ok(s.number(d.offset_of(el).1 as f64))
}

fn get_left<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.el_s(s, this)?;
    Ok(s.number(d.offset_of(el).0 as f64))
}

fn set_top<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.el_s(s, this)?;
    let a0 = arg_s::<E>(s, a, 0);
    let v = num::<E>(s, a0)?;
    let x = d.offset_of(el).0;
    d.scroll_pos(s, el, (x, v))?;
    Ok(s.undefined())
}

fn set_left<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.el_s(s, this)?;
    let a0 = arg_s::<E>(s, a, 0);
    let v = num::<E>(s, a0)?;
    let y = d.offset_of(el).1;
    d.scroll_pos(s, el, (v, y))?;
    Ok(s.undefined())
}

/// `scrollWidth`, `scrollHeight`, `clientWidth`, `clientHeight`, `clientTop`, `clientLeft` of `el`, in whole pixels.
fn sizes<E: Eng>(d: &Dom<E>, it: &mut E::Vm, el: NodeId) -> R<E, [f32; 6]> {
        let _caller = crate::force::tag("scroll/client sizes");
    if !d.in_document(it, el)? {
        return Ok([0.0; 6]);
    }
    let root = Some(el) == d.root_element();
    // A textarea has no box for its text (the window draws the value, `page.rs`): its scroll height comes from the wrapped lines of the value, which replaces the text children once a script or the user sets it.
    let area = if crate::browser_selection::text_control(&d.doc.borrow(), el) == Some(true) { d.input_value_of(el) } else { None };
    d.with_geo(it, |g, _| {
        if root {
            let v = g.view();
            return [round(g.areas.page.0.max(v.0)), round(g.areas.page.1.max(v.1)), round(v.0), round(v.1), 0.0, 0.0];
        }
        let Some(b) = border_box(g.layout, el) else { return [0.0; 6] };
        let style = g.styles.style(el);
        let px = |p| style.map_or(0.0, |s| s.px(p).max(0.0));
        let (l, t) = (px(Property::BorderLeftWidth), px(Property::BorderTopWidth));
        let (r, bt) = (px(Property::BorderRightWidth), px(Property::BorderBottomWidth));
        let mut out = match g.areas.get(el) {
            Some(a) => {
                let c = a.client();
                [round(a.content.0), round(a.content.1), round(c.0), round(c.1), round(t), round(l)]
            }
            None => {
                let (w, h) = ((b.w - l - r).max(0.0), (b.h - t - bt).max(0.0));
                let far = g.layout.of(el).next().map_or((0.0, 0.0), |(i, _)| bare_layout::scroll::reach(g.doc, g.styles, g.layout, i));
                [round(w.max(far.0 - b.x - l)), round(h.max(far.1 - b.y - t)), round(w), round(h), round(t), round(l)]
            }
        };
        if let (Some(v), Some(st)) = (area.as_deref(), style) {
            let m = bare_layout::font::Metrics::of(st);
            let w = (out[2] - px(Property::PaddingLeft) - px(Property::PaddingRight)).max(0.0);
            let text = bare_layout::controls::wrap(v, w, &m).len() as f32 * m.line_height(st) + px(Property::PaddingTop) + px(Property::PaddingBottom);
            out[1] = out[3].max(round(text));
        }
        out
    })
}

macro_rules! size_get {
    ($name:ident, $i:expr) => {
        fn $name<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
            let el = d.el_s(s, this)?;
            let v = old::<E, _>(s, |it| sizes(d, it, el))?[$i];
            Ok(s.number(v as f64))
        }
    };
}
size_get!(scroll_width, 0);
size_get!(scroll_height, 1);
size_get!(client_width, 2);
size_get!(client_height, 3);
size_get!(client_top, 4);
size_get!(client_left, 5);

fn bounding_rect<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let _caller = crate::force::tag("getBoundingClientRect");
    let el = d.el_s(s, this)?;
    old_v::<E>(s, |it| {
        let r = if d.in_document(it, el)? { d.with_geo(it, |g, s| g.client_rect(s, el))? } else { None };
        // No box fragment: an inline box that layout culled (or no box at all, which is empty).
        let r = match r {
            Some(r) => r,
            None => crate::browser_rects::element_bounding(d, it, el)?,
        };
        crate::browser_geom::layout_rect(d, it, r)
    })
}

fn align_word<'s, E: Eng>(s: &mut Sc<'s, E>, o: Local<'s>, name: &str, default: Align) -> Align {
    let text = s.get_str(o, name).and_then(|v| s.to_string(v)).ok().and_then(|v| s.as_str(v).map(|t| t.to_string_lossy()));
    match text.as_deref() {
        Some("start") => Align::Start,
        Some("center") => Align::Center,
        Some("end") => Align::End,
        Some("nearest") => Align::Nearest,
        _ => default,
    }
}

fn scroll_into_view<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.el_s(s, this)?;
    let a0 = arg_s::<E>(s, a, 0);
    let (ay, ax) = if is_object::<E>(s, a0) {
        (align_word::<E>(s, a0, "block", Align::Start), align_word::<E>(s, a0, "inline", Align::Nearest))
    } else if s.as_bool(a0) == Some(false) {
        (Align::End, Align::Nearest)
    } else {
        (Align::Start, Align::Nearest)
    };
    let how = behavior_of::<E>(s, a)?;
    old::<E, _>(s, |it| if d.in_document(it, el)? { d.with_geo_smooth(it, how, |g, s| { g.reveal(s, el, ax, ay); }) } else { Ok(()) })?;
    Ok(s.undefined())
}

fn win_scroll_x<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = d.scrolling.s.borrow().scroll.x;
    Ok(s.number(v as f64))
}

fn win_scroll_y<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = d.scrolling.s.borrow().scroll.y;
    Ok(s.number(v as f64))
}

pub(crate) fn win_inner_width<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = d.plat.s.borrow().viewport.0;
    Ok(s.number(v as f64))
}

pub(crate) fn win_inner_height<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = d.plat.s.borrow().viewport.1;
    Ok(s.number(v as f64))
}

fn scrolling_element<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    d.wrap_opt_s(s, d.root_element())
}

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    let p = d.p();
    table!(rows1 = [
        Row::get(1, "scrollTop", get_top, Some(set_top)),
        Row::get(1, "scrollLeft", get_left, Some(set_left)),
    ]);
    let targets = [d.obj_local(s, p.element)];
    d.install_rows(s, &targets, &rows1::T::<E>::V)?;
    for (name, h) in [("scrollWidth", scroll_width as HS<E>), ("scrollHeight", scroll_height), ("clientWidth", client_width), ("clientHeight", client_height), ("clientTop", client_top), ("clientLeft", client_left)] {
        d.def_get_at(s, p.element, name, h, None)?;
    }
    table!(rows2 = [
        Row::method(1, "getBoundingClientRect", 0, bounding_rect),
        Row::method(1, "scrollTo", 2, el_scroll_to),
        Row::method(1, "scroll", 2, el_scroll_to),
        Row::method(1, "scrollBy", 2, el_scroll_by),
        Row::method(1, "scrollIntoView", 0, scroll_into_view),
        Row::get(2, "scrollingElement", scrolling_element, None),
    ]);
    let targets = [d.obj_local(s, p.element), d.obj_local(s, p.document)];
    d.install_rows(s, &targets, &rows2::T::<E>::V)?;
    let g = s.global();
    for name in ["scrollX", "pageXOffset"] {
        d.def_get_l(s, g, name, win_scroll_x, None)?;
    }
    for name in ["scrollY", "pageYOffset"] {
        d.def_get_l(s, g, name, win_scroll_y, None)?;
    }
    table!(rows3 = [
        Row::get(1, "innerWidth", win_inner_width, None),
        Row::get(1, "innerHeight", win_inner_height, None),
        Row::method(1, "scrollTo", 2, win_scroll_to),
        Row::method(1, "scroll", 2, win_scroll_to),
        Row::method(1, "scrollBy", 2, win_scroll_by),
    ]);
    let targets = [g];
    d.install_rows(s, &targets, &rows3::T::<E>::V)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------- driver API

impl<E: Eng> Dom<E> {
    /// The offsets of the page (`scrollX`, `scrollY`).
    pub(crate) fn page_offset(&self) -> (f64, f64) {
        let s = self.scrolling.s.borrow();
        (s.scroll.x as f64, s.scroll.y as f64)
    }
}

impl<E: Eng> Browser<E> {
    /// The offsets of the page and of the scroll containers.
    pub fn scroll(&self) -> Ref<'_, Scroll> {
        Ref::map(self.dom.scrolling.s.borrow(), |s| &s.scroll)
    }

    /// Replace the offsets (the caller clamped them). A target that moved gets a `scroll` event, see `flush_scroll`.
    pub fn set_scroll(&mut self, s: Scroll) {
        // The user takes over from a smooth scroll.
        self.dom.scrolling.s.borrow_mut().glide = None;
        self.dom.store_scroll(s);
    }

    /// The key that the last key default found as a scroll of the page, once.
    pub fn take_scroll_key(&mut self) -> Option<ScrollKey> {
        self.dom.scrolling.s.borrow_mut().key.take()
    }

    /// The page bars of the last layout.
    pub fn page_bars(&self) -> (bool, bool) {
        self.dom.scrolling.s.borrow().bars
    }

    /// Does a `scroll` event wait to be sent?
    pub fn scroll_pending(&self) -> bool {
        !self.dom.scrolling.s.borrow().pending.is_empty()
    }
}

// ------------------------------------------------------------------------------------------ arena reclaim (`browser_reclaim.rs`)

/// The nodes with a `scroll` event to send.
pub(crate) fn held<E: Eng>(d: &Dom<E>, out: &mut Vec<NodeId>) {
    out.extend(d.scrolling.s.borrow().pending.iter().flatten().copied());
}
