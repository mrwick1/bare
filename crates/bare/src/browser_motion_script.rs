//! The animations of a script (`element.animate()`, Web Animations 1). `shims/animation.js` keeps the objects, the promises and the time of
//! each one; here is what they show (design: `docs/internal/design-web-animations.md`).
//!
//! - The shim gives a copy of the time line at each change: a start and a rate, or the time at which it holds. Nothing runs between two changes:
//!   the value is found at a look (`browser_motion_draw.rs`), and one task (`Task::Motion`) tells the shim about the end.
//! - The steps become values at the first look after the call, with the ones of all others that started since the last look: one cascade for all.
//!
//! Gaps: no pseudo-element; the value of the element under an animation is the one at that first look.

use super::{Dom, END, Eng, Fill, Kind, Live, NodeId, R, Styles, Task, Way, draw};
use crate::browser_scoped::*;
use crate::eng::Ops;
use bare_css::mix::Ease;
use bare_js_api::{Args, Local, Persistent, Type};
use std::rc::Rc;

pub(crate) struct Script {
    /// Its steps: the place and the declarations.
    steps: Vec<draw::Step>,
    /// `steps` are the tracks of the entry.
    ready: bool,
    start: Option<f64>,
    pub(super) hold: Option<f64>,
    rate: f64,
    delay: f64,
    end_delay: f64,
    dur: f64,
    count: f64,
    from: f64,
    way: Way,
    fill: Fill,
    ease: Ease,
    /// The task of the end.
    task: Option<(u64, u64)>,
}

impl Script {
    fn active(&self) -> f64 {
        if self.dur == 0.0 || self.count == 0.0 { 0.0 } else { self.dur * self.count }
    }

    /// The "end time" of the effect.
    pub(super) fn end(&self) -> f64 {
        (self.delay + self.active() + self.end_delay).max(0.0)
    }

    /// The "transformed progress" at the time `now` of the page. `None`: it shows nothing.
    pub(super) fn place(&self, now: f64) -> Option<f64> {
        let local = self.hold.or_else(|| self.start.map(|s| (now - s) * self.rate))?;
        let (active, end) = (self.active(), self.end());
        let (first, last) = (self.delay.clamp(0.0, end), (self.delay + active).clamp(0.0, end));
        let before = local < first || self.rate < 0.0 && local == first;
        let after = !before && (local > last || self.rate >= 0.0 && local == last);
        if before && !self.fill.before || after && !self.fill.after {
            return None;
        }
        let t = if before { 0.0 } else { (local - self.delay).clamp(0.0, active) };
        let all = self.from + if self.dur > 0.0 { t / self.dur } else if before { 0.0 } else { self.count };
        let mut part = if all.is_finite() { all.fract() } else { self.from.fract() };
        // The end of an iteration, not the start of one more.
        if part == 0.0 && !before && t == active && self.count != 0.0 {
            part = 1.0;
        }
        let round = if part == 1.0 { all.floor() - 1.0 } else { all.floor() };
        let back = self.way.reverse != (self.way.alternate && round % 2.0 == 1.0);
        Some(self.ease.at(if back { 1.0 - part } else { part }))
    }

    /// When the page time reaches the end that it runs to.
    fn due(&self) -> Option<f64> {
        let start = self.start.filter(|_| self.hold.is_none() && self.rate != 0.0)?;
        Some(if self.rate > 0.0 { start + self.end() / self.rate } else { start }).filter(|t| t.is_finite())
    }
}

/// `wa(op, ...)` of the shim. 0: make or change an entry, gives its number (0: too many). 1: drop one. 2: the time of the page. 3: the values of
/// one now, as a list of names and values. 4: is this a timing function? 5: its value at a progress. 6 to 10: `browser_motion_list.rs`.
pub(crate) fn host<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let mut num = |i: usize| match a.get(i) {
        Some(v) if matches!(s.type_of(v), Type::Number) => s.to_number(v).unwrap_or(f64::NAN),
        _ => f64::NAN,
    };
    let (op, id) = (num(0) as u8, num(1) as u64);
    match op {
        0 => {
            let some = |x: f64| (!x.is_nan()).then_some(x);
            let (start, hold, rate) = (some(num(4)), some(num(5)), num(6));
            let (delay, end_delay, dur, count, from, flags) = (num(7), num(8), num(9), num(10), num(11), num(12) as u8);
            let el = arg_s::<E>(s, a, 2);
            let node = d.el_s(s, el)?;
            let v = arg_s::<E>(s, a, 3);
            let steps = if matches!(s.type_of(v), Type::String) { Some(d.string_arg_s(s, v)?) } else { None };
            let ease = Ease::read(&d.arg_str_s(s, a, 13)?).unwrap_or(Ease::Line(vec![(0.0, 0.0), (1.0, 1.0)]));
            // Each step: its place, `\u{2}`, its declarations, `\u{1}`.
            let steps = steps.map(|t| t.split_terminator('\u{1}').filter_map(|p| p.split_once('\u{2}')).map(|(at, text)| draw::step(at.parse().unwrap_or(0.0), text)).collect::<Vec<_>>());
            s.charge(steps.as_ref().map_or(0, Vec::len) as u64 * 8 + 1)?;
            let way = Way { reverse: flags & 1 != 0, alternate: flags & 2 != 0 };
            let fill = Fill { before: flags & 4 != 0, after: flags & 8 != 0 };
            let new = Script { steps: Vec::new(), ready: false, start, hold, rate, delay, end_delay, dur, count, from, way, fill, ease, task: None };
            let n = old::<E, _>(s, |_| d.motion_script_set(id, node, steps, new))?;
            Ok(s.number(n as f64))
        }
        1 => {
            d.motion_script_drop(id);
            Ok(s.undefined())
        }
        2 => Ok(s.number(d.motion_time())),
        3 => {
            old::<E, _>(s, |it| d.cascade_now(it).map(|_| ()))?;
            let now = d.motion_time();
            let values = d.motion.s.borrow().live.get(&id).map(|l| l.values(now)).unwrap_or_default();
            let mut out = Vec::new();
            for (name, value) in values {
                out.push(d.js_str_s(s, &name)?);
                out.push(d.js_str_s(s, &value)?);
            }
            s.new_array(&out)
        }
        6.. => {
            let rest = [num(2), num(3), num(4), num(5)];
            super::list::host(d, s, a, op, id, &rest)
        }
        5 => {
            let p = num(2);
            let v = Ease::read(&d.arg_str_s(s, a, 1)?).map_or(p, |e| e.at(p));
            Ok(s.number(v))
        }
        _ => {
            let ok = Ease::read(&d.arg_str_s(s, a, 1)?).is_some();
            Ok(s.boolean(ok))
        }
    }
}

impl<E: Eng> Dom<E> {
    pub(crate) fn motion_fires(&self, f: Persistent) {
        self.motion.s.borrow_mut().fire = Some(f);
    }

    /// Does a transition or an animation live? A read of one element then needs the cascade of the page.
    pub(crate) fn motion_lives(&self) -> bool {
        let s = self.motion.s.borrow();
        !s.live.is_empty() || !s.shown.is_empty()
    }

    fn motion_script_set(&self, id: u64, node: NodeId, steps: Option<Vec<draw::Step>>, mut new: Script) -> R<E, u64> {
        let old = self.motion.s.borrow_mut().live.get_mut(&id).and_then(|l| match &mut l.kind {
            Kind::Script(s) => Some((std::mem::take(&mut s.steps), s.ready, s.task.take())),
            _ => None,
        });
        let known = old.is_some();
        let (was, ready, task) = old.unwrap_or_default();
        if let Some(k) = task {
            self.unschedule(k);
        }
        new.ready = ready && steps.is_none();
        new.steps = steps.unwrap_or(was);
        let (due, fresh) = (new.due(), !new.ready);
        let id = if known {
            let mut s = self.motion.s.borrow_mut();
            let l = s.live.get_mut(&id).expect("known");
            if fresh {
                l.tracks.clear();
            }
            l.node = node;
            l.kind = Kind::Script(Box::new(new));
            id
        } else {
            let live = Live { node, kind: Kind::Script(Box::new(new)), start: 0.0, delay_ms: 0.0, dur_ms: 0.0, iter: 0, cancelled: false, tracks: Vec::new(), way: Way::default(), fill: Fill::default(), paused: None, started: true, done: false, rate: 1.0, by: Default::default() };
            let Some(id) = self.motion_new(live) else { return Ok(0) };
            id
        };
        if let Some(due) = due {
            let key = self.schedule(due.max(self.now_ms()), Task::Motion(id, END))?;
            if let Some(Live { kind: Kind::Script(s), .. }) = self.motion.s.borrow_mut().live.get_mut(&id) {
                s.task = Some(key);
            }
        }
        let mut s = self.motion.s.borrow_mut();
        s.stale = true;
        self.motion.moved.set(true);
        if fresh {
            // The next look finds the values of the steps. Under what the element shows now they need its own values: `motion_seen` looks at those.
            if s.shown.contains(&node) {
                s.last_key = None;
            } else {
                s.fresh = true;
            }
        }
        Ok(id)
    }

    fn motion_script_drop(&self, id: u64) {
        let Some(l) = self.motion.s.borrow_mut().live.remove(&id) else { return };
        if let Kind::Script(s) = l.kind
            && let Some(k) = s.task
        {
            self.unschedule(k);
        }
        self.motion.s.borrow_mut().stale = true;
        self.motion.moved.set(true);
        self.motion_look_again();
    }

    /// The time of the end came: the shim settles the promise, sends the event and gives the new time line.
    pub(super) fn motion_script_end(&self, it: &mut E::Vm, id: u64) -> R<E, ()> {
        self.motion_time_is(self.now_ms());
        let f = {
            let mut s = self.motion.s.borrow_mut();
            if let Some(Live { kind: Kind::Script(l), .. }) = s.live.get_mut(&id) {
                l.task = None;
            }
            s.stale = true;
            self.motion.moved.set(true);
            s.fire.as_ref().map(|f| it.persistent_value(f))
        };
        self.motion_look_again();
        let Some(f) = f else { return Ok(()) };
        it.call_o(f, E::undef(), &[E::num(id as f64)]).map(|_| ())
    }

    /// After a cascade of a page that did not change: is there a new animation to look at?
    pub(crate) fn motion_script_new(&self, it: &mut E::Vm, styles: &Rc<Styles>) -> R<E, bool> {
        if !std::mem::take(&mut self.motion.s.borrow_mut().fresh) {
            return Ok(false);
        }
        self.motion.steps.borrow_mut().take();
        self.motion_script_tracks(it, styles)?;
        self.motion.steps.borrow_mut().take();
        Ok(true)
    }

    /// Find the values of the steps of the animations that started since the last look. `styles`: the cascade of the page.
    pub(super) fn motion_script_tracks(&self, it: &mut E::Vm, styles: &Rc<Styles>) -> R<E, ()> {
        let mut new: Vec<(u64, NodeId, Vec<draw::Step>)> = Vec::new();
        for (id, l) in &mut self.motion.s.borrow_mut().live {
            if let Kind::Script(s) = &mut l.kind
                && !s.ready
                && styles.style(l.node).is_some()
            {
                new.push((*id, l.node, std::mem::take(&mut s.steps)));
            }
        }
        new.sort_unstable_by_key(|n| n.0);
        for (id, node, steps) in new {
            let tracks = self.motion_steps(it, node, &steps, &Ease::Line(vec![(0.0, 0.0), (1.0, 1.0)]), false)?;
            if let Some(Live { kind: Kind::Script(s), tracks: t, .. }) = self.motion.s.borrow_mut().live.get_mut(&id) {
                s.steps = steps;
                s.ready = tracks.is_some();
                *t = tracks.unwrap_or_default();
            }
        }
        Ok(())
    }
}
