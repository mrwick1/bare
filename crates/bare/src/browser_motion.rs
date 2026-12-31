//! CSS transition and animation events: `transitionrun`, `transitionstart`, `transitionend`, `transitioncancel`, `animationstart`,
//! `animationiteration`, `animationend`, `animationcancel`.
//! Sources: CSS Transitions Level 1 ("Starting of transitions", "Application of transitions", "Transition Events") and CSS Animations
//! Level 1 ("Animation Events"), read with Ladybird `Libraries/LibWeb/CSS/CSSTransition.cpp` and `CSSAnimation.cpp` (the event times and
//! the `elapsedTime` of each event) and Servo `components/style/animation.rs` (the choice of the properties that start a transition).
//!
//! How it works
//! - The values between are in `browser_motion_draw.rs`.
//! - A new cascade of the whole document (`Dom::cascade_with`) calls `motion_seen`. It compares the new styles with the copy (`StyleMap`)
//!   of the last cascade. That copy is the "before-change style". A property that changes and that the new `transition-property` covers,
//!   with `transition-duration` + `transition-delay` > 0, starts a transition. An element that gets an `animation-name` for which
//!   a `@keyframes` rule exists starts an animation. The elements are read in tree order, so the order of the events is stable.
//! - Each event is a scheduler task (`Task::Motion`) on the scheduler clock, so the virtual clock moves it. `transitionrun` is due at once,
//!   `transitionstart` after the delay and `transitionend` after the delay and the duration. `animationiteration` is queued one at a time:
//!   the next one when the last one ran. A finished transition queues nothing more; an animation that ended is kept as "finished" until
//!   the element loses the `animation-name`, so it does not start again.
//! - A change of the document makes a rendering step (`Dom::motion_wants_frame`), as for `ResizeObserver`, so a change that no script
//!   reads is seen too. A page with no `transition-*`, `animation-*` or `@keyframes` anywhere never asks for a frame.
//! - A running transition or animation is cancelled (`*cancel` event) when its element has no style (removed from the document, or in a
//!   `display: none` subtree), when the element itself is `display: none`, and when the transition property or the animation name is no
//!   longer in the list. The check runs at each new cascade, and the task of each event runs it first when the page changed since the last one.
//! - The settle rule skips the `animationiteration` tasks of an `infinite` animation (`Task::Motion(_, ITER_INFINITE)`), as it skips a quiet
//!   timer: an infinite animation never ends, so it must not keep a session from settling.
//!
//! Deviations from Chrome
//! - The events are `TransitionEvent` and `AnimationEvent` objects (`browser_anim_event.rs`) with own data properties (`propertyName`,
//!   `animationName`, `elapsedTime`, `pseudoElement`). They bubble, are not cancelable, and `pseudoElement` is `""`.
//! - A change on an element that had no style in the last cascade starts no transition (no before-change style); a transition that
//!   the same change adds to an element that had none counts, as the standard says.
//! - No pseudo-element is animated.
//! - The elements of a shadow tree are not visited.
//! - `transitionrun` and `transitionstart` have `elapsedTime` 0 for a positive delay and the part of a negative delay otherwise.
//!
//! Bound: `MAX_LIVE` transitions and animations that live (finished animations included; an animation counts twice). One more is ignored: it
//! shows nothing and fires no event, and the page goes on.

#[path = "browser_motion_draw.rs"]
pub(crate) mod draw;
#[path = "browser_motion_list.rs"]
mod list;
#[path = "browser_motion_script.rs"]
pub(crate) mod script;

use crate::eng::{Eng, Fault, Ops};
use bare_css::mix::Ease;
use draw::{Fill, Track, Way, nth, text_of};
use std::rc::Rc;
use crate::browser::*;
use bare_css::cascade::{ComputedStyle, RuleSet, StyleMap, Styles};
use bare_css::grid::Grid;
use bare_css::motion::{INFINITE, Motion};
use bare_css::values::{Keyword, Length, Property, Value as Cv, all_longhands};
use bare_html::dom::{Document, NodeData, NodeId};
use crate::browser_scheduler::Task;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// The steps of a `Task::Motion`.
pub(crate) const RUN: u8 = 0;
pub(crate) const START: u8 = 1;
pub(crate) const END: u8 = 2;
pub(crate) const ITER: u8 = 3;
/// `ITER` of an animation that has no end: the settle rule skips it.
pub(crate) const ITER_INFINITE: u8 = 4;
pub(crate) const CANCEL: u8 = 5;

const MAX_LIVE: usize = 8192;

enum Kind {
    /// `from` and `part`: the "reversing-adjusted start value" and the "reversing shortening factor" of the standard.
    Transition { name: String, to: String, from: String, part: f64 },
    Animation { name: String, dur_ms: f64, count: i64 },
    /// `element.animate()` (`browser_motion_script.rs`).
    Script(Box<script::Script>),
}

impl Kind {
    fn name(&self) -> &str {
        match self {
            Kind::Transition { name, .. } | Kind::Animation { name, .. } => name,
            Kind::Script(_) => "",
        }
    }
}

struct Live {
    node: NodeId,
    kind: Kind,
    /// Scheduler time (ms) when the active phase starts: the change plus the delay.
    start: f64,
    delay_ms: f64,
    dur_ms: f64,
    /// Iterations that ended (animations).
    iter: i64,
    cancelled: bool,
    tracks: Vec<Track>,
    way: Way,
    fill: Fill,
    /// When `animation-play-state` stopped it.
    paused: Option<f64>,
    /// `animationstart` was fired.
    started: bool,
    /// It ended, and shows its last value (or has an object that can play it again).
    done: bool,
    /// How fast its time runs: a script can change it.
    rate: f64,
    by: list::By,
}

#[derive(Default)]
struct State {
    /// The last cascade had a transition, an animation or a `@keyframes`, or something still lives.
    armed: bool,
    /// A rendering step was asked for and did not run yet.
    pending: bool,
    last_key: Option<Key>,
    prev: Option<StyleMap>,
    /// The elements that have declarations of `motion_sample`, and the time of the last one.
    shown: Vec<NodeId>,
    sampled: f64,
    /// The time that the transitions and the animations see: it stands still within a task and a frame (`motion_time`).
    time: f64,
    /// A script moved, stopped or dropped an animation since the last sample.
    stale: bool,
    /// A script started an animation whose steps have no values yet, and the page did not change: the next look finds them with no look at the
    /// other elements.
    fresh: bool,
    /// The function of `shims/animation.js` that takes the number of an animation that ended.
    fire: Option<bare_js_api::Persistent>,
    /// The last sample after which an end told the page to look again (`animation_ended`).
    told: f64,
    /// The time of the last task that looked at the page. All that was due by then happened in that step, as in a browser that updates its
    /// animations once for a frame and then sends the events: a listener of one event does not take back the next one.
    step: f64,
    next: u64,
    live: HashMap<u64, Live>,
    /// The transition of a property of an element, and the animation of a name (`None`: it finished).
    transitions: HashMap<(NodeId, String), u64>,
    animations: HashMap<(NodeId, String), Option<u64>>,
}

pub(crate) type Key = (u64, u64, (u32, u32), u64, [u64; 3]);

#[derive(Default)]
pub(crate) struct MotionState {
    s: RefCell<State>,
    /// This task or frame asked for the time already (`motion_time`).
    held: std::cell::Cell<bool>,
    /// Since the last look (`last_key`) a cascade saw a change that can move a style, or an animation had an event or a call of a script.
    pub(crate) moved: std::cell::Cell<bool>,
    /// The styles that `motion_tracks` works in, for the animations that one cascade starts.
    steps: RefCell<Option<Rc<Styles>>>,
}

/// Properties that `transition-property: all` does not cover: they cannot be interpolated.
fn discrete(p: Property) -> bool {
    use Property::*;
    crate::browser_motion::is_motion(p)
        || matches!(
            p,
            Display | Float | Clear | WhiteSpace | TextAlign | TextDecoration | TextTransform | ListStyleType | BoxSizing | OverflowX | OverflowY | Position
                | FlexDirection | FlexWrap | JustifyContent | AlignContent | AlignItems | AlignSelf | JustifyItems | JustifySelf
                | GridTemplateAreas | GridAutoColumns | GridAutoRows | GridAutoFlow | GridRowStart | GridRowEnd | GridColumnStart
                | GridColumnEnd | BorderCollapse | TableLayout | CaptionSide | Direction | Appearance | PointerEvents | Cursor | UserSelect | ObjectFit
                | FontStyle | BorderTopStyle | BorderRightStyle | BorderBottomStyle | BorderLeftStyle
        )
}

fn is_motion(p: Property) -> bool {
    bare_css::motion::is_motion(p)
}

fn names(styles: &Styles, s: &ComputedStyle, p: Property) -> Option<Vec<String>> {
    match s.get(p) {
        Cv::Grid(i) => match styles.grid(i) {
            Grid::Motion(Motion::Names(n)) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn times(styles: &Styles, s: &ComputedStyle, p: Property) -> Option<Vec<i64>> {
    match s.get(p) {
        Cv::Grid(i) => match styles.grid(i) {
            Grid::Motion(Motion::Times(t)) => Some(t.clone()),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn has_motion(s: &ComputedStyle) -> bool {
    [Property::TransitionProperty, Property::TransitionDuration, Property::TransitionDelay, Property::AnimationName, Property::AnimationDuration, Property::AnimationDelay]
        .iter()
        .any(|&p| matches!(s.get(p), Cv::Grid(_)))
}

/// One covered property of a style: the name that the events carry, the properties that it stands for, and the times in microseconds.
#[derive(Clone)]
struct Item {
    name: String,
    props: Vec<Property>,
    dur: i64,
    delay: i64,
    ease: String,
}

/// The transitions that `s` asks for, with duration + delay above 0. Each name once (the last item wins, as in the standard).
/// `old`: the style before. `running`: the names that run on the element now. Of an `all`, it gives only these and the properties that can have another
/// value than in `old`: the others start nothing and end nothing.
fn transition_items(styles: &Styles, s: &ComputedStyle, old: Option<&ComputedStyle>, running: &[String]) -> Vec<Item> {
    let props = names(styles, s, Property::TransitionProperty).unwrap_or_else(|| vec!["all".into()]);
    let durs = times(styles, s, Property::TransitionDuration).unwrap_or_else(|| vec![0]);
    let delays = times(styles, s, Property::TransitionDelay).unwrap_or_else(|| vec![0]);
    let eases = names(styles, s, Property::TransitionTimingFunction).unwrap_or_else(|| vec!["ease".into()]);
    let mut out: Vec<Item> = Vec::new();
    for (i, n) in props.iter().enumerate() {
        let (dur, delay) = (durs[i % durs.len()], delays[i % delays.len()]);
        if dur.saturating_add(delay) <= 0 {
            continue;
        }
        let lower = n.to_ascii_lowercase();
        let mut found: Vec<(String, Vec<Property>)> = Vec::new();
        match lower.as_str() {
            "none" => {}
            "all" => found.extend(Property::ALL[..Property::CORE].iter().copied().chain(s.pictures().iter().map(|p| p.0)).chain(old.into_iter().flat_map(|o| o.pictures().iter().map(|p| p.0))).filter(|&p| !discrete(p) && (old.is_some_and(|o| !as_before(s, o, p)) || running.iter().any(|r| r == display_name(p)))).map(|p| (display_name(p).to_string(), vec![p]))),
            _ => match (Property::from_name(&lower), all_longhands(&lower)) {
                (Some(p), _) => found.push((display_name(p).to_string(), vec![p])),
                (None, Some(list)) => found.extend(list.iter().map(|&p| (display_name(p).to_string(), vec![p]))),
                _ => {}
            },
        }
        for (name, props) in found {
            let item = Item { name, props, dur, delay, ease: eases[i % eases.len()].clone() };
            match out.iter_mut().find(|o| o.name == item.name) {
                Some(o) => {
                    // The two halves of a `transform`: each can be the one that changed.
                    o.props.extend(item.props.into_iter().filter(|p| !o.props.contains(p)).collect::<Vec<_>>());
                    o.dur = dur;
                    o.delay = delay;
                    o.ease = item.ease;
                }
                None => out.push(item),
            }
        }
    }
    out
}

/// Has `p` the same plain value in the two styles? A `calc()` and a list have a number that only their own cascade knows.
fn as_before(s: &ComputedStyle, old: &ComputedStyle, p: Property) -> bool {
    let v = s.value(p);
    v == old.value(p) && !matches!(v, Cv::Grid(_) | Cv::Length(Length::Calc(_)))
}

/// The two halves of `transform` are one property for the page.
fn display_name(p: Property) -> &'static str {
    match p {
        Property::TranslateX | Property::TranslateY => "transform",
        p => p.name(),
    }
}

/// A style and the cascade that has its `calc()`s and its lists.
type Of<'a, 'g> = (&'a ComputedStyle, &'a dyn Fn(u32) -> (f32, f32), &'a dyn Fn(u32) -> Option<&'g Grid>);

/// Has `p` another value in the two styles? `None`: a transition does not read one of the values.
/// A transform that is not a plain move (`translateZ(0)`, `scale(.9)`) is a grid of steps: the steps are its value. A track list is one too.
fn differs(p: Property, (a, calc_a, grid_a): Of, (b, calc_b, grid_b): Of) -> Option<bool> {
    let read = |g: &Grid| matches!(g, Grid::Transform(_)) || matches!(g, Grid::Tracks(_)) && bare_css::grid::text(g).is_some();
    let plain = |v: Cv| !matches!(v, Cv::Var(_) | Cv::Inherit | Cv::Initial | Cv::Unset);
    match (a.value(p), b.value(p)) {
        (Cv::Grid(i), Cv::Grid(j)) => {
            let (a, b) = (grid_a(i)?, grid_b(j)?);
            // Two different track lists can have one text.
            if a == b { Some(false) } else { (read(a) && read(b)).then(|| !matches!(a, Grid::Tracks(_)) || bare_css::grid::text(a) != bare_css::grid::text(b)) }
        }
        (Cv::Grid(i), v) => (read(grid_a(i)?) && plain(v)).then_some(true),
        (v, Cv::Grid(j)) => (read(grid_b(j)?) && plain(v)).then_some(true),
        (Cv::Length(Length::Calc(i)), Cv::Length(Length::Calc(j))) => Some(calc_a(i) != calc_b(j)),
        (a, b) => (plain(a) && plain(b)).then_some(a != b),
    }
}

struct Anim {
    name: String,
    dur: i64,
    delay: i64,
    count: i64,
    /// Its place in the list.
    place: usize,
    paused: bool,
}

fn animation_items(styles: &Rc<Styles>, rules: &RuleSet, s: &ComputedStyle) -> Vec<Anim> {
    let Some(list) = names(styles, s, Property::AnimationName) else { return Vec::new() };
    let durs = times(styles, s, Property::AnimationDuration).unwrap_or_else(|| vec![0]);
    let delays = times(styles, s, Property::AnimationDelay).unwrap_or_else(|| vec![0]);
    let counts = times(styles, s, Property::AnimationIterationCount).unwrap_or_else(|| vec![1000]);
    let play = match s.pictures().find(Property::AnimationPlayState) {
        Some(_) => text_of(styles, s, Property::AnimationPlayState).unwrap_or_default(),
        None => String::new(),
    };
    let mut out: Vec<Anim> = Vec::new();
    for (i, name) in list.iter().enumerate() {
        if name == "none" || !rules.has_keyframes(name) || out.iter().any(|a| &a.name == name) {
            continue;
        }
        out.push(Anim { name: name.clone(), dur: durs[i % durs.len()], delay: delays[i % delays.len()], count: counts[i % counts.len()], place: i, paused: nth(&play, i) == "paused" });
    }
    out
}

/// The next node in tree order that is not inside `n`.
fn after(doc: &Document, mut n: NodeId) -> Option<NodeId> {
    loop {
        if let Some(next) = doc.next_sibling(n) {
            return Some(next);
        }
        n = doc.parent(n)?;
    }
}

/// Have two styles of two cascades the same values for all that a transition reads?
fn unchanged(a: Of, b: Of) -> bool {
    let pictures = a.0.pictures().iter().chain(b.0.pictures().iter()).map(|p| p.0);
    !Property::ALL[..Property::CORE].iter().copied().chain(pictures).any(|p| !as_before(b.0, a.0, p) && differs(p, a, b) == Some(true))
}

fn hidden(s: &ComputedStyle) -> bool {
    s.get(Property::Display) == Cv::Keyword(Keyword::None)
}

impl<E: Eng> Dom<E> {
    pub(crate) fn motion_key_changed(&self, key: Key) -> bool {
        self.motion.s.borrow().last_key != Some(key)
    }

    pub(crate) fn motion_key(&self) -> Key {
        let doc = self.doc.borrow();
        let vp = self.plat.s.borrow().viewport;
        (doc.revision(), doc.text_revision(), (vp.0.to_bits(), vp.1.to_bits()), self.computed.sheet_gen.get(), doc.user().revision)
    }

    /// Should the scheduler queue a rendering step now? Marks one as pending when it says yes.
    pub(crate) fn motion_wants_frame(&self) -> bool {
        if !self.motion.s.borrow().armed {
            return false;
        }
        let key = self.motion_key();
        let mut s = self.motion.s.borrow_mut();
        if s.pending || s.last_key == Some(key) {
            return false;
        }
        s.pending = true;
        true
    }

    /// The part of the rendering step: style the document, so that a change is seen.
    pub(crate) fn motion_frame(&self, it: &mut E::Vm) -> R<E, ()> {
        let _caller = crate::force::tag("motion frame");
        self.motion.s.borrow_mut().pending = false;
        if !self.motion.s.borrow().armed {
            return Ok(());
        }
        match self.cascade_now(it) {
            Err(Fault::Unsupported(_)) => Ok(()),
            r => r.map(|_| ()),
        }
    }

    /// A cascade of the whole document is done: does the page have something for `motion_seen`?
    pub(crate) fn motion_armed(&self, styles: &Styles) -> bool {
        let (keyframes, any) = {
            let cache = self.computed.cache.borrow();
            let Some(built) = cache.as_ref() else { return false };
            (built.rules.has_motion(), styles.any_style(has_motion))
        };
        let key = self.motion_key();
        let mut s = self.motion.s.borrow_mut();
        s.last_key = Some(key);
        self.motion.moved.set(false);
        s.armed = keyframes || any || !s.live.is_empty() || !s.animations.is_empty();
        if !s.armed {
            s.prev = None;
        }
        s.armed
    }

    /// Start and cancel what the change asks for. `styles`: the cascade of the page, with no value of an animation in it.
    pub(crate) fn motion_seen(&self, it: &mut E::Vm, styles: Rc<Styles>) -> R<E, ()> {
        let styles = &styles;
        self.motion.steps.borrow_mut().take();
        self.motion.s.borrow_mut().fresh = false;
        let cache = self.computed.cache.borrow();
        let rules = &cache.as_ref().expect("checked").rules;
        let now = self.motion_time();
        let old = self.motion.s.borrow_mut().prev.take();
        let doc = self.doc.borrow();
        let mut seen_anims: HashSet<(NodeId, String)> = HashSet::new();
        let mut seen_props: HashSet<(NodeId, String)> = HashSet::new();
        let mut starts: Vec<(NodeId, Item)> = Vec::new();
        let mut begins: Vec<(NodeId, Anim)> = Vec::new();
        // The elements whose transitions can end here: the list of theirs is read at each change.
        let mut moving: HashMap<NodeId, Vec<String>> = HashMap::new();
        for (n, name) in self.motion.s.borrow().transitions.keys() {
            moving.entry(*n).or_default().push(name.clone());
        }
        let (new_calc, new_grid) = (|i: u32| styles.calc(i), |i: u32| Some(styles.grid(i)));
        let (old_calc, old_grid) = (|i: u32| old.as_ref().map_or((0.0, 0.0), |o| o.calc(i)), |i: u32| old.as_ref().and_then(|o| o.grid(i)));
        let changes = |item: &Item, before: &ComputedStyle, s: &ComputedStyle| {
            let mut any = Some(false);
            for &p in &item.props {
                any = any.zip(differs(p, (before, &old_calc, &old_grid), (s, &new_calc, &new_grid))).map(|(a, b)| a || b);
            }
            any == Some(true)
        };
        // Many elements share one style: what changed for each pair of an old and a new one, by address.
        let mut pairs: HashMap<(*const ComputedStyle, *const ComputedStyle), Vec<Item>> = HashMap::new();
        let mut next = Some(doc.root());
        while let Some(n) = next {
            it.charge_o(1)?;
            let style = if matches!(doc.data(n), NodeData::Element { .. }) { styles.style(n).filter(|s| !hidden(s)).map(Some) } else { Some(None) };
            // Not rendered: its children are not either, and there is nothing to start.
            next = style.and_then(|_| doc.children(n).next()).or_else(|| after(&doc, n));
            let Some(s) = style.flatten().filter(|s| has_motion(s)) else { continue };
            let before = old.as_ref().and_then(|o| o.style(n));
            if let Some(running) = moving.get(&n) {
                for item in transition_items(styles, s, before, running) {
                    seen_props.insert((n, item.name.clone()));
                    if before.is_some_and(|b| changes(&item, b, s)) {
                        starts.push((n, item));
                    }
                }
            } else if let Some(b) = before {
                // Nearly all elements: they show what they showed, so nothing starts.
                let changed = pairs.entry((b, s)).or_insert_with(|| if unchanged((b, &old_calc, &old_grid), (s, &new_calc, &new_grid)) { Vec::new() } else { transition_items(styles, s, before, &[]).into_iter().filter(|i| changes(i, b, s)).collect() });
                starts.extend(changed.iter().map(|i| (n, i.clone())));
            }
            for a in animation_items(styles, rules, s) {
                seen_anims.insert((n, a.name.clone()));
                begins.push((n, a));
            }
        }
        drop(doc);
        drop(cache);
        // What lives and is no longer asked for is cancelled.
        let mut gone: Vec<u64> = Vec::new();
        {
            let mut s = self.motion.s.borrow_mut();
            let (live, transitions, animations) = (&s.live, &s.transitions, &s.animations);
            let dead_transitions: Vec<(NodeId, String)> = transitions.iter().filter(|(k, id)| !seen_props.contains(*k) && live.get(id).is_some_and(|l| !l.cancelled)).map(|(k, _)| k.clone()).collect();
            let dead_animations: Vec<(NodeId, String)> = animations.keys().filter(|k| !seen_anims.contains(*k)).cloned().collect();
            for k in dead_transitions {
                if let Some(id) = s.transitions.remove(&k) {
                    gone.push(id);
                }
            }
            for k in dead_animations {
                if let Some(Some(id)) = s.animations.remove(&k) {
                    gone.push(id);
                }
            }
        }
        // In the order in which they started, not the order of the maps.
        gone.sort_unstable();
        for id in gone {
            self.motion_cancel(id)?;
        }
        // The ones of one element go by name, as their events do.
        for own in starts.chunk_by_mut(|a, b| a.0 == b.0) {
            own.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        }
        let old = if starts.is_empty() { None } else { old.map(|o| Rc::new(o.into_styles())) };
        for (n, item) in starts {
            let end = |styles: &Rc<Styles>| styles.style(n).and_then(|s| text_of(styles, s, item.props[0]));
            let (Some(mut from), Some(to)) = (old.as_ref().and_then(end), end(styles)) else { continue };
            // The value that a way back goes to, and the part of the time that this way takes.
            let mut back: Option<(String, f64)> = None;
            let existing = self.motion.s.borrow().transitions.get(&(n, item.name.clone())).copied();
            if let Some(id) = existing {
                let same = self.motion.s.borrow().live.get(&id).is_some_and(|l| matches!(&l.kind, Kind::Transition { to: t, .. } if *t == to));
                if same {
                    continue;
                }
                // It goes on from what it shows. A way back takes as long as the way there took.
                if let Some(l) = self.motion.s.borrow().live.get(&id)
                    && let Some((value, done)) = l.now(now)
                {
                    if let Kind::Transition { to: end, from, part, .. } = &l.kind
                        && *from == to
                    {
                        back = Some((end.clone(), (done * part + 1.0 - part).abs().clamp(0.0, 1.0)));
                    }
                    from = value;
                }
                self.motion.s.borrow_mut().transitions.remove(&(n, item.name.clone()));
                self.motion_cancel(id)?;
            }
            // Two values with nothing between them: no transition.
            if from == to || bare_css::mix::mix(&item.name, &from, &to, 0.5, 0.5).is_none() {
                continue;
            }
            self.motion_start_transition(n, &item, from, to, back, now)?;
        }
        for (n, a) in begins {
            let known = self.motion.s.borrow().animations.get(&(n, a.name.clone())).copied();
            match known {
                Some(id) => id.map_or(Ok(()), |id| self.motion_pause(id, a.paused, now))?,
                None => {
                    let tracks = self.motion_tracks(it, n, &a, styles)?;
                    self.motion_start_animation(n, &a, tracks, now)?;
                }
            }
        }
        self.motion_script_tracks(it, styles)?;
        self.motion.s.borrow_mut().prev = Some(styles.map());
        Ok(())
    }

    /// The values of the animation `a` of `n`, with its direction and its fill mode. `styles`: the cascade of the page.
    fn motion_tracks(&self, it: &mut E::Vm, n: NodeId, a: &Anim, styles: &Rc<Styles>) -> R<E, (Vec<Track>, Way, Fill)> {
        let none = (Vec::new(), Way::default(), Fill::default());
        let Some(base) = styles.style(n) else { return Ok(none) };
        let word = |p: Property| base.pictures().find(p).and_then(|_| text_of(styles, base, p)).unwrap_or_default();
        let get = |p: Property| nth(&word(p), a.place).to_string();
        let (way, fill) = (get(Property::AnimationDirection), get(Property::AnimationFillMode));
        let way = Way { reverse: way.ends_with("reverse"), alternate: way.starts_with("alternate") };
        let fill = Fill { before: matches!(&*fill, "backwards" | "both"), after: matches!(&*fill, "forwards" | "both") };
        let ease = Ease::read(&get(Property::AnimationTimingFunction)).unwrap_or(Ease::EASE);
        let add = matches!(&*get(Property::AnimationComposition), "add" | "accumulate");
        let cache = self.computed.cache.borrow();
        let Some(built) = cache.as_ref() else { return Ok(none) };
        let steps: Vec<draw::Step> = built.rules.frames(&a.name).into_iter().map(|(at, text)| draw::step(at, text)).filter(|s| !s.text.is_empty()).collect();
        drop(cache);
        Ok((self.motion_steps(it, n, &steps, &ease, add)?.unwrap_or_default(), way, fill))
    }

    /// The values of `steps` on the element `n`. `None`: it has no style now.
    fn motion_steps(&self, it: &mut E::Vm, n: NodeId, steps: &[draw::Step], ease: &Ease, add: bool) -> R<E, Option<Vec<Track>>> {
        if steps.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let cache = self.computed.cache.borrow();
        let Some(built) = cache.as_ref() else { return Ok(None) };
        // The steps are styled in styles of their own: the ones of the page are in use.
        let mut own = self.motion.steps.borrow_mut();
        let doc = self.doc.borrow();
        let page = built.last[0].as_ref().map(|l| &l.2).filter(|s| s.keeps_cache());
        let own = own.get_or_insert_with(|| Rc::new(page.map_or_else(|| built.rules.compute_kept(&doc), |s| Styles::clone(s))));
        it.charge_o(steps.len() as u64 * 32)?;
        let texts: Vec<&str> = steps.iter().map(|s| &*s.text).collect();
        let Some(with) = Rc::get_mut(own).and_then(|s| built.rules.style_steps(&doc, s, n, &texts)) else { return Ok(None) };
        let base = own.style(n).expect("styled above");
        Ok(Some(draw::tracks(own, base, steps, &with, ease, add)))
    }

    /// `animation-play-state` of a running animation.
    fn motion_pause(&self, id: u64, paused: bool, now: f64) -> R<E, ()> {
        let next = {
            let mut s = self.motion.s.borrow_mut();
            let Some(l) = s.live.get_mut(&id).filter(|l| l.paused.is_some() != paused && !l.done && !l.by.own) else { return Ok(()) };
            match l.paused.take() {
                None => {
                    l.paused = Some(now);
                    return Ok(());
                }
                Some(at) => l.start += now - at,
            }
            (!l.started).then(|| l.due(START))
        };
        match next {
            Some(start) => self.schedule(start.max(now), Task::Motion(id, START)).map(|_| ()),
            None => self.motion_next_iteration(id),
        }
    }

    /// `None` at the bound: the caller ignores the transition or the animation. It does not run and fires no event, and the page goes on.
    fn motion_new(&self, live: Live) -> Option<u64> {
        let mut s = self.motion.s.borrow_mut();
        if s.live.len() + s.animations.len() >= MAX_LIVE {
            return None;
        }
        s.next += 1;
        let id = s.next;
        s.live.insert(id, live);
        Some(id)
    }

    fn motion_start_transition(&self, node: NodeId, item: &Item, from: String, to: String, back: Option<(String, f64)>, now: f64) -> R<E, ()> {
        let (start_value, part) = back.unwrap_or_else(|| (from.clone(), 1.0));
        let (dur_ms, delay_ms) = (item.dur as f64 / 1000.0 * part, item.delay as f64 / 1000.0);
        let delay_ms = if delay_ms < 0.0 { delay_ms * part } else { delay_ms };
        let tracks = vec![Track::between(&item.name, from, to.clone(), Ease::read(&item.ease).unwrap_or(Ease::EASE))];
        let start = now + delay_ms.max(0.0);
        let Some(id) = self.motion_new(Live { node, kind: Kind::Transition { name: item.name.clone(), to, from: start_value, part }, start: now + delay_ms, delay_ms, dur_ms, iter: 0, cancelled: false, tracks, way: Way::default(), fill: Fill::default(), paused: None, started: false, done: false, rate: 1.0, by: Default::default() }) else { return Ok(()) };
        self.motion.s.borrow_mut().transitions.insert((node, item.name.clone()), id);
        // `now` can be a little before the clock: the events come after the tasks that wait already.
        let clock = self.now_ms();
        self.schedule(clock, Task::Motion(id, RUN))?;
        self.schedule(start.max(clock), Task::Motion(id, START))?;
        self.schedule(now + delay_ms + dur_ms, Task::Motion(id, END))?;
        Ok(())
    }

    fn motion_start_animation(&self, node: NodeId, a: &Anim, (tracks, way, fill): (Vec<Track>, Way, Fill), now: f64) -> R<E, ()> {
        let (dur_ms, delay_ms) = (a.dur.max(0) as f64 / 1000.0, a.delay as f64 / 1000.0);
        let id = self.motion_new(Live { node, kind: Kind::Animation { name: a.name.clone(), dur_ms, count: a.count }, start: now + delay_ms, delay_ms, dur_ms, iter: 0, cancelled: false, tracks, way, fill, paused: a.paused.then_some(now), started: false, done: false, rate: 1.0, by: Default::default() });
        // An ignored animation is marked as finished, so that the next cascade does not make its tracks again.
        self.motion.s.borrow_mut().animations.insert((node, a.name.clone()), id);
        let Some(id) = id else { return Ok(()) };
        self.schedule((now + delay_ms.max(0.0)).max(self.now_ms()), Task::Motion(id, START))?;
        Ok(())
    }

    /// Mark `id` as cancelled and queue its `*cancel` event.
    fn motion_cancel(&self, id: u64) -> R<E, ()> {
        {
            let mut s = self.motion.s.borrow_mut();
            let by = s.step;
            let Some(l) = s.live.get_mut(&id) else { return Ok(()) };
            // It ended before this change, and its end event waits.
            if l.paused.is_none() && !l.done && !l.by.shell && l.due(END) <= by {
                return Ok(());
            }
            if l.done && !l.by.watched {
                s.live.remove(&id);
                return Ok(());
            }
            if l.cancelled {
                return Ok(());
            }
            l.cancelled = true;
        }
        self.schedule(self.now_ms(), Task::Motion(id, CANCEL))?;
        Ok(())
    }

    /// Queue what follows an animation's start or iteration: the next iteration, or the end.
    fn motion_next_iteration(&self, id: u64) -> R<E, ()> {
        let (at, step) = {
            let s = self.motion.s.borrow();
            let Some(l) = s.live.get(&id) else { return Ok(()) };
            let Kind::Animation { count, .. } = l.kind else { return Ok(()) };
            let k = l.iter + 1;
            let (at, step) = if l.rate > 0.0 && l.dur_ms > 0.0 && (count == INFINITE || (k as f64) < count as f64 / 1000.0) {
                (l.when(l.dur_ms * k as f64), if count == INFINITE { ITER_INFINITE } else { ITER })
            } else {
                (l.due(END), END)
            };
            // The end of a pause makes the task.
            if !at.is_finite() || l.paused.is_some_and(|p| p + 0.01 < at) {
                return Ok(());
            }
            (at, step)
        };
        self.schedule(at, Task::Motion(id, step)).map(|_| ())
    }

    /// Run one step of the task of a transition or an animation.
    pub(crate) fn motion_task(&self, it: &mut E::Vm, id: u64, step: u8) -> R<E, ()> {
        let _caller = crate::force::tag("motion task");
        self.motion.moved.set(true);
        if self.motion.s.borrow().live.get(&id).is_some_and(|l| matches!(l.kind, Kind::Script(_))) {
            return self.motion_script_end(it, id);
        }
        if step == END {
            // What ends now is over for a sample too.
            self.motion_time_is(self.now_ms());
        }
        // The element may be gone: the cascade finds it and cancels. That needs a change of the page, and the key says if there was one.
        // With no change the cascade would find nothing, and its sample of the animations would restyle all the animated elements: it is
        // due each 16 ms, so N start tasks at N elements cost N times that restyle. A read or a frame takes the sample.
        // The first task of a time looks for all the tasks of that time (`State::step`).
        let looked = {
            let s = self.motion.s.borrow();
            s.live.get(&id).is_none_or(|l| match step {
                RUN => l.start - l.delay_ms,
                START => l.start.max(l.start - l.delay_ms),
                END => l.due(END),
                _ => f64::INFINITY,
            } <= s.step)
        };
        if step != CANCEL && !looked {
            self.motion.s.borrow_mut().step = self.now_ms();
            if self.motion_key_changed(self.motion_key()) {
                match self.cascade_now(it) {
                    Err(Fault::Unsupported(_)) => {}
                    r => r.map(|_| ())?,
                }
            }
        }
        if step == CANCEL {
            let cut = self.motion.s.borrow_mut().live.get_mut(&id).and_then(|l| Some((l.node, l.kind.name().to_string(), l.by.cut.take()?.clamp(0.0, l.dur_ms))));
            if let Some((node, name, ms)) = cut {
                return self.motion_fire(it, node, "animationcancel", "animationName", &name, (ms * 1000.0).round() / 1e6);
            }
        }
        // An object whose last event is out hears of the cancel, and the page does not.
        if step == CANCEL && self.motion.s.borrow().live.get(&id).is_some_and(|l| l.cancelled && (l.done || l.by.shell)) {
            self.motion.s.borrow_mut().live.remove(&id);
            return self.motion_tell(it, id);
        }
        let mut watched = false;
        let (node, ty, name, elapsed, last) = {
            let mut s = self.motion.s.borrow_mut();
            let Some(l) = s.live.get_mut(&id) else { return Ok(()) };
            if l.done || l.by.shell || l.cancelled != (step == CANCEL) {
                return Ok(());
            }
            if !matches!(step, RUN | CANCEL) {
                // The task of a time before a pause: the end of the pause made a new one.
                let due = match step {
                    START | END => l.due(step),
                    _ => l.when(l.dur_ms * (l.iter + 1) as f64),
                };
                if l.paused.unwrap_or_else(|| self.now_ms()) + 0.01 < due || step == START && l.started {
                    return Ok(());
                }
                l.started = true;
            }
            let sec = |ms: f64| (ms / 1000.0 * 1e6).round() / 1e6 + 0.0;
            let active = |ms: f64| ms.clamp(0.0, l.dur_ms);
            watched |= l.by.watched && matches!(step, END | CANCEL);
            let back = l.rate < 0.0;
            match (&l.kind, step) {
                (Kind::Transition { name, .. }, RUN | START) => (l.node, if step == RUN { "transitionrun" } else { "transitionstart" }, name.clone(), sec(active(-l.delay_ms)), false),
                (Kind::Transition { name, .. }, END) => (l.node, "transitionend", name.clone(), sec(if back { active(-l.delay_ms) } else { l.dur_ms }), true),
                (Kind::Transition { name, .. }, CANCEL) => (l.node, "transitioncancel", name.clone(), sec(active(l.active(self.now_ms()))), true),
                (Kind::Animation { name, .. }, START) => (l.node, "animationstart", name.clone(), sec(if l.by.again { l.total() } else { active(-l.delay_ms) }), false),
                (Kind::Animation { name, .. }, ITER | ITER_INFINITE) => {
                    l.iter += 1;
                    (l.node, "animationiteration", name.clone(), sec(l.dur_ms * l.iter as f64), false)
                }
                (Kind::Animation { name, count, dur_ms }, END) => (l.node, "animationend", name.clone(), sec(if back { active(-l.delay_ms) } else { dur_ms * *count as f64 / 1000.0 }), true),
                (Kind::Animation { name, dur_ms, .. }, CANCEL) => (l.node, "animationcancel", name.clone(), sec(l.active(self.now_ms()).clamp(0.0, *dur_ms)), true),
                _ => return Ok(()),
            }
        };
        if watched {
            self.motion_tell(it, id)?;
        }
        let animation = ty.starts_with("animation");
        if last {
            let mut s = self.motion.s.borrow_mut();
            let key = (node, name.clone());
            let named = s.animations.get(&key) == Some(&Some(id));
            if named && step == END && s.live.get(&id).is_some_and(|l| l.by.watched || l.fill.after && !l.tracks.is_empty()) {
                // It shows its last value while the element has the name.
                s.live.get_mut(&id).expect("checked").done = true;
            } else if named {
                // It stays "finished" while the element has the name; a cancelled one is forgotten.
                if step == END {
                    s.animations.insert(key, None);
                } else {
                    s.animations.remove(&key);
                }
            } else if s.transitions.get(&key) == Some(&id) {
                s.transitions.remove(&key);
            }
            // Many end at one time. The first one takes a sample, which shows nothing of all that ended by then: the others have nothing to do.
            let gone = s.live.get(&id).is_some_and(|l| l.cancelled || s.sampled >= l.due(END));
            if !s.live.get(&id).is_some_and(|l| l.done) {
                s.live.remove(&id);
            }
            drop(s);
            if !gone {
                self.motion_sample(true);
            }
            let mut s = self.motion.s.borrow_mut();
            if s.told != s.sampled {
                s.told = s.sampled;
                drop(s);
                self.motion_look_again();
            }
        } else if animation {
            self.motion_next_iteration(id)?;
        }
        self.motion_fire(it, node, ty, if animation { "animationName" } else { "propertyName" }, &name, elapsed)?;
        // The `finish` event comes after the one of CSS.
        if watched { self.motion_tell(it, 0) } else { Ok(()) }
    }

    /// Tell the observers of the page that something moved. This is no change that starts or ends another animation: the next task needs no cascade
    /// of the page for it.
    fn motion_look_again(&self) {
        let seen = !self.motion_key_changed(self.motion_key());
        self.doc.borrow_mut().animation_ended();
        if seen {
            let key = self.motion_key();
            self.motion.s.borrow_mut().last_key = Some(key);
        }
    }

    fn motion_fire(&self, it: &mut E::Vm, n: NodeId, ty: &str, key: &str, name: &str, elapsed: f64) -> R<E, ()> {
        crate::browser_handlers::sync_path(self, n, ty);
        let listens = {
            let (doc, st) = (self.doc.borrow(), self.st.borrow());
            let on = |t: Target<E>| st.listeners.get(&t).is_some_and(|v| v.iter().any(|l| &*l.ty == ty));
            let mut cur = n;
            let mut found = on(Target::Node(cur));
            while let Some(p) = doc.parent(cur) {
                it.charge_o(1)?;
                cur = p;
                found |= on(Target::Node(cur));
            }
            found || (cur == doc.root() && on(Target::Window))
        };
        if !listens {
            return Ok(());
        }
        let i = usize::from(key != "animationName");
        let e = crate::browser_anim_event::build(self, it, i, ty, [true, false, false], name, elapsed, "")?;
        self.st.borrow_mut().events.get_mut(&e).expect("just made").trusted = true;
        self.dispatch(it, Target::Node(n), e).map(|_| ())
    }
}

// ------------------------------------------------------------------------------------------ arena reclaim (`browser_reclaim.rs`)

/// The nodes that running transitions and animations name.
pub(crate) fn held<E: Eng>(d: &Dom<E>, out: &mut Vec<NodeId>) {
    let s = d.motion.s.borrow();
    out.extend(s.live.values().map(|l| l.node));
    out.extend(s.transitions.keys().map(|k| k.0));
    out.extend(s.animations.keys().map(|k| k.0));
}
