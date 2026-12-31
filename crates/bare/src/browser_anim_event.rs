//! `AnimationEvent` (CSS Animations) and `TransitionEvent` (CSS Transitions): the events of `browser_motion.rs`, and constructors for
//! pages. YouTube's app script reads `AnimationEvent`.
//!
//! The interfaces are lazy (`browser_lazy.rs`). `animationName` or `propertyName`, `elapsedTime` and `pseudoElement` are own read-only data
//! properties of the event, not prototype accessors (deviation, as `ErrorEvent`). `animation` is there only when the constructor gets one.

use crate::eng::{Eng, Ops};
use crate::browser::*;
use crate::browser_scoped::*;
use bare_js_api::{Args, HostFn, Local, Type};

const NAMES: [&str; 2] = ["AnimationEvent", "TransitionEvent"];
const KEYS: [&str; 2] = ["animationName", "propertyName"];

#[cold]
#[inline(never)]
fn ensure<E: Eng>(d: &Dom<E>, it: &mut E::Vm, i: usize) -> R<E, [E::Obj; 2]> {
    if let Some(o) = d.hh.anim[i].get() {
        return Ok(o);
    }
    let proto = d.obj(it, d.p().event)?;
    let f = d.add_fn_s_obj(it, if i == 0 { ctor::<0, _> } else { ctor::<1, _> }, NAMES[i], 1, HostFn::Ctor)?;
    let (kp, kc) = (d.key(it, "prototype")?, d.key(it, "constructor")?);
    it.define_data(f, kp, E::obj_raw(proto), false, false, false)?;
    it.define_data(proto, kc, E::obj_raw(f), true, false, true)?;
    crate::browser_lazy::tag(d, it, proto, NAMES[i])?;
    d.hh.anim[i].set(Some([proto, f]));
    Ok([proto, f])
}

fn ensure_anim<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, ()> {
    ensure(d, it, 0).map(|_| ())
}

fn ensure_trans<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, ()> {
    ensure(d, it, 1).map(|_| ())
}

crate::browser_lazy::lazy_global!(lazy_anim, "AnimationEvent", ensure_anim, |d| d.hh.anim[0].get().expect("made")[1]);
crate::browser_lazy::lazy_global!(lazy_trans, "TransitionEvent", ensure_trans, |d| d.hh.anim[1].get().expect("made")[1]);

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    table!(lazy = [
        Row::both(1, "AnimationEvent", lazy_anim),
        Row::both(1, "TransitionEvent", lazy_trans),
    ]);
    let g = s.global();
    d.install_rows(s, &[g], &lazy::T::<E>::V)
}

/// A new event of type `ty`: an `AnimationEvent` (`i` = 0) or a `TransitionEvent` (1).
pub(crate) fn build<E: Eng>(d: &Dom<E>, it: &mut E::Vm, i: usize, ty: &str, flags: [bool; 3], name: &str, elapsed: f64, pseudo: &str) -> R<E, E::Obj> {
    let [proto, _] = ensure(d, it, i)?;
    let ev = d.new_event_proto(it, ty, flags[0], flags[1], flags[2], proto)?;
    let (n, p) = (d.js_str(it, name)?, d.js_str(it, pseudo)?);
    for (k, v) in [(KEYS[i], n), ("elapsedTime", E::num(elapsed)), ("pseudoElement", p)] {
        let k = d.key(it, k)?;
        it.define_data(ev, k, v, false, true, true)?;
    }
    Ok(ev)
}

fn ctor<'s, const I: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    if a.is_empty() {
        return Err(s.type_error(&format!("Failed to construct '{}': 1 argument required, but only 0 present.", NAMES[I])));
    }
    let ty = d.arg_str_s(s, a, 0)?;
    let init = arg_s::<E>(s, a, 1);
    let (mut flags, mut name, mut elapsed, mut pseudo) = ([false; 3], String::new(), 0.0, String::new());
    if is_object::<E>(s, init) {
        for (i, n) in ["bubbles", "cancelable", "composed"].into_iter().enumerate() {
            flags[i] = crate::browser_events::init_flag_s::<E>(s, init, n)?;
        }
        for (key, out) in [(KEYS[I], &mut name), ("pseudoElement", &mut pseudo)] {
            let v = s.get_str(init, key)?;
            if s.type_of(v) != Type::Undefined {
                *out = d.string_arg_s(s, v)?;
            }
        }
        let v = s.get_str(init, "elapsedTime")?;
        if s.type_of(v) != Type::Undefined {
            elapsed = s.to_number(v)?;
            if !elapsed.is_finite() {
                return Err(s.type_error(&format!("Failed to construct '{}': The provided double value is non-finite.", NAMES[I])));
            }
        }
    } else if !is_nullish::<E>(s, init) {
        return Err(s.type_error(&format!("The provided value is not of type '{}Init'.", NAMES[I])));
    }
    let ev = old::<E, _>(s, |it| build(d, it, I, &ty, flags, &name, elapsed, &pseudo))?;
    let ev = d.obj_local(s, ev);
    if is_object::<E>(s, init) {
        let v = s.get_str(init, "animation")?;
        if is_object::<E>(s, v) {
            s.set_str(ev, "animation", v)?;
        }
    }
    Ok(ev)
}
