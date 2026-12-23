//! `StorageEvent` (HTML Standard, Web storage): the class of the `storage` events that `browser_navigation_storage.rs` fires, and a
//! constructor for pages. Some React hooks fire `new StorageEvent(...)` on `window` after a write, and the page failed with a
//! `ReferenceError` without it.
//!
//! The interface is lazy (`browser_lazy.rs`). `key`, `oldValue`, `newValue`, `url` and `storageArea` are own read-only data properties of
//! the event, not prototype accessors (deviation, as `ErrorEvent`). No `initStorageEvent`.

use crate::eng::{Eng, Ops};
use crate::browser::*;
use crate::browser_scoped::*;
use bare_js_api::{Args, HostFn, Local, Type};

const NAME: &str = "StorageEvent";

#[cold]
#[inline(never)]
fn ensure<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, [E::Obj; 2]> {
    if let Some(o) = d.hh.storage.get() {
        return Ok(o);
    }
    let proto = d.obj(it, d.p().event)?;
    let f = d.add_fn_s_obj(it, ctor, NAME, 1, HostFn::Ctor)?;
    let (kp, kc) = (d.key(it, "prototype")?, d.key(it, "constructor")?);
    it.define_data(f, kp, E::obj_raw(proto), false, false, false)?;
    it.define_data(proto, kc, E::obj_raw(f), true, false, true)?;
    crate::browser_lazy::tag(d, it, proto, NAME)?;
    d.hh.storage.set(Some([proto, f]));
    Ok([proto, f])
}

fn ensure_unit<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, ()> {
    ensure(d, it).map(|_| ())
}

crate::browser_lazy::lazy_global!(lazy_storage, "StorageEvent", ensure_unit, |d| d.hh.storage.get().expect("made")[1]);

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    table!(lazy = [
        Row::both(1, "StorageEvent", lazy_storage),
    ]);
    let g = s.global();
    d.install_rows(s, &[g], &lazy::T::<E>::V)
}

/// A new `StorageEvent` of type `ty`. `vals`: `key`, `oldValue`, `newValue`, `url` and `storageArea`.
pub(crate) fn build<E: Eng>(d: &Dom<E>, it: &mut E::Vm, ty: &str, flags: [bool; 3], vals: [E::Raw; 5]) -> R<E, E::Obj> {
    let [proto, _] = ensure(d, it)?;
    let ev = d.new_event_proto(it, ty, flags[0], flags[1], flags[2], proto)?;
    for (k, v) in ["key", "oldValue", "newValue", "url", "storageArea"].into_iter().zip(vals) {
        let k = d.key(it, k)?;
        it.define_data(ev, k, v, false, true, true)?;
    }
    Ok(ev)
}

fn ctor<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    if a.is_empty() {
        return Err(s.type_error("Failed to construct 'StorageEvent': 1 argument required, but only 0 present."));
    }
    let ty = d.arg_str_s(s, a, 0)?;
    let init = arg_s::<E>(s, a, 1);
    let mut flags = [false; 3];
    // `key`, `oldValue` and `newValue` are `DOMString?` (default null), `url` is a `DOMString` (default "").
    let mut text: [Option<String>; 4] = [None, None, None, Some(String::new())];
    let mut area = None;
    if is_object::<E>(s, init) {
        for (i, n) in ["bubbles", "cancelable", "composed"].into_iter().enumerate() {
            flags[i] = crate::browser_events::init_flag_s::<E>(s, init, n)?;
        }
        for (i, key) in ["key", "oldValue", "newValue", "url"].into_iter().enumerate() {
            let v = s.get_str(init, key)?;
            match s.type_of(v) {
                Type::Undefined => {}
                Type::Null if i < 3 => {}
                _ => text[i] = Some(d.string_arg_s(s, v)?),
            }
        }
        let v = s.get_str(init, "storageArea")?;
        if !is_nullish::<E>(s, v) {
            match obj_id::<E>(s, v).filter(|&o| d.storage_area(o).is_some()) {
                Some(o) => area = Some(o),
                None => return Err(s.type_error("Failed to construct 'StorageEvent': Failed to read the 'storageArea' property from 'StorageEventInit': Failed to convert value to 'Storage'.")),
            }
        }
    } else if !is_nullish::<E>(s, init) {
        return Err(s.type_error("Failed to construct 'StorageEvent': The provided value is not of type 'StorageEventInit'."));
    }
    let ev = old::<E, _>(s, |it| {
        let mut vals = [E::null(); 5];
        for (i, t) in text.iter().enumerate() {
            if let Some(t) = t {
                vals[i] = d.js_str(it, t)?;
            }
        }
        vals[4] = area.map_or(E::null(), E::obj_raw);
        build(d, it, &ty, flags, vals)
    })?;
    Ok(d.obj_local(s, ev))
}
