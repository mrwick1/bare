//! The CSS properties of scrolling: `scroll-margin`, `scroll-padding`, `scroll-snap-*` and `scroll-behavior`.
//!
//! - Snap. A scroll that ends in a container with a `scroll-snap-type` goes on to a snap position: the one that is nearest to its end, and for a
//!   wheel, a key or `scrollBy` the nearest one in its direction (else a small step could never leave a position). `proximity` snaps only within a
//!   third of the view. A box larger than the view lets the scroll stop anywhere in it. The boxes are found when a scroll ends, in one pass over
//!   the fragments, and only for a container that asks for it.
//! - Smooth. A window moves the offsets over some frames (`glide_step`); a page with no window is at the end at once, so a driver does not wait.
//!
//! Gaps: a new layout does not snap again; `block` is always the vertical axis; no `scrollend` event.

use super::*;
use bare_css::cascade::ComputedStyle;
use bare_css::grid::Grid;
use bare_css::rare::{Atom, groups};
use bare_css::values::Length;
use bare_layout::fragment::Kind;

/// A smooth scroll that runs.
pub(super) struct Glide {
    from: Scroll,
    to: Scroll,
    start: f64,
    ms: f64,
}

/// A place where a scroll can end, on one axis.
struct Stop {
    at: f32,
    always: bool,
}

/// The four lengths of `p` (top, right, bottom, left). A percent is of `size`, and a word is 0.
fn sides(styles: &Styles, style: &ComputedStyle, p: [Property; 4], size: (f32, f32)) -> [f32; 4] {
    if !style.has(groups::SCROLL) {
        return [0.0; 4];
    }
    let mut i = 0;
    p.map(|p| {
        let base = if i % 2 == 0 { size.1 } else { size.0 };
        i += 1;
        match style.picture(p) {
            Cv::Length(Length::Px(x)) => x,
            Cv::Length(Length::Percent(x)) => base * x / 100.0,
            Cv::Length(Length::Calc(c)) => {
                let (px, percent) = styles.calc(c);
                px + base * percent / 100.0
            }
            _ => 0.0,
        }
    })
}

/// The words of a value.
fn words<'a>(styles: &'a Styles, v: Cv) -> Vec<&'a str> {
    match v {
        Cv::Keyword(k) => vec![k.name()],
        Cv::Grid(i) => match styles.grid(i) {
            Grid::Rare(l) => l.0.iter().filter_map(|a| if let Atom::Word(w) = a { Some(&**w) } else { None }).collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// Where a scroll from `cur` to `to` ends. `len`: the length of the view, `directed`: the scroll has a direction, not a target.
fn pick(stops: &[Stop], free: &[(f32, f32)], cur: f32, to: f32, len: f32, strict: bool, directed: bool) -> f32 {
    if free.iter().any(|r| (r.0..=r.1).contains(&to)) {
        return to;
    }
    let ahead = |s: &&Stop| directed && (s.at - cur) * (to - cur) > 0.0;
    let near = |a: &&Stop, b: &&Stop| (a.at - to).abs().total_cmp(&(b.at - to).abs());
    // It may not pass over a box that says so.
    let first = stops.iter().filter(ahead).filter(|s| s.always && (s.at - cur).abs() < (to - cur).abs()).min_by(|a, b| (a.at - cur).abs().total_cmp(&(b.at - cur).abs()));
    if let Some(s) = first {
        return s.at;
    }
    match stops.iter().filter(ahead).min_by(near).or_else(|| stops.iter().min_by(near)) {
        Some(s) if strict || (s.at - to).abs() <= len / 3.0 => s.at,
        _ => to,
    }
}

impl Geo<'_> {
    /// The `scroll-margin` of `n` around its box: top, right, bottom, left.
    pub(super) fn margins(&self, n: NodeId) -> [f32; 4] {
        use Property::*;
        self.styles.style(n).map_or([0.0; 4], |s| sides(self.styles, s, [ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft], (0.0, 0.0)))
    }

    /// The style that says how a container scrolls: the one of the root element for the page (`None`).
    fn scroller(&self, n: Option<NodeId>) -> Option<&ComputedStyle> {
        let n = n.or_else(|| self.doc.children(self.doc.root()).find(|&n| matches!(self.doc.data(n), NodeData::Element { .. })))?;
        self.styles.style(n).filter(|s| s.has(groups::SCROLL))
    }

    /// The `scroll-padding` of a container with a view of `size`.
    pub(super) fn paddings(&self, n: Option<NodeId>, size: (f32, f32)) -> [f32; 4] {
        use Property::*;
        self.scroller(n).map_or([0.0; 4], |s| sides(self.styles, s, [ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft], size))
    }

    fn smooth(&self, n: Option<NodeId>) -> bool {
        self.scroller(n).is_some_and(|s| s.picture(Property::ScrollBehavior) == Cv::Keyword(Keyword::Smooth))
    }

    /// Where the scroll of a container (`None`: the page) from `cur` to `to` ends.
    pub(super) fn snap(&self, n: Option<NodeId>, cur: (f32, f32), to: (f32, f32), directed: bool) -> (f32, f32) {
        let Some(style) = self.scroller(n) else { return to };
        let kind = words(self.styles, style.picture(Property::ScrollSnapType));
        let axis = |own: &str, name: &str| kind.first().is_some_and(|k| *k == own || *k == name || *k == "both");
        let on = (axis("x", "inline"), axis("y", "block"));
        if !(on.0 || on.1) {
            return to;
        }
        let strict = kind.get(1) == Some(&"mandatory");
        let (origin, view, max) = match n {
            Some(n) => match self.areas.get(n) {
                Some(a) => ((a.pad.x, a.pad.y), a.client(), self.max_of(n)),
                None => return to,
            },
            None => ((0.0, 0.0), self.view(), self.page_max()),
        };
        let pad = self.paddings(n, view);
        let (mut xs, mut ys): ((Vec<Stop>, Vec<(f32, f32)>), (Vec<Stop>, Vec<(f32, f32)>)) = Default::default();
        for f in self.layout.fragments.iter().filter(|f| f.kind == Kind::Box) {
            let Some(s) = self.styles.style(f.node).filter(|s| s.has(groups::SCROLL)) else { continue };
            let how = words(self.styles, s.picture(Property::ScrollSnapAlign));
            if how.is_empty() || how.iter().all(|w| *w == "none") || self.holder(f.node) != Some(n) {
                continue;
            }
            let always = s.picture(Property::ScrollSnapStop) == Cv::Keyword(Keyword::Always);
            let (r, m) = (self.turned(f.node, f.rect), self.margins(f.node));
            let mut add = |out: &mut (Vec<Stop>, Vec<(f32, f32)>), how: &str, start: f32, len: f32, view: f32, before: f32, max: f32| {
                let at = match how {
                    "start" => start - before,
                    "end" => start + len - view - before,
                    "center" => start + len / 2.0 - view / 2.0 - before,
                    _ => return,
                };
                out.0.push(Stop { at: round(at.clamp(0.0, max)), always });
                if len > view {
                    let (a, b) = (start - before, start + len - view - before);
                    out.1.push((a, b));
                    // From outside of it, a scroll stops at the edge that is nearer.
                    out.0.extend([a, b].map(|e| Stop { at: round(e.clamp(0.0, max)), always: false }));
                }
            };
            if on.0 {
                add(&mut xs, how[how.len() - 1], r.x - m[3] - origin.0, r.w + m[1] + m[3], view.0 - pad[1] - pad[3], pad[3], max.0);
            }
            if on.1 {
                add(&mut ys, how[0], r.y - m[0] - origin.1, r.h + m[0] + m[2], view.1 - pad[0] - pad[2], pad[0], max.1);
            }
        }
        // An axis that a directed scroll does not move stays.
        let one = |s: &(Vec<Stop>, Vec<(f32, f32)>), cur: f32, to: f32, len: f32| if directed && cur == to { to } else { pick(&s.0, &s.1, cur, to, len, strict, directed) };
        (one(&xs, cur.0, to.0, view.0), one(&ys, cur.1, to.1, view.1))
    }

    /// The container that moves `n`: `Some(None)` is the page, `None` is nothing (a fixed box).
    fn holder(&self, n: NodeId) -> Option<Option<NodeId>> {
        let mut cur = Some(n);
        while let Some(a) = cur {
            if a != n && self.areas.get(a).is_some() {
                return Some(Some(a));
            }
            if keyword(self.styles, a, Property::Position) == Keyword::Fixed {
                return None;
            }
            cur = self.doc.parent(a);
        }
        Some(None)
    }
}

impl<E: Eng> Dom<E> {
    /// `with_geo` for a scroll of a script. `smooth`: what the `behavior` of the call says, else each container's `scroll-behavior`.
    pub(super) fn with_geo_smooth<T>(&self, it: &mut E::Vm, smooth: Option<bool>, f: impl FnOnce(&Geo, &mut Scroll) -> T) -> R<E, T> {
        let (window, now) = (self.scrolling.s.borrow().window, self.now_ms());
        let (out, glide) = self.with_geo(it, |g, s| {
            let from = s.clone();
            let out = f(g, s);
            if !window || *s == from {
                return (out, None);
            }
            // The smooth ones wait at their old place, the others are there now.
            let to = s.clone();
            let mut far = 0f32;
            if smooth.unwrap_or_else(|| g.smooth(None)) {
                far = far.max((to.x - from.x).abs()).max((to.y - from.y).abs());
                (s.x, s.y) = (from.x, from.y);
            }
            for &n in from.nodes.keys().chain(to.nodes.keys()) {
                let (a, b) = (from.of(n), to.of(n));
                if a != b && smooth.unwrap_or_else(|| g.smooth(Some(n))) {
                    far = far.max((b.0 - a.0).abs()).max((b.1 - a.1).abs());
                    s.nodes.insert(n, a);
                }
            }
            let start = s.clone();
            (out, (far > 0.0).then(|| Glide { from: start, to, start: now, ms: f64::from(150.0 + far.sqrt() * 10.0).min(700.0) }))
        })?;
        self.scrolling.s.borrow_mut().glide = glide;
        Ok(out)
    }

    /// Move a smooth scroll to where it is now. `true` when it moved. `window`: does a window show the page?
    pub(crate) fn glide_step(&self, window: bool) -> bool {
        let (new, done) = {
            let mut st = self.scrolling.s.borrow_mut();
            st.window = window;
            let Some(g) = &st.glide else { return false };
            let p = ((self.now_ms() - g.start) / g.ms).clamp(0.0, 1.0) as f32;
            let e = p * p * (3.0 - 2.0 * p);
            let mut new = st.scroll.clone();
            let between = |a: f32, b: f32| round(a + (b - a) * e);
            if (g.from.x, g.from.y) != (g.to.x, g.to.y) {
                (new.x, new.y) = (between(g.from.x, g.to.x), between(g.from.y, g.to.y));
            }
            for &n in g.from.nodes.keys().chain(g.to.nodes.keys()) {
                let (a, b) = (g.from.of(n), g.to.of(n));
                if a != b {
                    new.nodes.insert(n, (between(a.0, b.0), between(a.1, b.1)));
                }
            }
            (new, p >= 1.0)
        };
        self.store_scroll(new);
        if done {
            self.scrolling.s.borrow_mut().glide = None;
        }
        true
    }
}
