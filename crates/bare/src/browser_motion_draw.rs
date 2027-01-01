//! What a transition or an animation shows at a moment (`browser_motion.rs` times them).
//!
//! - The values between two ends are found on their computed text (`bare_css::mix`), and the text goes into the document as declarations that
//!   come after the `style` attribute (`Document::set_animated`). The cascade then does the rest: inheritance, `em`, layout and paint see a
//!   normal style. A transition is `!important`, so it wins over all; an animation loses to an `!important` rule. Both as the standard says.
//! - Nothing runs by itself: a value is found when something looks at the page (a read of a style or of a box, a frame of a window, a picture),
//!   at most once in `FRAME_MS`. A page with no window pays nothing for a spinner that nobody looks at. A new value moves only
//!   `Document::style_revision`: the lists, the sheets and the observers of the page do not run for it. The observers look at the end.
//! - A change of the document takes the declarations away first, so that the cascade that starts and ends transitions sees the values of the page.
//!
//! Gaps: no pseudo-element; the value under an animation is the one at its start; `accumulate` is `add`.

use super::{Kind, Live, State, has_motion};
use crate::browser::*;
use crate::browser_computed::Snap;
use crate::eng::Eng;
use bare_css::cascade::{ComputedStyle, Styles};
use bare_css::grid::Grid;
use bare_css::mix::{Ease, mix};
use bare_css::motion::INFINITE;
use bare_css::parser::parse_declarations;
use bare_css::transform::{Func, list_text};
use bare_css::values::{Length, Property, Value as Cv};
use bare_html::dom::{DAMAGE_STYLE, Mark, NodeId};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

/// The time between two looks.
const FRAME_MS: f64 = 16.0;

/// The values of one property in time: the place (0 to 1), the text, and the timing function up to the next one.
pub(super) struct Track {
    pub name: String,
    pub points: Vec<(f64, String, Ease)>,
    /// The first and the last one are the value of the element: no step gives them.
    pub implied: [bool; 2],
}

/// `animation-direction`.
#[derive(Clone, Copy, Default)]
pub(super) struct Way {
    /// The first iteration runs backwards.
    pub reverse: bool,
    /// Each iteration runs the other way than the one before it.
    pub alternate: bool,
}

/// `animation-fill-mode`: before the start and after the end.
#[derive(Clone, Copy, Default)]
pub(super) struct Fill {
    pub before: bool,
    pub after: bool,
}

/// The computed text of `p` in `style`. `None` when it has none.
pub(super) fn text_of(styles: &Rc<Styles>, style: &ComputedStyle, p: Property) -> Option<String> {
    if !matches!(p, Property::TranslateX | Property::TranslateY) {
        return Snap { styles: styles.clone(), style: style.clone(), hidden: true, partial: true }.text(p, None).ok();
    }
    let zero = Length::Px(0.0);
    Some(match (style.get(Property::TranslateX), style.get(Property::TranslateY)) {
        (Cv::Grid(i), _) => match styles.grid(i) {
            Grid::Transform(l) => list_text(l),
            _ => return None,
        },
        (Cv::Length(x), Cv::Length(y)) if (x, y) == (zero, zero) => "none".into(),
        (Cv::Length(x), Cv::Length(y)) => list_text(&[Func::Translate(x, y)]),
        _ => return None,
    })
}

/// The part of `list` for the name number `i`: a short list starts again.
pub(super) fn nth(list: &str, i: usize) -> &str {
    let (mut depth, mut from, mut parts) = (0, 0, Vec::new());
    for (at, c) in list.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(list[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(list[from..].trim());
    parts[i % parts.len()]
}

/// A step of a `@keyframes` rule: its place, its declarations without `!important`, the properties that they set, its timing function and if its
/// values add to the ones of the element.
pub(super) struct Step {
    at: f64,
    pub text: String,
    names: Vec<Name>,
    ease: Option<Ease>,
    add: Option<bool>,
}

#[derive(Clone, PartialEq)]
enum Name {
    Known(Property),
    Custom(String),
}

pub(super) fn step(at: f32, block: &str) -> Step {
    let mut s = Step { at: f64::from(at), text: String::new(), names: Vec::new(), ease: None, add: None };
    let mut side = Default::default();
    for d in parse_declarations(block) {
        let mut found = Vec::new();
        if d.name.starts_with("--") {
            s.names.push(Name::Custom(d.name.to_string()));
        } else if d.name.eq_ignore_ascii_case("animation-timing-function") {
            s.ease = Ease::read(d.value);
            continue;
        } else if d.name.eq_ignore_ascii_case("animation-composition") {
            s.add = Some(!d.value.trim().eq_ignore_ascii_case("replace"));
            continue;
        } else {
            bare_css::values::parse_declaration(&d.name, d.value, false, &mut side, &mut found);
            found.retain(|f| !bare_css::motion::is_motion(f.property));
            if found.is_empty() {
                continue;
            }
        }
        for f in found {
            // The two halves of `transform` are one property.
            let p = if f.property == Property::TranslateY { Property::TranslateX } else { f.property };
            if !s.names.contains(&Name::Known(p)) {
                s.names.push(Name::Known(p));
            }
        }
        s.text.push_str(&format!("{}:{};", d.name, d.value));
    }
    s
}

/// The tracks of an animation. `base`: the style of the element, `own`: the styles with each step. `ease` and `add`: what the element says.
pub(super) fn tracks(styles: &Rc<Styles>, base: &ComputedStyle, steps: &[Step], own: &[ComputedStyle], ease: &Ease, add: bool) -> Vec<Track> {
    let mut names: Vec<Name> = Vec::new();
    for n in steps.iter().flat_map(|s| &s.names) {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    let read = |s: &ComputedStyle, n: &Name| match n {
        Name::Known(p) => text_of(styles, s, *p),
        Name::Custom(c) => styles.custom_properties(s).iter().find(|p| p.0 == c).map(|p| p.1.to_string()),
    };
    let track = |n: &Name| {
        let name = match n {
            Name::Known(p) => super::display_name(*p).to_string(),
            Name::Custom(c) => c.clone(),
        };
        let under = read(base, n).unwrap_or_default();
        let mut points: Vec<(f64, String, Ease)> = Vec::new();
        for (step, style) in steps.iter().zip(own).filter(|s| s.0.names.contains(n)) {
            let mut value = read(style, n)?;
            if step.add.unwrap_or(add) {
                value = mix(&name, &under, &value, 1.0, 1.0).unwrap_or(value);
            }
            points.push((step.at, value, step.ease.clone().unwrap_or_else(|| ease.clone())));
        }
        let implied = [points[0].0 > 0.0, points[points.len() - 1].0 < 1.0];
        if implied[0] {
            points.insert(0, (0.0, under.clone(), ease.clone()));
        }
        if implied[1] {
            points.push((1.0, under, ease.clone()));
        }
        Some(Track { name, points, implied })
    };
    names.iter().filter_map(track).collect()
}

impl Track {
    pub fn between(name: &str, from: String, to: String, ease: Ease) -> Track {
        Track { name: name.into(), points: vec![(0.0, from, ease), (1.0, to, Ease::EASE)], implied: [false; 2] }
    }

    fn at(&self, p: f64) -> String {
        let i = self.points.iter().rposition(|q| q.0 <= p).unwrap_or(0).min(self.points.len() - 2);
        let (a, b) = (&self.points[i], &self.points[i + 1]);
        if a.0 >= b.0 {
            return b.1.clone();
        }
        let e = a.2.at((p - a.0) / (b.0 - a.0));
        mix(&self.name, &a.1, &b.1, 1.0 - e, e).unwrap_or_else(|| if e < 0.5 { a.1.clone() } else { b.1.clone() })
    }
}

impl Live {
    /// The end of the active phase, in ms after its start.
    pub(super) fn total(&self) -> f64 {
        match self.kind {
            Kind::Animation { count: INFINITE, .. } if self.dur_ms > 0.0 => f64::INFINITY,
            Kind::Animation { count, .. } => self.dur_ms * count as f64 / 1000.0,
            Kind::Transition { .. } => self.dur_ms,
            Kind::Script(ref s) => s.end(),
        }
    }

    /// Where in the steps it is at `now`: 0 to 1, or `None` when it shows nothing.
    pub(super) fn place(&self, now: f64) -> Option<f64> {
        if let Kind::Script(s) = &self.kind {
            return s.place(now);
        }
        let t = self.active(now);
        let Kind::Animation { count, .. } = self.kind else {
            return (t < self.dur_ms).then(|| (t / self.dur_ms).max(0.0));
        };
        let (round, part) = if t < 0.0 {
            if !self.fill.before {
                return None;
            }
            (0.0, 0.0)
        } else if t >= self.total() {
            if !self.fill.after {
                return None;
            }
            // The end of the last iteration, not the start of one more.
            let all = count as f64 / 1000.0;
            let round = (all.ceil() - 1.0).max(0.0);
            (round, all - round)
        } else {
            let all = t / self.dur_ms;
            (all.floor(), all.fract())
        };
        let back = self.way.reverse != (self.way.alternate && round % 2.0 == 1.0);
        Some(if back { 1.0 - part } else { part })
    }

    /// What it shows at `now`, as declarations.
    /// `over`: the properties that a script animates, which a transition leaves alone.
    fn shows(&self, now: f64, over: &[(NodeId, &str)]) -> Option<String> {
        let p = self.place(now).filter(|_| !self.cancelled && !self.by.shell)?;
        let transition = matches!(self.kind, Kind::Transition { .. });
        let end = if transition { "!important;" } else { ";" };
        Some(self.tracks.iter().filter(|t| !transition || !over.contains(&(self.node, &t.name))).map(|t| format!("{}:{}{end}", t.name, t.at(p))).collect())
    }

    /// The properties and their values at `now`.
    pub(super) fn values(&self, now: f64) -> Vec<(String, String)> {
        self.place(now).map(|p| self.tracks.iter().map(|t| (t.name.clone(), t.at(p))).collect()).unwrap_or_default()
    }

    /// The value of the first track at `now`, and how far the transition is.
    pub(super) fn now(&self, now: f64) -> Option<(String, f64)> {
        let (t, p) = (self.tracks.first()?, self.place(now)?);
        Some((t.at(p), t.points[0].2.at(p)))
    }

    /// Does what it shows change with the time?
    fn moves(&self) -> bool {
        !self.cancelled && !self.done && !self.by.shell && self.paused.is_none() && !self.tracks.is_empty() && !matches!(&self.kind, Kind::Script(s) if s.hold.is_some())
    }
}

impl State {
    /// `line`: the time of the script animations.
    fn shown_at(&self, now: f64) -> BTreeMap<u64, (NodeId, String)> {
        let mut ids: Vec<(&u64, &Live)> = self.live.iter().filter(|l| !l.1.tracks.is_empty()).collect();
        // The transitions come last, and the later animation wins.
        ids.sort_unstable_by_key(|(id, l)| (matches!(l.kind, Kind::Transition { .. }), matches!(l.kind, Kind::Script(_)), **id));
        let over: Vec<(NodeId, &str)> = ids.iter().filter(|(_, l)| matches!(l.kind, Kind::Script(_)) && l.place(now).is_some()).flat_map(|(_, l)| l.tracks.iter().map(|t| (l.node, &*t.name))).collect();
        let mut out: BTreeMap<u64, (NodeId, String)> = BTreeMap::new();
        for (_, l) in ids {
            if let Some(t) = l.shows(now, &over) {
                out.entry(l.node.index() as u64).or_insert_with(|| (l.node, String::new())).1.push_str(&t);
            }
        }
        out
    }
}

impl<E: Eng> Dom<E> {
    /// The time that the transitions, the animations and `document.timeline` see. As in a browser it does not move within a task or a frame:
    /// two reads in one script give the same value, and what starts in one script starts at one time. On the virtual clock it is the time of the page, which moves by hand.
    pub(super) fn motion_time(&self) -> f64 {
        let now = self.now_ms();
        if self.time_is_virtual() {
            return now;
        }
        let mut s = self.motion.s.borrow_mut();
        if !self.motion.held.replace(true) && !(0.0..FRAME_MS).contains(&(now - s.time)) {
            s.time = now;
        }
        s.time
    }

    /// A frame, or the end of an animation: the time of the animations is `now`.
    pub(crate) fn motion_time_is(&self, now: f64) {
        self.motion.held.set(true);
        self.motion.s.borrow_mut().time = now;
    }

    /// A task or a script of the driver is over: the time of the animations can move again.
    pub(crate) fn motion_time_free(&self) {
        self.motion.held.set(false);
    }

    /// Before a cascade: a page that changed shows its own values (`motion_seen` looks at them), any other page the values of now.
    /// `true` when it changed, and the change may leave all that moves as it is (`motion_stays`): the cascade tells with `MotionState::moved`.
    pub(crate) fn motion_before(&self) -> bool {
        if self.motion_quiet() {
            return true;
        }
        if self.motion.s.borrow().live.is_empty() && self.motion.s.borrow().shown.is_empty() {
            return false;
        }
        if !self.motion_key_changed(self.motion_key()) {
            self.motion_sample(false);
            return false;
        }
        let shown = std::mem::take(&mut self.motion.s.borrow_mut().shown);
        let mut doc = self.doc.borrow_mut();
        for n in shown {
            doc.set_animated(n, None);
        }
        false
    }

    /// The page changed since the last look, and nothing is known that makes a look at all the elements necessary.
    fn motion_quiet(&self) -> bool {
        let key = self.motion_key();
        let s = self.motion.s.borrow();
        let same = s.last_key.is_some_and(|l| l != key && l.0 <= key.0 && (l.2, l.3) == (key.2, key.3));
        let quiet = same && s.prev.is_some() && !self.motion.moved.get() && !self.style.has_pending.get() && {
            let (cache, doc) = (self.computed.cache.borrow(), self.doc.borrow());
            cache.as_ref().filter(|b| b.read.is_some()).zip(doc.damage(DAMAGE_STYLE)).is_some_and(|(b, marks)| self.motion_can_stay(&doc, &b.rules, marks))
        };
        #[cfg(test)]
        let quiet = quiet && !crate::browser_motion_quiet_tests::OFF.get();
        quiet
    }

    /// The cascade after `motion_quiet` moved nothing. `true` when the document got other values of the animations: it needs a cascade for them.
    pub(crate) fn motion_goes_on(&self) -> bool {
        #[cfg(test)]
        crate::browser_motion_quiet_tests::HITS.set(crate::browser_motion_quiet_tests::HITS.get() + 1);
        let key = self.motion_key();
        self.motion.s.borrow_mut().last_key = Some(key);
        let now = self.motion_time();
        if self.motion.s.borrow().sampled == now {
            return false;
        }
        let before = self.doc.borrow().style_revision();
        self.motion_sample(true);
        self.doc.borrow().style_revision() != before
    }

    /// Before a restyle for `marks`: can it leave all that moves as it is? Not when it is for an element that has a transition or an animation.
    pub(crate) fn motion_can_stay(&self, doc: &bare_html::dom::Document, rules: &bare_css::cascade::RuleSet, marks: &[Mark]) -> bool {
        let s = self.motion.s.borrow();
        let Some(prev) = &s.prev else { return false };
        !self.style.has_pending.get() && marks.iter().all(|m| !matches!(*m, Mark::Attr { el, .. } if prev.style(el).is_some_and(has_motion) && !rules.unread(doc, std::slice::from_ref(m))))
    }

    /// Before a restyle of `styles` that `motion_stays` looks at. `shown`: the elements that got another style because an animation moved.
    pub(crate) fn motion_watch(&self, styles: &mut Styles, shown: &[(NodeId, u32)]) {
        let s = self.motion.s.borrow();
        let Some(prev) = &s.prev else { return };
        styles.watch(prev, s.live.values().map(|l| l.node).chain(s.animations.keys().map(|k| k.0)).chain(shown.iter().map(|c| c.0)));
    }

    /// Did the restyle of `styles` for `marks` leave all that moves as it is? `changed`: the elements with another style. No element of an
    /// animation was styled again, and no element that has a transition or an animation now, or that is in one that moves, has another style
    /// (what it had before and lost does not run, or it would be one of an animation). Then no value of the page itself moved but those of `changed` and of the elements that are not shown now, and the next look compares with them.
    pub(crate) fn motion_stays(&self, doc: &bare_html::dom::Document, styles: &mut Styles, marks: &[Mark], changed: &[(NodeId, u32)]) -> bool {
        let Some(w) = styles.watched() else { return false };
        if w.hit {
            return false;
        }
        let s = &mut *self.motion.s.borrow_mut();
        let Some(prev) = &mut s.prev else { return false };
        let moving: HashSet<NodeId> = s.live.values().map(|l| l.node).chain(s.animations.keys().map(|k| k.0)).collect();
        let under = |n: NodeId| std::iter::successors(doc.style_parent(n), |&p| doc.style_parent(p)).any(|p| moving.contains(&p));
        // The children of one element come one after the other.
        let mut last = None;
        for n in changed.iter().map(|c| c.0) {
            if styles.style(n).is_some_and(has_motion) {
                return false;
            }
            let parent = doc.style_parent(n);
            if !moving.is_empty() && last != Some(parent) && (parent.is_some_and(|p| moving.contains(&p)) || under(n)) {
                return false;
            }
            last = Some(parent);
        }
        // An element that comes back can have the style that it had before, so it is not in `changed`.
        let mut came: Vec<NodeId> = marks.iter().filter_map(|m| if let Mark::Link { node, .. } = *m { Some(node) } else { None }).collect();
        while let Some(n) = came.pop() {
            if styles.style(n).is_some_and(has_motion) {
                return false;
            }
            came.extend(doc.children(n));
        }
        // An element that left the page takes its animations with it.
        if marks.iter().any(|m| matches!(m, Mark::Unlink { .. })) && !moving.iter().all(|&n| std::iter::successors(Some(n), |&p| doc.parent(p)).last() == Some(doc.root())) {
            return false;
        }
        prev.take(styles, changed.iter().map(|c| c.0).chain(w.gone));
        true
    }

    /// Give the document what the transitions and the animations show now. `force`: also when the last time was just now.
    pub(crate) fn motion_sample(&self, force: bool) {
        let now = self.motion_time();
        let (new, old) = {
            let mut s = self.motion.s.borrow_mut();
            let due = force || s.stale || s.live.values().any(Live::moves) && !(0.0..FRAME_MS).contains(&(now - s.sampled));
            if !due || s.live.is_empty() && s.shown.is_empty() {
                return;
            }
            s.sampled = now;
            s.stale = false;
            (s.shown_at(now), std::mem::take(&mut s.shown))
        };
        let mut doc = self.doc.borrow_mut();
        for n in old.into_iter().filter(|n| !new.contains_key(&(n.index() as u64))) {
            doc.set_animated(n, None);
        }
        for (n, text) in new.values() {
            doc.set_animated(*n, Some(text));
        }
        drop(doc);
        self.motion.s.borrow_mut().shown = new.into_values().map(|v| v.0).collect();
    }

    /// For a frame: show the values of now. `true` when they go on changing.
    pub(crate) fn motion_step(&self) -> bool {
        // No task is on: the picture shows the time of now.
        self.motion_time_free();
        let stale = self.motion.s.borrow().stale;
        if self.motion.s.borrow().live.is_empty() && !stale {
            return false;
        }
        if !self.motion_key_changed(self.motion_key()) {
            self.motion_sample(false);
        }
        stale || self.motion.s.borrow().live.values().any(Live::moves)
    }
}
