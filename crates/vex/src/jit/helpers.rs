//! The Rust functions that machine code calls.
//!
//! A helper gives a value, or [`BAIL`] with [`Ctx::status`]: go to the interpreter, which runs the op again from its start (`Again`), throws
//! `Ctx::err` there (`Throw`), or goes on with the panic of the helper (`Panic`). So a helper that answers "again" did nothing that a script can see.
//! No collection runs inside machine code: a helper that allocates goes out first when the heap is past its limit (`Realm::due`), and the
//! interpreter collects at that op. A nested call holds the collector (`reenter.rs`).
//! No panic crosses machine code, which has no unwind tables: `guard` catches it, and `jit::run` goes on with it after the exit.
use super::{Ctx, Status};
use crate::builtins::Outcome;
use crate::interp_rt::{Got, R, Realm};
use crate::object::K_TYPED;
use crate::value::Value;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// No script value has these bits: the special tag with a payload that `Value` does not use.
pub(super) const BAIL: u64 = 0xFFFA << 48 | 0xBA11;
/// What [`less`] gives when an operand is no number.
pub(super) const NOT_NUMBERS: u64 = 2;

/// Run `f`. `Ok(None)`: the interpreter must do the op.
fn guard(cx: &mut Ctx, at: u64, f: impl FnOnce(&mut Ctx, &mut Realm, usize) -> R<Option<Value>>) -> u64 {
    // SAFETY: `jit::run` made `cx` from the `&mut Realm` that it holds and does not use while machine code runs. A helper is the only code
    // that makes a reference from it, and helpers do not call each other through machine code of the same `Ctx`.
    let rt = unsafe { &mut *cx.realm };
    if rt.due() {
        return BAIL;
    }
    // The frame of the op, for the stack of an error (`publish!`).
    (rt.es.top.0, rt.es.pc) = (cx.regs, at as u32);
    match catch_unwind(AssertUnwindSafe(|| f(cx, rt, (at >> 32) as usize))) {
        Ok(Ok(Some(v))) => return v.bits(),
        Ok(Ok(None)) => {}
        Ok(Err(e)) => (cx.err, cx.status) = (e, Status::Throw),
        Err(p) => (cx.panic, cx.status) = (Some(p), Status::Panic),
    }
    BAIL
}

/// The value of a read. A native getter runs here; a getter of a script is a frame of the interpreter.
fn value_of(rt: &mut Realm, g: Got, recv: Value) -> R<Option<Value>> {
    let g = match g {
        Got::Val(v) => return Ok(Some(v)),
        Got::Get(g) => g,
    };
    let Some(id) = rt.native_id(g) else { return Ok(None) };
    if rt.is_typed_length(id)
        && let Some(o) = Realm::obj(recv).filter(|o| o.is_kind(K_TYPED))
    {
        return Ok(Some(Realm::num(rt.typed_len(o) as f64)));
    }
    match rt.call_native_id(id, g, recv, &[])? {
        Outcome::Val(v) => Ok(Some(v)),
        // The getter asks for a call of a script function. It ran already, so finish the call here.
        Outcome::Enter { f, this } => {
            let args = std::mem::take(&mut rt.tail_args);
            rt.call_function(f, this, &args).map(Some)
        }
    }
}

/// `recv.name` at `site`, after a miss of the own-property entry. `at`: the code and the pc.
pub(super) unsafe extern "C" fn get_field(cx: *mut Ctx, recv: Value, site: u64, at: u64) -> u64 {
    // SAFETY: machine code gives the `Ctx` of its run.
    guard(unsafe { &mut *cx }, at, |cx, rt, ci| {
        // SAFETY: `ci` runs in this machine, so its feedback exists, and only this helper uses the table now (a nested call has a table of its own).
        let fb = unsafe { (*cx.fbs.add(ci)).as_deref_mut().expect("the feedback of the running code") };
        // SAFETY: the realm holds the table of the codes for the whole run.
        let code = unsafe { &(&*cx.prog)[ci] };
        let site = site as usize;
        let at = code.sites[site] as usize;
        let name = *fb.names[at].get_or_insert_with(|| rt.atoms.adopt(code.atoms[at]));
        let g = rt.get_field_slow(fb, site, name, recv)?;
        value_of(rt, g, recv)
    })
}

/// `recv[key]`, after a miss of the dense read. A key that is an object can run a script, and `null` and `undefined` throw with a name:
/// the interpreter does those.
pub(super) unsafe extern "C" fn get_elem(cx: *mut Ctx, recv: Value, key: Value, at: u64) -> u64 {
    // SAFETY: as above.
    guard(unsafe { &mut *cx }, at, |_, rt, _| {
        if recv.is_undefined() || recv.is_null() || Realm::obj(key).is_some() {
            return Ok(None);
        }
        if let Some(v) = rt.quick_element(recv, key)? {
            return Ok(Some(v));
        }
        let k = rt.key_of(key)?;
        let g = rt.get_prop_g(recv, k)?;
        value_of(rt, g, recv)
    })
}

pub(super) extern "C" fn truthy(v: Value) -> u64 {
    u64::from(Realm::truthy(v))
}

/// `a < b` for two numbers, else [`NOT_NUMBERS`].
pub(super) extern "C" fn less(a: Value, b: Value) -> u64 {
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => u64::from(x < y),
        _ => NOT_NUMBERS,
    }
}

pub(super) unsafe extern "C" fn same(cx: *mut Ctx, a: Value, b: Value) -> u64 {
    // SAFETY: as in `guard`.
    u64::from(unsafe { &mut *(*cx).realm }.strict_eq(a, b))
}

/// `x + 1` or `x - 1` for a number, else [`BAIL`].
pub(super) extern "C" fn step(x: Value, up: u64) -> u64 {
    let d = if up != 0 { 1.0 } else { -1.0 };
    x.as_f64().map_or(BAIL, |f| Value::number(f + d).bits())
}
