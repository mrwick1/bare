//! `SourceBuffer` (Media Source Extensions) over `bare_media::source::SourceBuf` (`docs/internal/design-media.md`, step 6).
//!
//! - `ms.addSourceBuffer(type)` needs an `open` source and a type of `bare_media::mime`. `removeSourceBuffer` takes it out.
//! - `appendBuffer(data)` copies the bytes, sets `updating` and queues a task. The task fires `updatestart`, runs the parser, then fires
//!   `update` and `updateend`. A parse error fires `error` and `updateend`, then ends the stream. `remove(start, end)` runs the same way.
//! - `abort()` drops a pending append, fires `abort` and `updateend`, and resets the parser.
//! - A full buffer frees the oldest groups before the play position first. If that is not enough, `appendBuffer` throws
//!   `QuotaExceededError`. The limits are those of Chrome: 150 MiB with video, 12 MiB for audio only.
//! - `buffered` is a new `TimeRanges` at each read.

use crate::browser::*;
use crate::browser_handlers::{handler_get, handler_set};
use crate::browser_mse::{OPEN, TYPES, end, not_open, reopen, this_ms, with};
use crate::browser_scheduler::Task;
use crate::browser_scoped::*;
use crate::eng::{Eng, Ops};
use bare_js_api::{Args, Local};
use bare_media::source::SourceBuf;
use std::sync::{Arc, Mutex};

const UPDATESTART: u8 = 3;
const UPDATE: u8 = 4;
const UPDATEEND: u8 = 5;
const ERROR: u8 = 6;
const ABORT: u8 = 7;
/// The step of `Task::Mse` that runs a pending append or remove.
pub(crate) const APPEND: u8 = 100;

const MAX_BUFFERS: usize = 4;
const VIDEO_BYTES: usize = 150 << 20;
const AUDIO_BYTES: usize = 12 << 20;

enum Op {
    Append(Vec<u8>),
    Remove(i64, i64),
}

pub(crate) struct Sb<E: Eng> {
    ms: E::Obj,
    pub model: Arc<Mutex<SourceBuf>>,
    updating: bool,
    op: Option<Op>,
    removed: bool,
    sequence: bool,
    /// `timestampOffset`, `appendWindowStart` and `appendWindowEnd` in seconds, as the script set them.
    offset: f64,
    window: (f64, f64),
}

pub(crate) fn illegal<'s, E: Eng>(_: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    Err(s.type_error("Illegal constructor"))
}

pub(crate) fn members<E: Eng>(d: &Dom<E>, it: &mut E::Vm, ms: E::Obj, p: E::Obj) -> R<E, ()> {
    d.def_method_s(it, ms, "addSourceBuffer", 1, add)?;
    d.def_method_s(it, ms, "removeSourceBuffer", 1, remove_buffer)?;
    d.def_get_s(it, p, "mode", mode, Some(set_mode))?;
    d.def_get_s(it, p, "updating", updating, None)?;
    d.def_get_s(it, p, "buffered", buffered, None)?;
    d.def_get_s(it, p, "timestampOffset", num::<0, _>, Some(set_num::<0, _>))?;
    d.def_get_s(it, p, "appendWindowStart", num::<1, _>, Some(set_num::<1, _>))?;
    d.def_get_s(it, p, "appendWindowEnd", num::<2, _>, Some(set_num::<2, _>))?;
    d.def_method_s(it, p, "appendBuffer", 1, append)?;
    d.def_method_s(it, p, "abort", 0, abort)?;
    d.def_method_s(it, p, "remove", 2, remove)?;
    d.def_method_s(it, p, "changeType", 1, change_type)?;
    d.def_get_s(it, p, "onupdatestart", hget::<3, _>, Some(hset::<3, _>))?;
    d.def_get_s(it, p, "onupdate", hget::<4, _>, Some(hset::<4, _>))?;
    d.def_get_s(it, p, "onupdateend", hget::<5, _>, Some(hset::<5, _>))?;
    d.def_get_s(it, p, "onerror", hget::<6, _>, Some(hset::<6, _>))?;
    d.def_get_s(it, p, "onabort", hget::<7, _>, Some(hset::<7, _>))?;
    Ok(())
}

pub(crate) fn any_updating<E: Eng>(d: &Dom<E>, ms: E::Obj) -> bool {
    let bufs = d.mse.bufs.borrow();
    with(d, ms, |m| m.bufs.iter().any(|o| bufs.get(o).is_some_and(|b| b.updating)))
}

fn sb<T, E: Eng>(d: &Dom<E>, o: E::Obj, f: impl FnOnce(&mut Sb<E>) -> T) -> T {
    f(d.mse.bufs.borrow_mut().get_mut(&o).expect("a SourceBuffer"))
}

fn this_sb<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, E::Obj> {
    match obj_id::<E>(s, this) {
        Some(o) if d.mse.bufs.borrow().contains_key(&o) => Ok(o),
        _ => Err(s.type_error("Illegal invocation")),
    }
}

fn state_err<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, what: &str, why: &str) -> bare_js_api::Error<'s> {
    d.dom_err_s(s, "InvalidStateError", &format!("Failed to {what} on 'SourceBuffer': {why}"))
}

const REMOVED: &str = "This SourceBuffer has been removed from the parent media source.";
const BUSY: &str = "This SourceBuffer is still processing an 'appendBuffer' or 'remove' operation.";

/// The buffer `this`, not removed and not updating. An `ended` source opens again.
fn ready<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, what: &str) -> Res<'s, E::Obj> {
    let o = this_sb(d, s, this)?;
    let (removed, busy, ms) = sb(d, o, |b| (b.removed || !d.mse.all.borrow().contains_key(&b.ms), b.updating, b.ms));
    if removed {
        return Err(state_err(d, s, what, REMOVED));
    }
    if busy {
        return Err(state_err(d, s, what, BUSY));
    }
    lift::<E, _>(s, reopen(d, ms))?;
    Ok(o)
}

/// Seconds to microseconds. An infinite time is `i64::MAX`.
fn us(x: f64) -> i64 {
    if x >= 9.2e12 { i64::MAX } else { (x * 1e6).round() as i64 }
}

fn add<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let ms = this_ms(d, s, this)?;
    let Some(a0) = a.get(0) else {
        return Err(s.type_error("Failed to execute 'addSourceBuffer' on 'MediaSource': 1 argument required, but only 0 present."));
    };
    let t = d.string_arg_s(s, a0)?;
    if t.is_empty() {
        return Err(s.type_error("Failed to execute 'addSourceBuffer' on 'MediaSource': The type provided is empty."));
    }
    let Some((c, _)) = bare_media::mime::parse(&t).filter(|_| bare_media::ffmpeg().is_some()) else {
        return Err(d.dom_err_s(s, "NotSupportedError", &format!("Failed to execute 'addSourceBuffer' on 'MediaSource': The type provided ('{t}') is unsupported.")));
    };
    if with(d, ms, |m| m.state) != OPEN {
        return Err(not_open(d, s, "execute 'addSourceBuffer'"));
    }
    if with(d, ms, |m| m.bufs.len()) >= MAX_BUFFERS {
        return Err(d.dom_err_s(s, "QuotaExceededError", "Failed to execute 'addSourceBuffer' on 'MediaSource': This MediaSource has reached the limit of SourceBuffer objects it can handle. No additional SourceBuffer objects may be added."));
    }
    let proto = crate::browser_mse::protos(d, s)?[2];
    let o = d.obj_s(s, proto)?;
    old::<E, _>(s, |it| {
        d.st.borrow_mut().add_target(it, o, Owner::Mse(o));
        Ok(())
    })?;
    let model = Arc::new(Mutex::new(SourceBuf::new(c)));
    d.mse.bufs.borrow_mut().insert(o, Sb { ms, model, updating: false, op: None, removed: false, sequence: false, offset: 0.0, window: (0.0, f64::INFINITY) });
    with(d, ms, |m| m.bufs.push(o));
    Ok(d.obj_local(s, o))
}

fn remove_buffer<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let ms = this_ms(d, s, this)?;
    let o = a.get(0).and_then(|v| obj_id::<E>(s, v)).filter(|o| d.mse.bufs.borrow().contains_key(o));
    let Some(o) = o else {
        return Err(s.type_error("Failed to execute 'removeSourceBuffer' on 'MediaSource': parameter 1 is not of type 'SourceBuffer'."));
    };
    let Some(i) = with(d, ms, |m| m.bufs.iter().position(|&b| b == o)) else {
        return Err(d.dom_err_s(s, "NotFoundError", "Failed to execute 'removeSourceBuffer' on 'MediaSource': The SourceBuffer provided is not contained in this MediaSource."));
    };
    stop(d, s, o)?;
    sb(d, o, |b| b.removed = true);
    with(d, ms, |m| m.bufs.remove(i));
    Ok(s.undefined())
}

/// A pending operation stops: `abort` and `updateend` follow in tasks.
fn stop<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, o: E::Obj) -> Res<'s, ()> {
    if sb(d, o, |b| std::mem::replace(&mut b.updating, false)) {
        sb(d, o, |b| b.op = None);
        lift::<E, _>(s, d.schedule(d.now_ms(), Task::Mse(o, ABORT)).and_then(|_| d.schedule(d.now_ms(), Task::Mse(o, UPDATEEND))).map(|_| ()))?;
    }
    Ok(())
}

fn mode<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_sb(d, s, this)?;
    s.string(if sb(d, o, |b| b.sequence) { "sequence" } else { "segments" })
}

fn set_mode<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let v = arg_s::<E>(s, a, 0);
    let m = d.string_arg_s(s, v)?;
    if m != "segments" && m != "sequence" {
        return Ok(s.undefined());
    }
    let o = ready(d, s, this, "set the 'mode' property")?;
    let seq = m == "sequence";
    sb(d, o, |b| {
        b.sequence = seq;
        b.model.lock().expect("not poisoned").sequence = seq;
    });
    Ok(s.undefined())
}

fn updating<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_sb(d, s, this)?;
    Ok(s.boolean(sb(d, o, |b| b.updating)))
}

fn buffered<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_sb(d, s, this)?;
    if sb(d, o, |b| b.removed) {
        return Err(state_err(d, s, "read the 'buffered' property", REMOVED));
    }
    let v = sb(d, o, |b| b.model.lock().expect("not poisoned").buffered());
    let v = v.into_iter().map(|(a, b)| (a as f64 / 1e6, if b == i64::MAX { f64::INFINITY } else { b as f64 / 1e6 })).collect();
    crate::browser_media::new_ranges(d, s, v)
}

/// `timestampOffset` (0), `appendWindowStart` (1), `appendWindowEnd` (2).
fn num<'s, const N: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_sb(d, s, this)?;
    Ok(s.number(sb(d, o, |b| [b.offset, b.window.0, b.window.1][N])))
}

fn set_num<'s, const N: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let name = ["timestampOffset", "appendWindowStart", "appendWindowEnd"][N];
    let a0 = arg_s::<E>(s, a, 0);
    let v = s.to_number(a0)?;
    if v.is_nan() || N != 2 && v.is_infinite() {
        return Err(s.type_error(&format!("Failed to set the '{name}' property on 'SourceBuffer': The provided double value is non-finite.")));
    }
    let o = ready(d, s, this, &format!("set the '{name}' property"))?;
    let (start, end) = sb(d, o, |b| b.window);
    if N == 1 && (v < 0.0 || v >= end) || N == 2 && v <= start {
        return Err(s.type_error(&format!("Failed to set the '{name}' property on 'SourceBuffer': The value provided ({v}) is outside the range.")));
    }
    sb(d, o, |b| {
        let mut m = b.model.lock().expect("not poisoned");
        match N {
            0 => (b.offset, m.offset) = (v, us(v)),
            1 => (b.window.0, m.window.0) = (v, us(v)),
            _ => (b.window.1, m.window.1) = (v, us(v)),
        }
    });
    Ok(s.undefined())
}

fn append<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let what = "execute 'appendBuffer'";
    let raw = raw_arg::<E>(s, a, 0);
    let data = match raw {
        Some(v) => old::<E, _>(s, |it| Ok(it.bytes_of(v).map(<[u8]>::to_vec)))?,
        None => None,
    };
    let Some(data) = data else {
        return Err(s.type_error("Failed to execute 'appendBuffer' on 'SourceBuffer': The provided value is not of type '(ArrayBuffer or ArrayBufferView)'."));
    };
    let o = ready(d, s, this, what)?;
    let (ms, model) = sb(d, o, |b| (b.ms, b.model.clone()));
    let now = with(d, ms, |m| m.el).map_or(0.0, |n| crate::browser_media::time_of(d, n));
    {
        let mut m = model.lock().expect("not poisoned");
        let video = m.tracks.is_empty() || m.tracks.iter().any(|t| t.track.kind == bare_media::mp4::Kind::Video);
        let cap = if video { VIDEO_BYTES } else { AUDIO_BYTES };
        let over = (m.bytes() + data.len()).saturating_sub(cap);
        if over > 0 && !m.evict(us(now), over) {
            drop(m);
            return Err(d.dom_err_s(s, "QuotaExceededError", "Failed to execute 'appendBuffer' on 'SourceBuffer': The SourceBuffer is full, and cannot free space to append additional buffers."));
        }
    }
    begin(d, s, o, Op::Append(data))
}

fn begin<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, o: E::Obj, op: Op) -> Res<'s, Local<'s>> {
    sb(d, o, |b| {
        b.updating = true;
        b.op = Some(op);
    });
    lift::<E, _>(s, d.schedule(d.now_ms(), Task::Mse(o, APPEND)).map(|_| ()))?;
    Ok(s.undefined())
}

fn remove<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (a0, a1) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    let (start, end) = (s.to_number(a0)?, s.to_number(a1)?);
    let o = ready(d, s, this, "execute 'remove'")?;
    let ms = sb(d, o, |b| b.ms);
    let dur = with(d, ms, |m| m.duration);
    if !(start >= 0.0) || dur.is_nan() || start > dur {
        return Err(s.type_error(&format!("Failed to execute 'remove' on 'SourceBuffer': The start provided ({start}) is outside the range (0, {dur}).")));
    }
    if !(end > start) {
        return Err(s.type_error(&format!("Failed to execute 'remove' on 'SourceBuffer': The end value provided ({end}) must be greater than the start value provided ({start}).")));
    }
    begin(d, s, o, Op::Remove(us(start), us(end)))
}

fn abort<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_sb(d, s, this)?;
    let (removed, ms) = sb(d, o, |b| (b.removed, b.ms));
    if removed {
        return Err(state_err(d, s, "execute 'abort'", REMOVED));
    }
    if d.mse.all.borrow().get(&ms).is_none_or(|m| m.state != OPEN) {
        return Err(state_err(d, s, "execute 'abort'", "The parent media source's readyState is not 'open'."));
    }
    stop(d, s, o)?;
    sb(d, o, |b| {
        b.window = (0.0, f64::INFINITY);
        let mut m = b.model.lock().expect("not poisoned");
        m.window = (0, i64::MAX);
        m.reset_parser(None);
    });
    Ok(s.undefined())
}

fn change_type<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let a0 = arg_s::<E>(s, a, 0);
    let t = d.string_arg_s(s, a0)?;
    if t.is_empty() {
        return Err(s.type_error("Failed to execute 'changeType' on 'SourceBuffer': The type provided is empty."));
    }
    let o = ready(d, s, this, "execute 'changeType'")?;
    let Some((c, _)) = bare_media::mime::parse(&t).filter(|_| bare_media::ffmpeg().is_some()) else {
        return Err(d.dom_err_s(s, "NotSupportedError", &format!("Failed to execute 'changeType' on 'SourceBuffer': The type provided ('{t}') is not supported.")));
    };
    sb(d, o, |b| b.model.lock().expect("not poisoned").reset_parser(Some(c)));
    Ok(s.undefined())
}

/// The task of a pending append or remove.
pub(crate) fn task<E: Eng>(d: &Dom<E>, it: &mut E::Vm, o: E::Obj) -> R<E, ()> {
    if !d.mse.bufs.borrow().get(&o).is_some_and(|b| b.updating) {
        return Ok(());
    }
    d.mse_fire(it, o, UPDATESTART)?;
    // A handler may have aborted it.
    let Some((op, model, ms)) = d.mse.bufs.borrow_mut().get_mut(&o).filter(|b| b.updating).and_then(|b| Some((b.op.take()?, b.model.clone(), b.ms))) else {
        return Ok(());
    };
    let r = {
        let mut m = model.lock().expect("not poisoned");
        match op {
            Op::Append(data) => m.append(&data).map(|_| ()),
            Op::Remove(a, b) => {
                m.remove(a, b);
                Ok(())
            }
        }
    };
    sb(d, o, |b| b.updating = false);
    if r.is_ok() {
        d.mse_fire(it, o, UPDATE)?;
        d.mse_fire(it, o, UPDATEEND)?;
        let el = d.mse.all.borrow().get(&ms).and_then(|m| m.el);
        return el.map_or(Ok(()), |n| crate::browser_media::mse_progress(d, it, n));
    }
    d.mse_fire(it, o, ERROR)?;
    d.mse_fire(it, o, UPDATEEND)?;
    if d.mse.all.borrow().get(&ms).is_some_and(|m| m.state == OPEN) {
        end(d, ms)?;
    }
    Ok(())
}

fn hget<'s, const N: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_sb(d, s, this)?;
    old_v::<E>(s, |it| Ok(handler_get(d, it, Target::Obj(o), TYPES[N])))
}

fn hset<'s, const N: usize, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let o = this_sb(d, s, this)?;
    let v = raw_arg::<E>(s, a, 0);
    old::<E, _>(s, |it| handler_set(d, it, Target::Obj(o), TYPES[N], v))?;
    Ok(s.undefined())
}
