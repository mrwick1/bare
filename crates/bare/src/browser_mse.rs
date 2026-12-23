//! `MediaSource` (Media Source Extensions), part 1: the object, its state and the attachment to a media element
//! (`docs/internal/design-media.md`, step 6).
//!
//! - `new MediaSource()` is `closed`. `URL.createObjectURL(ms)` gives a `blob:` URL (`browser_web.rs`). A media element whose source is that
//!   URL attaches the object after `loadstart` (`browser_media.rs`, `start`): the state is `open` and a task fires `sourceopen`.
//! - A new load of the element detaches it: `closed`, `duration` NaN, a task fires `sourceclose`.
//! - `duration` can be set only while `open`. `endOfStream()` makes it `ended` and fires `sourceended`.
//! - `MediaSource.isTypeSupported(type)` is true when the container and the codecs are known and FFmpeg 9 loads (`bare_media::mime`).
//! - `SourceBuffer` is in `browser_mse_buffer.rs`. Not yet: `sourceBuffers`, `activeSourceBuffers`, `setLiveSeekableRange`.
//!
//! GC: a `MediaSource`, a `SourceBuffer` and a `TimeRanges` with data have `Owner::Mse`. A queued event task roots its object. An attached
//! object is a root of its element. The `SourceBuffer`s of a live `MediaSource` are roots.

use crate::browser::*;
use crate::browser_handlers::{handler_get, handler_set};
use crate::browser_scheduler::Task;
use crate::browser_scoped::*;
use crate::browser_sources::Roots;
use crate::eng::Eng;
use bare_js_api::{Args, Attrs, HostFn, Intrinsic, Local, Type};
use std::cell::{Cell, RefCell};

/// The events of `MediaSource` (0 to 2) and `SourceBuffer` (3 to 7). The index is the step of `Task::Mse`.
pub(crate) const TYPES: [&str; 8] = ["sourceopen", "sourceended", "sourceclose", "updatestart", "update", "updateend", "error", "abort"];
pub(crate) const OPEN: u8 = 0;
pub(crate) const ENDED: u8 = 1;
const CLOSE: u8 = 2;
/// `readyState`, by the index of `TYPES` (`sourceclose` gives `closed`).
const STATES: [&str; 3] = ["open", "ended", "closed"];

pub(crate) struct Ms<E: Eng> {
    /// An index of `STATES`.
    pub state: u8,
    pub duration: f64,
    /// The `SourceBuffer`s, in creation order.
    pub bufs: Vec<E::Obj>,
    /// The element it is attached to.
    pub el: Option<bare_html::dom::NodeId>,
}

#[derive(Default)]
pub(crate) struct MseHost<E: Eng> {
    /// The prototype and the constructor of `MediaSource`, then of `SourceBuffer`, once made. Roots.
    pub made: Cell<Option<[<E as Eng>::Obj; 4]>>,
    pub all: RefCell<IdMap<<E as Eng>::Obj, Ms<E>>>,
    pub bufs: RefCell<IdMap<<E as Eng>::Obj, crate::browser_mse_buffer::Sb<E>>>,
}

pub(crate) fn roots<E: Eng>(d: &Dom<E>, out: &mut Roots<'_, '_, E>) {
    if let Some(m) = d.mse.made.get() {
        out.extend(m.map(E::obj_raw));
    }
    out.extend(d.mse.all.borrow().values().flat_map(|m| m.bufs.iter().map(|&o| E::obj_raw(o))));
}

pub(crate) fn forget<E: Eng>(d: &Dom<E>, o: E::Obj) {
    d.mse.all.borrow_mut().remove(&o);
    d.mse.bufs.borrow_mut().remove(&o);
    crate::browser_media::forget_ranges(d, o);
}

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    let g = s.global();
    let f = d.add_fn_s(s, lazy::<0, _>, "MediaSource", 0, HostFn::Method)?;
    s.define_accessor_str(g, "MediaSource", Some(f), Some(f), Attrs { writable: false, enumerable: false, configurable: true })?;
    let f = d.add_fn_s(s, lazy::<1, _>, "SourceBuffer", 0, HostFn::Method)?;
    s.define_accessor_str(g, "SourceBuffer", Some(f), Some(f), Attrs { writable: false, enumerable: false, configurable: true })
}

const NAMES: [&str; 2] = ["MediaSource", "SourceBuffer"];

/// The accessor of the global until the first read. A call with an argument is the setter.
fn lazy<'s, const I: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let g = s.global();
    let attrs = Attrs { writable: true, enumerable: false, configurable: true };
    if let Some(v) = a.get(0) {
        s.define_str(g, NAMES[I], v, attrs)?;
        return Ok(s.undefined());
    }
    let ctor = protos(d, s)?[2 * I + 1];
    let ctor = d.obj_local(s, ctor);
    s.define_str(g, NAMES[I], ctor, attrs)?;
    Ok(ctor)
}

/// The prototypes and constructors, made at the first use.
pub(crate) fn protos<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, [E::Obj; 4]> {
    match d.mse.made.get() {
        Some(m) => Ok(m),
        None => {
            old::<E, _>(s, |it| make(d, it))?;
            Ok(d.mse.made.get().expect("made"))
        }
    }
}

#[cold]
#[inline(never)]
fn make<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, ()> {
    let iface = |it: &mut E::Vm, name: &str, c: HS<E>, kind| -> R<E, [E::Obj; 2]> {
        let proto = d.obj(it, d.p().et)?;
        let f = run::<E, _>(it, |s| {
            let f = d.add_fn_s(s, c, name, 0, kind)?;
            let p = d.obj_local(s, proto);
            s.define_str(f, "prototype", p, Attrs { writable: false, enumerable: false, configurable: false })?;
            s.define_str(p, "constructor", f, Attrs { writable: true, enumerable: false, configurable: true })?;
            let tag = s.intrinsic(Intrinsic::SymbolToStringTag);
            let t = s.string(name)?;
            s.define(p, tag, t, Attrs { writable: false, enumerable: false, configurable: true })?;
            Ok(obj_id::<E>(s, f).expect("a function"))
        })?;
        Ok([proto, f])
    };
    let [proto, f] = iface(it, "MediaSource", ctor, HostFn::CtorNewTarget)?;
    let [sb, sbf] = iface(it, "SourceBuffer", crate::browser_mse_buffer::illegal, HostFn::CtorNewTarget)?;
    crate::browser_mse_buffer::members(d, it, proto, sb)?;
    d.def_method_s(it, f, "isTypeSupported", 1, is_type_supported)?;
    d.def_get_s(it, proto, "readyState", ready_state, None)?;
    d.def_get_s(it, proto, "duration", duration, Some(set_duration))?;
    d.def_method_s(it, proto, "endOfStream", 0, end_of_stream)?;
    d.def_get_s(it, proto, "onsourceopen", hget::<0, _>, Some(hset::<0, _>))?;
    d.def_get_s(it, proto, "onsourceended", hget::<1, _>, Some(hset::<1, _>))?;
    d.def_get_s(it, proto, "onsourceclose", hget::<2, _>, Some(hset::<2, _>))?;
    d.mse.made.set(Some([proto, f, sb, sbf]));
    Ok(())
}

fn ctor<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let default = d.mse.made.get().expect("made")[0];
    let default = d.obj_local(s, default);
    let proto = s.proto_from_new_target(default)?;
    let proto = obj_id::<E>(s, proto).expect("a prototype is an object");
    old_v::<E>(s, |it| {
        let o = d.obj(it, proto)?;
        d.st.borrow_mut().add_target(it, o, Owner::Mse(o));
        d.mse.all.borrow_mut().insert(o, Ms { state: CLOSE, duration: f64::NAN, bufs: Vec::new(), el: None });
        Ok(E::obj_raw(o))
    })
}

fn is_type_supported<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let Some(a0) = a.get(0) else {
        return Err(s.type_error("Failed to execute 'isTypeSupported' on 'MediaSource': 1 argument required, but only 0 present."));
    };
    let t = d.string_arg_s(s, a0)?;
    Ok(s.boolean(bare_media::mime::supported(&t)))
}

pub(crate) fn this_ms<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, E::Obj> {
    match obj_id::<E>(s, this) {
        Some(o) if d.mse.all.borrow().contains_key(&o) => Ok(o),
        _ => Err(s.type_error("Illegal invocation")),
    }
}

pub(crate) fn with<T, E: Eng>(d: &Dom<E>, o: E::Obj, f: impl FnOnce(&mut Ms<E>) -> T) -> T {
    f(d.mse.all.borrow_mut().get_mut(&o).expect("a MediaSource"))
}

fn ready_state<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_ms(d, s, this)?;
    s.string(STATES[with(d, o, |m| m.state) as usize])
}

fn duration<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_ms(d, s, this)?;
    Ok(s.number(with(d, o, |m| m.duration)))
}

pub(crate) fn not_open<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, what: &str) -> bare_js_api::Error<'s> {
    d.dom_err_s(s, "InvalidStateError", &format!("Failed to {what} on 'MediaSource': The MediaSource's readyState is not 'open'."))
}

fn set_duration<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_ms(d, s, this)?;
    let a0 = arg_s::<E>(s, a, 0);
    let v = s.to_number(a0)?;
    if v.is_nan() || v < 0.0 {
        return Err(s.type_error(&format!("Failed to set the 'duration' property on 'MediaSource': The value provided ({v}) is negative or NaN.")));
    }
    if with(d, o, |m| m.state) != OPEN {
        return Err(not_open(d, s, "set the 'duration' property"));
    }
    if crate::browser_mse_buffer::any_updating(d, o) {
        return Err(d.dom_err_s(s, "InvalidStateError", "Failed to set the 'duration' property on 'MediaSource': The 'updating' attribute is true on one or more of this MediaSource's SourceBuffers."));
    }
    with(d, o, |m| m.duration = v);
    Ok(s.undefined())
}

fn end_of_stream<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_ms(d, s, this)?;
    if let Some(v) = a.get(0).filter(|&v| s.type_of(v) != Type::Undefined) {
        let e = d.string_arg_s(s, v)?;
        if e != "network" && e != "decode" {
            return Err(s.type_error(&format!("Failed to execute 'endOfStream' on 'MediaSource': The provided value '{e}' is not a valid enum value of type EndOfStreamError.")));
        }
    }
    if with(d, o, |m| m.state) != OPEN {
        return Err(not_open(d, s, "execute 'endOfStream'"));
    }
    if crate::browser_mse_buffer::any_updating(d, o) {
        return Err(d.dom_err_s(s, "InvalidStateError", "Failed to execute 'endOfStream' on 'MediaSource': The 'updating' attribute is true on one or more of this MediaSource's SourceBuffers."));
    }
    lift::<E, _>(s, end(d, o))?;
    Ok(s.undefined())
}

/// The end of stream algorithm: `ended`, and a task fires `sourceended`.
pub(crate) fn end<E: Eng>(d: &Dom<E>, o: E::Obj) -> R<E, ()> {
    with(d, o, |m| m.state = ENDED);
    d.schedule(d.now_ms(), Task::Mse(o, ENDED)).map(|_| ())
}

/// An `ended` source is `open` again (an append, a remove): a task fires `sourceopen`.
pub(crate) fn reopen<E: Eng>(d: &Dom<E>, o: E::Obj) -> R<E, ()> {
    if d.mse.all.borrow_mut().get_mut(&o).is_some_and(|m| m.state == ENDED && { m.state = OPEN; true }) {
        d.schedule(d.now_ms(), Task::Mse(o, OPEN))?;
    }
    Ok(())
}

/// Attach the `MediaSource` `o` to a media element: true when it was `closed`. A task fires `sourceopen`.
pub(crate) fn attach<E: Eng>(d: &Dom<E>, o: E::Obj, n: bare_html::dom::NodeId) -> R<E, bool> {
    let ok = d.mse.all.borrow_mut().get_mut(&o).is_some_and(|m| m.state == CLOSE && { m.state = OPEN; m.el = Some(n); true });
    if ok {
        d.schedule(d.now_ms(), Task::Mse(o, OPEN))?;
    }
    Ok(ok)
}

/// The element of `o` starts a new load: `o` is `closed` again. A task fires `sourceclose`.
pub(crate) fn detach<E: Eng>(d: &Dom<E>, o: E::Obj) -> R<E, ()> {
    if let Some(m) = d.mse.all.borrow_mut().get_mut(&o) {
        m.state = CLOSE;
        m.duration = f64::NAN;
        m.el = None;
    }
    d.schedule(d.now_ms(), Task::Mse(o, CLOSE)).map(|_| ())
}

impl<E: Eng> Dom<E> {
    /// Fire `TYPES[ev]` at `o`: trusted, no bubbling, not cancelable.
    pub(crate) fn mse_fire(&self, it: &mut E::Vm, o: E::Obj, ev: u8) -> R<E, ()> {
        if ev >= crate::browser_mse_buffer::APPEND {
            return crate::browser_mse_buffer::task(self, it, o);
        }
        let ty = TYPES[ev as usize];
        let t = Target::Obj(o);
        if !self.st.borrow().listeners.get(&t).is_some_and(|v| v.iter().any(|l| &*l.ty == ty)) {
            return Ok(());
        }
        let e = self.new_event(it, ty, false, false, false, None)?;
        self.st.borrow_mut().events.get_mut(&e).expect("just made").trusted = true;
        self.dispatch(it, t, e).map(|_| ())
    }
}

fn hget<'s, const N: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_ms(d, s, this)?;
    old_v::<E>(s, |it| Ok(handler_get(d, it, Target::Obj(o), TYPES[N])))
}

fn hset<'s, const N: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_ms(d, s, this)?;
    let v = raw_arg::<E>(s, a, 0);
    old::<E, _>(s, |it| handler_set(d, it, Target::Obj(o), TYPES[N], v))?;
    Ok(s.undefined())
}

/// Is `o` a `MediaSource`? For `URL.createObjectURL`.
pub(crate) fn is_ms<E: Eng>(d: &Dom<E>, o: E::Obj) -> bool {
    d.mse.all.borrow().contains_key(&o)
}
