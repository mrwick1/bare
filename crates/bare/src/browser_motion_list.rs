//! The CSS transitions and animations as objects of the page (`getAnimations()`, css-transitions-2, css-animations-2). `shims/css_animation.js` makes
//! the `CSSTransition` and `CSSAnimation` objects.
//!
//! - The entry stays the one that the page sees: its start, its rate and its pause are here, and the shim asks for them at each read. A script that
//!   moves the entry gives a new time line (`motion_put`). The events of the entry follow it.
//! - The host tells the shim about an end or a cancel only for an entry that has an object (`By::watched`). A page that never asks pays nothing.
//! - A script that cancels an animation, or changes its effect, takes it over: the entry stays as a shell with no values and no events, so that
//!   the element does not start it again, and so that the shim hears when the element drops the name.
//!
//! Gaps: after a change of the effect the entry fires no CSS event; no `animationiteration` when it runs backwards.

use super::{CANCEL, Dom, END, Eng, Kind, Live, NodeId, R, START, Task, after};
use crate::browser_scoped::*;
use crate::eng::Ops;
use bare_css::grid::Grid;
use bare_css::motion::{INFINITE, Motion};
use bare_css::values::{Property, Value as Cv};
use bare_js_api::{Args, Local, Type};
use std::collections::HashMap;

/// What a script did with the entry.
#[derive(Clone, Copy, Default)]
pub(super) struct By {
    /// It has an object.
    pub watched: bool,
    /// A script played or paused it: `animation-play-state` does not count any more.
    pub own: bool,
    /// The object shows itself, or was cancelled: the entry only waits for the element to drop the name, or for a script to play it again.
    pub shell: bool,
    /// It starts again after its end.
    pub again: bool,
    /// A script cancelled it: the time that its event tells.
    pub cut: Option<f64>,
}

impl Live {
    /// The time in the active phase at the time `now` of the page.
    pub(super) fn active(&self, now: f64) -> f64 {
        (self.paused.unwrap_or(now) - self.start) * self.rate
    }

    /// The time of the page at the time `at` of the active phase.
    pub(super) fn when(&self, at: f64) -> f64 {
        self.start + at / self.rate
    }

    /// When the active phase starts (`START`) or ends. Backwards it starts at its end.
    pub(super) fn due(&self, step: u8) -> f64 {
        if (step == START) == (self.rate > 0.0) { self.start } else { self.when(self.total()) }
    }

    /// "Relevant": it shows something, or will.
    fn relevant(&self, now: f64) -> bool {
        let t = self.active(now);
        !self.cancelled && !self.by.shell && (self.place(now).is_some() || if self.rate > 0.0 { t < 0.0 } else { t >= self.total() })
    }
}

/// The ops of `wa` for the CSS entries. 6: the relevant ones (of one element), as a list of numbers and elements. 7: the start and the hold time of
/// one; undefined: cancelled. 8: a new time line. 9: take it over (1: as a cancel). 10: its name, its timing and its keyframes.
pub(super) fn host<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, a: Args<'s>, op: u8, id: u64, num: &[f64; 4]) -> Res<'s, Local<'s>> {
    if op < 8 && d.motion_key_changed(d.motion_key()) {
        old::<E, _>(s, |it| d.cascade_now(it).map(|_| ()))?;
    }
    let mut out = Vec::new();
    match op {
        6 => {
            let el = arg_s::<E>(s, a, 1);
            let of = if matches!(s.type_of(el), Type::Undefined) { None } else { Some(d.el_s(s, el)?) };
            for (id, node) in old::<E, _>(s, |it| d.motion_list(it, of))? {
                out.push(s.number(id as f64));
                out.push(d.wrap_s(s, node)?);
            }
        }
        7 => {
            let found = d.motion.s.borrow().live.get(&id).filter(|l| !l.cancelled).map(|l| (l.when(-l.delay_ms), l.paused.map(|p| l.active(p) + l.delay_ms)));
            let Some((start, hold)) = found else { return Ok(s.undefined()) };
            out = match hold {
                Some(h) => vec![s.null(), s.number(h)],
                None => vec![s.number(start), s.null()],
            };
        }
        8 => {
            let [start, hold, rate, own] = *num;
            old::<E, _>(s, |_| d.motion_put(id, start, hold, rate, own == 1.0))?;
            return Ok(s.undefined());
        }
        9 => {
            old::<E, _>(s, |_| d.motion_take(id, num[0] == 1.0))?;
            return Ok(s.undefined());
        }
        _ => {
            let mut text = Vec::new();
            {
                let mut st = d.motion.s.borrow_mut();
                let Some(l) = st.live.get_mut(&id) else { return Ok(s.undefined()) };
                l.by.watched = true;
                let flags = u8::from(l.way.reverse) | u8::from(l.way.alternate) << 1 | u8::from(l.fill.before) << 2 | u8::from(l.fill.after) << 3;
                let (kind, name, count, ease) = match &l.kind {
                    Kind::Transition { name, .. } => (0.0, name.clone(), 1.0, l.tracks.first().map(|t| t.points[0].2.text())),
                    Kind::Animation { name, count, .. } => (1.0, name.clone(), if *count == INFINITE { f64::INFINITY } else { *count as f64 / 1000.0 }, None),
                    Kind::Script(_) => return Ok(s.undefined()),
                };
                out.extend([kind, l.delay_ms, l.dur_ms, count, f64::from(flags)].map(|n| s.number(n)));
                let own = ease.is_none();
                text.extend([name, ease.unwrap_or_else(|| "linear".into())]);
                for t in &l.tracks {
                    for (i, (at, value, e)) in t.points.iter().enumerate() {
                        let implied = i == 0 && t.implied[0] || i + 1 == t.points.len() && t.implied[1];
                        text.extend([at.to_string(), if own { e.text() } else { "linear".into() }, if implied { "replace" } else { "auto" }.into(), t.name.clone(), value.clone()]);
                    }
                }
            }
            s.charge(text.len() as u64)?;
            for t in text {
                out.push(d.js_str_s(s, &t)?);
            }
        }
    }
    s.new_array(&out)
}

impl<E: Eng> Dom<E> {
    /// The relevant transitions and animations in composite order: the transitions as they started, then the animations as the elements and
    /// their names come.
    fn motion_list(&self, it: &mut E::Vm, of: Option<NodeId>) -> R<E, Vec<(u64, NodeId)>> {
        let now = self.motion_time();
        let s = self.motion.s.borrow();
        let (mut moves, mut runs) = (Vec::new(), Vec::new());
        for (id, l) in s.live.iter().filter(|(_, l)| of.is_none_or(|n| n == l.node) && l.relevant(now)) {
            match &l.kind {
                Kind::Transition { .. } => moves.push((*id, l.node)),
                Kind::Animation { name, .. } => runs.push((*id, l.node, &**name)),
                Kind::Script(_) => {}
            }
        }
        it.charge_o((s.live.len() + moves.len() + runs.len()) as u64)?;
        moves.sort_unstable_by_key(|m| m.0);
        let mut rank: HashMap<NodeId, usize> = HashMap::new();
        if runs.iter().any(|r| r.1 != runs[0].1) {
            let doc = self.doc.borrow();
            let mut next = Some(doc.root());
            while let Some(n) = next {
                it.charge_o(1)?;
                rank.insert(n, rank.len());
                next = doc.children(n).next().or_else(|| after(&doc, n));
            }
        }
        let prev = s.prev.as_ref();
        let place = |r: &(u64, NodeId, &str)| prev.and_then(|p| p.style(r.1)).and_then(|st| match st.get(Property::AnimationName) {
            Cv::Grid(i) => match prev.and_then(|p| p.grid(i)) {
                Some(Grid::Motion(Motion::Names(l))) => l.iter().position(|n| n == r.2),
                _ => None,
            },
            _ => None,
        });
        runs.sort_by_cached_key(|r| (rank.get(&r.1).copied(), place(r), r.0));
        Ok(moves.into_iter().chain(runs.iter().map(|r| (r.0, r.1))).collect())
    }

    /// A script gave the entry `id` a new time line: its start, or the time `hold` at which it stands.
    fn motion_put(&self, id: u64, start: f64, hold: f64, rate: f64, own: bool) -> R<E, ()> {
        let now = self.motion_time();
        let (begin, end) = {
            let s = &mut *self.motion.s.borrow_mut();
            let Some(l) = s.live.get_mut(&id).filter(|l| !l.cancelled) else { return Ok(()) };
            s.stale = true;
            self.motion.moved.set(true);
            l.rate = if rate == 0.0 { 1.0 } else { rate };
            l.paused = (!hold.is_nan()).then_some(now);
            l.start = if hold.is_nan() { start } else { now - hold / l.rate } + l.delay_ms / l.rate;
            l.by.own = own;
            // It ended, and it still is at its end: nothing happens.
            if l.done && !l.by.shell && if l.rate > 0.0 { l.active(now) >= l.total() } else { l.active(now) <= 0.0 } {
                return Ok(());
            }
            l.by.again = std::mem::take(&mut l.done) || l.by.again && !l.started;
            if std::mem::take(&mut l.by.shell) || l.by.again {
                l.started = false;
            }
            if let Kind::Animation { count, .. } = l.kind {
                let last = if count == INFINITE { f64::MAX } else { (count as f64 / 1000.0).ceil() - 1.0 };
                let iter = if l.dur_ms > 0.0 { (l.active(now) / l.dur_ms + 1e-9).floor().min(last).max(0.0) as i64 } else { 0 };
                // A later iteration: the page gets the event of the last one that began.
                l.iter = iter - i64::from(l.started && iter > l.iter);
            }
            // A pause: only what is due already.
            let soon = |step: u8| Some(l.due(step).max(now)).filter(|t| t.is_finite() && l.paused.is_none_or(|p| *t <= p + 0.01));
            ((!l.started).then(|| soon(START)), matches!(l.kind, Kind::Transition { .. }).then(|| soon(END)))
        };
        if begin.is_none() && end.is_none() {
            return self.motion_next_iteration(id);
        }
        for (at, step) in [(begin.flatten(), START), (end.flatten(), END)] {
            if let Some(at) = at {
                self.schedule(at.max(self.now_ms()), Task::Motion(id, step))?;
            }
        }
        Ok(())
    }

    /// The object of `id` shows itself from now on. `cancel`: the script cancelled it, and the page gets the event.
    fn motion_take(&self, id: u64, cancel: bool) -> R<E, ()> {
        let transition = {
            let now = self.motion_time();
            let s = &mut *self.motion.s.borrow_mut();
            let Some(l) = s.live.get_mut(&id).filter(|l| !l.cancelled) else { return Ok(()) };
            s.stale = true;
            self.motion.moved.set(true);
            let ended = l.done;
            let cut = l.active(now);
            let transition = if let Kind::Transition { name, .. } = &l.kind {
                s.transitions.remove(&(l.node, name.clone()));
                true
            } else {
                if !cancel {
                    l.tracks.clear();
                } else if l.started && !ended {
                    l.by.cut = Some(cut);
                }
                l.by.shell = true;
                l.by.own = true;
                false
            };
            if transition && !cancel {
                s.live.remove(&id);
            }
            transition
        };
        self.motion_look_again();
        match (cancel, transition) {
            (true, true) => self.motion_cancel(id),
            (true, false) => self.schedule(self.now_ms(), Task::Motion(id, CANCEL)).map(|_| ()),
            _ => Ok(()),
        }
    }

    /// Give `shims/animation.js` the function of `shims/css_animation.js`.
    pub(crate) fn motion_css(&self, it: &mut E::Vm, css: E::Raw) -> R<E, ()> {
        let f = self.motion.s.borrow().fire.as_ref().map(|f| it.persistent_value(f));
        f.map_or(Ok(()), |f| it.call_o(f, E::undef(), &[E::num(0.0), css]).map(|_| ()))
    }

    /// Tell the shim that the entry `id` ended or was cancelled. 0: the CSS event is out, so the `finish` event can go.
    pub(super) fn motion_tell(&self, it: &mut E::Vm, id: u64) -> R<E, ()> {
        let f = self.motion.s.borrow().fire.as_ref().map(|f| it.persistent_value(f));
        let Some(f) = f else { return Ok(()) };
        it.call_o(f, E::undef(), &[E::num(id as f64)])?;
        // The promise comes before the CSS event.
        it.host_checkpoint().map(|_| ())
    }
}
