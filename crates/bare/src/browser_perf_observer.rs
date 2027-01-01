//! `PerformanceObserver` (Performance Timeline) with the `layout-shift` (Layout Instability) and `largest-contentful-paint` entries.
//!
//! Cause: an agent could not measure the layout shift of a page (a skeleton that its content pushes down): `supportedEntryTypes` was empty
//! and an observer never got an entry.
//!
//! - The interfaces are JavaScript (`shims/perfobserver.js`): the observers, the entry lists, the entries, the buffers of `buffered: true`
//!   and the delivery in a later task. The globals are lazy (`browser_lazy.rs`): the first read runs the source. This file tracks the page.
//! - Cost: nothing for a page that does not observe. Tracking starts at the first `observe` of one of the two types, or when the document
//!   starts with the session option `vitals` (`Emulation::vitals`), so that `buffered: true` gives the shifts of the load. Then a rendering
//!   step (`browser_frame.rs`) is queued when the tree, its text, the viewport, a sheet or a scroll offset changed, and it runs one cascade
//!   and one layout (`Dom::with_geo`).
//! - `layout-shift`: a box that paints (a background, a border, a picture, a replaced element, or a block that holds text: Chrome counts
//!   text with its block) or that holds one that paints, of the last step whose start point (top left corner, in page coordinates: a scroll or a transform is no shift)
//!   moved 3px or more on an axis (Chrome's threshold) and that shows in the window before or after is unstable. The impact
//!   region is the union of the parts in the window of the old and the new rectangles of the unstable nodes (the old one at the scroll
//!   offsets of now). Score = area of the region / area of the window x the largest move / the larger side of the window. A step with a
//!   score above 0 gives one entry. `sources`: the 5 nodes with the largest rectangles; a node whose rectangles are inside those of a
//!   larger one is left out (Chrome gives the wrapper, not the box in it). `hadRecentInput`: a press or a key less than 500 ms
//!   before (`Dom::vitals_input`).
//! - `largest-contentful-paint`: in each step until the first press or key, an `img` with a picture (its part in the window, scaled down when
//!   the picture is shown larger than its size) or a block with text (the box of its text runs in the window; inline elements count with
//!   their block) that shows for the first time is a candidate. A candidate larger than the last entry gives an entry. `renderTime` is the
//!   time of the step; for an image `loadTime` is the same. `size` is in whole pixels, as in Chrome.
//! - Deviations: clips of `overflow` boxes are not applied, background images and videos are not candidates, and an element counts with
//!   the size of the first step where it shows. Not compared with Chrome for every case.
//! - Bound: the region of one step charges steps for the work (`union_area` is quadratic in the unstable rectangles).

use crate::browser::*;
use crate::browser_scoped::*;
use crate::eng::{Eng, Ops, Val};
use bare_css::values::{Keyword, Property, Value as Cv};
use bare_html::dom::{NodeData, NodeId};
use bare_js_api::{Args, HostFn, Local, Persistent};
use bare_layout::fragment::{Kind, Rect};
use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;

/// The globals that the source defines, in this order.
const NAMES: [&str; 5] = ["PerformanceObserver", "PerformanceObserverEntryList", "LayoutShift", "LayoutShiftAttribution", "LargestContentfulPaint"];
/// Chrome ignores a move under 3px on both axes.
const MOVE: f32 = 3.0;
const SOURCES: usize = 5;
/// A shift this long after input has `hadRecentInput`.
const RECENT_MS: f64 = 500.0;

/// What a step looks at: tree, text, viewport, sheets, scroll offsets.
type Key = (u64, u64, (u32, u32), u64, u64);
/// (left, top, right, bottom).
type Box4 = (f32, f32, f32, f32);

#[derive(Default)]
struct State {
    /// Tracking was asked for by `observe`.
    on: bool,
    pending: bool,
    last_key: Option<Key>,
    /// The page rectangles of the last step, and the memory of the one before.
    prev: Rects,
    spare: Rects,
    last_input: Option<f64>,
    lcp_done: bool,
    lcp_size: f32,
    lcp_seen: HashSet<NodeId, std::hash::BuildHasherDefault<IdHash>>,
}

pub(crate) struct Vitals<E: Eng> {
    st: OnceCell<RefCell<State>>,
    /// The constructors (`NAMES`) and `push` of the source, once it ran. The constructors are also in `fixed`.
    made: RefCell<Option<([E::Obj; 5], Persistent)>>,
}

impl<E: Eng> Default for Vitals<E> {
    fn default() -> Self {
        Vitals { st: OnceCell::new(), made: RefCell::new(None) }
    }
}

fn state<E: Eng>(d: &Dom<E>) -> &RefCell<State> {
    d.vitals.st.get_or_init(Default::default)
}

/// `host(type)` of the source: the page observes `type`.
fn host<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let mut st = state(d).borrow_mut();
    if !st.on {
        st.on = true;
        st.last_key = None;
    }
    Ok(s.undefined())
}

#[cold]
#[inline(never)]
fn ensure<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, ()> {
    if d.vitals.made.borrow().is_some() {
        return Ok(());
    }
    // Not `js_str`: the source is part of the host, not script data, and it is not charged.
    let src = it.h_intern(include_str!("shims/perfobserver.js"))?;
    let install = it.eval_global_o(E::str_raw(src))?;
    let f = d.add_fn_s_obj(it, host, "host", 1, HostFn::Method)?;
    let push = it.call_o(install, E::undef(), &[E::obj_raw(f)])?;
    let g = E::obj_raw(it.global_object());
    let mut ctors = Vec::with_capacity(NAMES.len());
    for name in NAMES {
        let k = d.key(it, name)?;
        match E::kind(it.get_value(g, k)?) {
            Val::Object(o) => ctors.push(o),
            _ => unreachable!("the source defines {name}"),
        }
    }
    let ctors: [E::Obj; 5] = ctors.try_into().ok().expect("five");
    d.fixed.borrow_mut().extend(ctors);
    let push = it.persist_value(push);
    *d.vitals.made.borrow_mut() = Some((ctors, push));
    Ok(())
}

fn pick<E: Eng>(d: &Dom<E>, i: usize) -> E::Obj {
    d.vitals.made.borrow().as_ref().expect("made").0[i]
}

crate::browser_lazy::lazy_global!(lazy_observer, "PerformanceObserver", ensure, |d| pick(d, 0));
crate::browser_lazy::lazy_global!(lazy_list, "PerformanceObserverEntryList", ensure, |d| pick(d, 1));
crate::browser_lazy::lazy_global!(lazy_shift, "LayoutShift", ensure, |d| pick(d, 2));
crate::browser_lazy::lazy_global!(lazy_attribution, "LayoutShiftAttribution", ensure, |d| pick(d, 3));
crate::browser_lazy::lazy_global!(lazy_lcp, "LargestContentfulPaint", ensure, |d| pick(d, 4));

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    table!(lazy = [
        Row::both(1, "PerformanceObserver", lazy_observer),
        Row::both(1, "PerformanceObserverEntryList", lazy_list),
        Row::both(1, "LayoutShift", lazy_shift),
        Row::both(1, "LayoutShiftAttribution", lazy_attribution),
        Row::both(1, "LargestContentfulPaint", lazy_lcp),
    ]);
    let g = s.global();
    d.install_rows(s, &[g], &lazy::T::<E>::V)
}

// ---------------------------------------------------------------------------------------------- geometry

fn of_rect(r: Rect) -> Box4 {
    (r.x, r.y, r.x + r.w, r.y + r.h)
}

/// The overlap of two rectangles, `None` when it has no area.
fn meet(a: Box4, b: Box4) -> Option<Box4> {
    let r = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (r.0 < r.2 && r.1 < r.3).then_some(r)
}

fn area(b: Box4) -> f32 {
    (b.2 - b.0) * (b.3 - b.1)
}

/// The area of `b` snapped to whole pixels, as Chrome gives the size of a contentful paint.
fn snapped(b: Box4) -> f32 {
    (b.2.round() - b.0.round()) * (b.3.round() - b.1.round())
}

/// The area of the union of `rects`: a sweep over the x edges, and the merged y spans of each strip.
fn union_area(rects: &[Box4]) -> f32 {
    let mut xs: Vec<f32> = rects.iter().flat_map(|r| [r.0, r.2]).collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup();
    let mut total = 0.0;
    let mut spans = Vec::new();
    for w in xs.windows(2) {
        spans.clear();
        spans.extend(rects.iter().filter(|r| r.0 <= w[0] && r.2 >= w[1]).map(|r| (r.1, r.3)));
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut len, mut end) = (0.0, f32::NEG_INFINITY);
        for &(a, b) in &spans {
            if b > end {
                len += b - a.max(end);
                end = b;
            }
        }
        total += len * (w[1] - w[0]);
    }
    total
}

/// The block that holds the text node `n`: the nearest element above it that is not inline.
fn block_of(g: &crate::browser_scroll::Geo, n: NodeId) -> Option<NodeId> {
    let mut b = g.doc.parent(n);
    while let Some(p) = b.filter(|&p| g.styles.style(p).is_some_and(|s| s.get(Property::Display) == Cv::Keyword(Keyword::Inline))) {
        b = g.doc.parent(p);
    }
    b.filter(|&b| matches!(g.doc.data(b), NodeData::Element { .. }))
}

/// Does the box of `n` draw something of its own: a background, a border, a picture, or the content of a replaced element?
fn paints(g: &crate::browser_scroll::Geo, n: NodeId) -> bool {
    if matches!(g.doc.element_name(n), "img" | "svg" | "canvas" | "video" | "iframe" | "input" | "textarea" | "select" | "button" | "embed" | "object") {
        return true;
    }
    let Some(s) = g.styles.style(n) else { return false };
    const SIDES: [(Property, Property); 4] = [
        (Property::BorderTopWidth, Property::BorderTopStyle),
        (Property::BorderRightWidth, Property::BorderRightStyle),
        (Property::BorderBottomWidth, Property::BorderBottomStyle),
        (Property::BorderLeftWidth, Property::BorderLeftStyle),
    ];
    s.color(Property::BackgroundColor).a != 0
        || s.picture_set() != 0
        || SIDES.iter().any(|&(w, st)| s.px(w) > 0.0 && !matches!(s.get(st), Cv::Keyword(Keyword::None | Keyword::Hidden)))
}

/// What one step found.
#[derive(Default)]
struct Found {
    /// Score, then (node, old, new) of the sources.
    shift: Option<(f64, Vec<(NodeId, Box4, Box4)>)>,
    /// (size, element) of the new candidates, in tree order.
    lcp: Vec<(f32, NodeId)>,
}

/// A rectangle for each node, in the order of the first `add`.
#[derive(Default)]
struct Rects {
    list: Vec<(NodeId, Rect)>,
    /// The place in `list`, by the index of the node. A place of an older step stays: it counts only when `list` has the node there.
    at: Vec<u32>,
}

impl Rects {
    fn place(&self, n: NodeId) -> Option<usize> {
        let i = *self.at.get(n.index())? as usize;
        self.list.get(i).is_some_and(|e| e.0 == n).then_some(i)
    }

    fn get(&self, n: NodeId) -> Option<Rect> {
        self.place(n).map(|i| self.list[i].1)
    }

    /// The rectangle of `n` grows to hold `r` too.
    fn add(&mut self, n: NodeId, r: Rect) {
        if let Some(i) = self.place(n) {
            let u = &mut self.list[i].1;
            let (x1, y1) = ((u.x + u.w).max(r.x + r.w), (u.y + u.h).max(r.y + r.h));
            (u.x, u.y) = (u.x.min(r.x), u.y.min(r.y));
            (u.w, u.h) = (x1 - u.x, y1 - u.y);
            return;
        }
        if self.at.len() <= n.index() {
            self.at.resize(n.index() + 1, 0);
        }
        self.at[n.index()] = self.list.len() as u32;
        self.list.push((n, r));
    }
}

/// The nodes that paint: a box with a background, a border or a picture, a replaced element, and the block of a text run (Chrome gives the
/// shift of text to the box of its block). A box also counts when something inside it paints (Chrome tracks a box whose visual overflow is
/// not empty).
fn painting(g: &crate::browser_scroll::Geo) -> Vec<bool> {
    let mut out = vec![false; g.doc.len()];
    for f in &g.layout.fragments {
        let mut up = match f.kind {
            Kind::Box if !out[f.node.index()] && paints(g, f.node) => Some(f.node),
            Kind::Text { .. } => block_of(g, f.node),
            _ => None,
        };
        while let Some(a) = up.filter(|a| !out[a.index()] && matches!(g.doc.data(*a), NodeData::Element { .. })) {
            out[a.index()] = true;
            up = g.doc.parent(a);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------- frames

impl<E: Eng> Dom<E> {
    fn vitals_on(&self) -> bool {
        self.vitals.st.get().is_some_and(|s| s.borrow().on) || self.emu.borrow().as_ref().is_some_and(|e| e.vitals)
    }

    fn vitals_key(&self) -> Key {
        let doc = self.doc.borrow();
        let vp = self.plat.s.borrow().viewport;
        (doc.revision(), doc.text_revision(), (vp.0.to_bits(), vp.1.to_bits()), self.computed.sheet_gen.get(), self.scroll_epoch())
    }

    /// Should the scheduler queue a rendering step now? Marks one as pending when it says yes. A page that does not track pays one `get`
    /// and one borrow.
    pub(crate) fn vitals_wants_frame(&self) -> bool {
        if !self.vitals_on() {
            return false;
        }
        let key = self.vitals_key();
        let mut s = state(self).borrow_mut();
        if s.pending || s.last_key == Some(key) {
            return false;
        }
        s.pending = true;
        true
    }

    /// A press or a key of the user: later shifts have recent input for 500 ms, and no new contentful paint is reported.
    pub(crate) fn vitals_input(&self) {
        if let Some(st) = self.vitals.st.get() {
            let mut s = st.borrow_mut();
            s.last_input = Some(self.now_ms());
            s.lcp_done = true;
        }
    }

    /// One step: compare every box with the last step, find the new candidates, and give the entries to the source.
    pub(crate) fn vitals_frame(&self, it: &mut E::Vm) -> R<E, ()> {
        if !self.vitals_on() {
            return Ok(());
        }
        let _caller = crate::force::tag("PerformanceObserver");
        let st = state(self);
        let (prev, mut rects, lcp_done) = {
            let mut s = st.borrow_mut();
            s.pending = false;
            (std::mem::take(&mut s.prev), std::mem::take(&mut s.spare), s.lcp_done)
        };
        let (found, work) = self.with_geo(it, |g, sc| {
            let v = g.view();
            let win = (0.0, 0.0, v.0, v.1);
            rects.list.clear();
            for f in g.layout.fragments.iter().filter(|f| matches!(f.kind, Kind::Box | Kind::Text { .. })) {
                rects.add(f.node, f.rect);
            }
            let client = |n: NodeId, r: Rect| {
                let (dx, dy) = g.shift(sc, n);
                (r.x + dx, r.y + dy, r.x + r.w + dx, r.y + r.h + dy)
            };
            let mut found = Found::default();
            // Layout shift.
            let (mut region, mut moved, mut far) = (Vec::new(), Vec::new(), 0.0f32);
            // Most steps move nothing, so what paints is looked for at the first move.
            let mut shown = None;
            for &(n, new) in &rects.list {
                let Some(old) = prev.get(n) else { continue };
                let (dx, dy) = ((new.x - old.x).abs(), (new.y - old.y).abs());
                if dx < MOVE && dy < MOVE || !shown.get_or_insert_with(|| painting(g))[n.index()] {
                    continue;
                }
                let (a, b) = (meet(client(n, old), win), meet(client(n, new), win));
                if a.is_none() && b.is_none() {
                    continue;
                }
                far = far.max(dx.max(dy));
                region.extend(a.into_iter().chain(b));
                moved.push((n, a.unwrap_or_default(), b.unwrap_or_default()));
            }
            let work = (region.len() * region.len()) as u64 / 64;
            let wa = area(win);
            if !region.is_empty() && wa > 0.0 {
                let impact = (union_area(&region) / wa).min(1.0);
                let distance = (far / v.0.max(v.1)).min(1.0);
                let score = impact as f64 * distance as f64;
                if score > 0.0 {
                    // The largest first; a source inside a kept one (old and new rectangles) is part of it, as in Chrome.
                    moved.sort_by(|x, y| (area(y.1) + area(y.2)).total_cmp(&(area(x.1) + area(x.2))));
                    let inside = |a: Box4, b: Box4| a.0 >= b.0 && a.1 >= b.1 && a.2 <= b.2 && a.3 <= b.3;
                    let mut kept: Vec<(NodeId, Box4, Box4)> = Vec::new();
                    for m in moved {
                        if kept.len() < SOURCES && !kept.iter().any(|k| inside(m.1, k.1) && inside(m.2, k.2)) {
                            kept.push(m);
                        }
                    }
                    let moved = kept;
                    found.shift = Some((score, moved));
                }
            }
            // Largest contentful paint.
            if !lcp_done {
                // An element is a candidate once, so one that showed before needs no rectangle.
                let seen = &st.borrow().lcp_seen;
                let mut text = Rects::default();
                // A text moves like the next one of the same parent.
                let mut moves: Option<(Option<NodeId>, (f32, f32))> = None;
                for &(n, r) in &rects.list {
                    match g.doc.data(n) {
                        NodeData::Text(_) => {
                            if let Some(b) = block_of(g, n).filter(|b| !seen.contains(b)) {
                                let p = g.doc.parent(n);
                                let (dx, dy) = match moves {
                                    Some((q, d)) if q == p => d,
                                    _ => g.shift(sc, n),
                                };
                                moves = Some((p, (dx, dy)));
                                text.add(b, Rect { x: r.x + dx, y: r.y + dy, ..r });
                            }
                        }
                        NodeData::Element { .. } if g.doc.element_name(n) == "img" && !seen.contains(&n) => {
                            if let Some(i) = g.doc.image(n)
                                && let Some(m) = meet(client(n, r), win)
                            {
                                let shown = r.w * r.h;
                                let natural = (i.0 as f32) * (i.1 as f32);
                                let scale = if shown > natural && shown > 0.0 { natural / shown } else { 1.0 };
                                found.lcp.push(((snapped(m) * scale).round(), n));
                            }
                        }
                        _ => {}
                    }
                }
                for (b, r) in text.list {
                    if let Some(m) = meet(of_rect(r), win) {
                        found.lcp.push((snapped(m), b));
                    }
                }
            }
            (found, work)
        })?;
        it.charge_o(rects.list.len() as u64 / 16 + work)?;
        let now = self.now_ms();
        let mut push = Vec::new();
        {
            let mut s = st.borrow_mut();
            s.prev = rects;
            s.spare = prev;
            s.last_key = Some(self.vitals_key());
            if let Some((score, sources)) = found.shift {
                let recent = s.last_input.is_some_and(|t| now - t < RECENT_MS);
                push.push((0u8, score, recent, s.last_input.unwrap_or(0.0), sources));
            }
            for (size, n) in found.lcp {
                if size > 0.0 && s.lcp_seen.insert(n) && size > s.lcp_size {
                    s.lcp_size = size;
                    push.push((1, size as f64, false, 0.0, vec![(n, Default::default(), Default::default())]));
                }
            }
        }
        if push.is_empty() {
            return Ok(());
        }
        ensure(self, it)?;
        let f = it.persistent_value(&self.vitals.made.borrow().as_ref().expect("made").1);
        for (kind, value, recent, input, nodes) in push {
            it.charge_o(1)?;
            let args = if kind == 0 {
                let mut flat = Vec::with_capacity(nodes.len() * 9);
                for (n, a, b) in nodes {
                    flat.push(self.wrap(it, n)?);
                    for x in [a.0, a.1, a.2 - a.0, a.3 - a.1, b.0, b.1, b.2 - b.0, b.3 - b.1] {
                        flat.push(E::num(x as f64));
                    }
                }
                let list = it.array_from(&flat)?;
                vec![E::num(0.0), E::num(now), E::num(value), E::bool_raw(recent), E::num(input), list]
            } else {
                vec![E::num(1.0), E::num(now), E::num(value), self.wrap(it, nodes[0].0)?]
            };
            it.call_o(f, E::undef(), &args)?;
        }
        Ok(())
    }
}
