//! The interpreter (`docs/internal/design-engine-rewrite.md` 6.10 items 3, 8 and 9, 6.11 item 11; plan step S2.6). It runs the bytecode of
//! `bytecode.rs` after `verify::verify` accepted it, and reads operands with no check that the verifier proved.
//!
//! **The loop.** One `loop` and one `match` on the op. The hot state is in locals: `pc`, `fp` (the index of register 0 in the stack),
//! the code, its words and its feedback vector. An op decodes with shifts from one word. `Wide` is a separate branch before the match,
//! which decodes the two words by form and runs the same arms (the `step!` macro holds the arms once and the two branches only differ in
//! how they get the fields), so the narrow word, which is nearly every op, pays nothing for it.
//!
//! **The stack.** One `Vec<Value>` for all frames. A frame is a record of [`REC`] words and then the registers of the function:
//!
//! | Word | Holds |
//! | --- | --- |
//! | `fp-10` | the function cell (a root; it keeps the context that the code closed over) |
//! | `fp-9` | `this` |
//! | `fp-8` | the current context: the closure's context at the entry, then `PushCtx`, `PopCtx` and `CopyCtx` change it |
//! | `fp-7` | the `pc` of the call in the caller (the key of its root map; -1: a frame that has no map, see below) |
//! | `fp-6` | the `pc` where the caller goes on |
//! | `fp-5` | the code index of the caller, or -1 for the frame that the host entered |
//! | `fp-4` | the number of contexts that this function pushed (the handlers need it) |
//! | `fp-3` | the register of the caller that gets the result, bit 24 for a construct call, bit 25 for `super()` |
//! | `fp-2` | `new.target` (`undefined` for a plain call) |
//! | `fp-1` | the arguments object, for a function that reads all its arguments (`Code::flags` `CF_ARGS`); else the array of the rest parameter (`CF_REST`); else `undefined` |
//!
//! A call writes the record and copies the arguments to registers `0..nparams` (missing ones are `undefined`; extra ones are dropped,
//! except that a function with `CF_ARGS` gets all of them as the arguments object, made at the call). It does **not** fill the other
//! registers: the verifier proved that a register is written before it is read (6.10 item 4). A return writes the result into the
//! caller's register and drops the frame by moving `fp`.
//!
//! **Constructors and fields.** A construct call (`New`, `NewSpread`, `CallSuper`) makes `this` from `new.target.prototype` (not for a
//! derived class, whose `this` is the variable that `super()` sets). The fields of a base class run before its body: the call pushes the
//! frame of the constructor and, on top of it, the frame of its fields function (`SetFields`), which has the pc -1 in its record, so
//! that no handler of the constructor catches its exceptions and no root map is looked up for the constructor (its arguments are
//! also in the registers of the caller). The fields of a derived class run when `super()` returns: the return of the parent frame
//! (bit 25) pushes the fields function of the class on top of the caller, at the pc of the `CallSuper`. A getter or a setter is a frame
//! too: its result goes to the register of the op (a setter: to the dead word past the registers of the caller).
//!
//! **Collection.** An op that allocates starts with `gate!`: when `Realm::due`, it stores `(code, fp, pc)` and collects, and the
//! frames are walked in place (`walk_frames`): the record words and the registers that the root map of the safepoint names, from the top
//! frame down. The op then runs with no collection inside. `Code::roots` is keyed by the `pc` of the instruction, so the top frame
//! uses the `pc` of the op and each caller uses the `pc` of its call (`fp-5` of the callee).
//!
//! **Exceptions.** A thrown value goes to `unwind`: the first handler of the code whose range holds the `pc` of the throwing
//! instruction (a caller: of its call) gets it in its register, after the contexts are popped down to the depth of the handler. With no
//! handler the frame goes away. When the frame of the host is reached, [`Vm::call`] returns `Err(Exit::Throw(value))`.
//!
//! **Caches.** `GetField`, `SetField`, `GetCtxField`, `GetGlobal` and `SetGlobal` compare the shape id of the receiver with the record
//! of the site and then load or store at its place, inline (`interp_rt.rs`: the states and the transitions). Everything else about a
//! miss is in the realm, out of line.
//!
//! `unsafe` is in five places, each with a `SAFETY` comment. (1) `r!`: a register is read or written with no bounds check. (2) `word!`:
//! an instruction word is read with no bounds check. (3) The `Op` of the opcode byte is a `transmute`, so the `match` is one jump table
//! and no second table lookup. (1) to (3) rest on `verify` (registers below `nregs`, a pc that stays in the code, opcodes that exist)
//! and on the stack size that a call makes. (4) The cache hit and the element read turn a `Value` into a cell (`Obj::from_value_shape`,
//! `read_loc`, `write_loc`, `set_shape_id`, `Obj::from_value`) and (5) the helpers of `interp_rt.rs` do the same: they rest on the
//! invariant that every pointer in a register or a cell is live (the roots above keep it). The gains of (1) to (3) are measured with the
//! safe form of each, in `docs/internal/progress.md` (S2.6): (1) and (2) together save 8 to 18% of the instructions of a micro loop, (3) another 6 to 9%.
use crate::atoms::SharedAtoms;
use crate::builtins::Outcome;
use crate::bytecode::{Asm, CF_ARGS, CF_GEN, CF_LINK, CF_REST, Code, ITER_REGS, Ins, Op, STR_EMPTY, STR_SLOT, decode};
use crate::codes::Codes;
use crate::gc::Marker;
use crate::interp_rt::{ErrKind, Feedback, Got, Key, Put, Realm, put_element};
use crate::object::{F_ARGS, F_DERIVED, F_HOST, F_LAZYM, F_SLOWIDX, Obj};
use crate::roots::RootMaps;
use crate::shapes::{A_C, A_E, A_W};
use crate::value::Value;
use std::cmp::Ordering;
use std::rc::Rc;
use std::sync::Arc;

/// Words of a frame record.
pub const REC: usize = 10;
pub(crate) const ENTRY: i32 = -1;
const CONSTRUCT: i32 = 1 << 24;
/// A construct call made by `super()`: the return runs the fields of the class that made the call.
/// The pc of a frame that has no root map: the constructor of a base class, below its fields function.
const NOPC: u32 = u32::MAX;
/// A frame that runs a generator: an exception that drops it ends the generator (`generator.rs`).
pub(crate) const GEN: i32 = 1 << 26;
/// With [`GEN`]: the caller wants the result object `{ value, done }` (a `next()` call).
pub(crate) const ITER: i32 = 1 << 27;
/// The most words of the stack (about 4 MiB).
pub(crate) const MAX_STACK: usize = 1 << 19;

/// The functions of a script, as the compiler makes them. A function cell holds an index of this table; `Code::funcs` holds indexes
/// too. `Vm::new` moves them to a [`Codes`], the table that the realm runs (it can grow during a run).
#[derive(Debug, Default)]
pub struct Program {
    pub codes: Vec<Code>,
}

/// The compiler of the functions that wait for their first call. The code at `ci` is a stub (`Op::Lazy`): `compile` puts its real code
/// at `ci` (`Codes::set`) and may add stubs for the functions inside it at the end of `codes` (`Codes::push_all`). It runs inside the
/// loop, in any run, so it takes `&Codes`. The interpreter makes the feedback of the new codes.
pub trait LazyCompile {
    fn compile(&mut self, codes: &Codes, ci: usize) -> Result<(), String>;
    /// The source text that the code `ci` came from, for the line and column of a stack frame (`error_stack.rs`).
    fn source_of(&self, _ci: usize) -> Option<&str> {
        None
    }
    /// The line and the column (1-based, the column in UTF-16 units) of the byte `off` of the source of the code `ci`, for a stack frame.
    fn line_col(&self, ci: usize, off: usize) -> Option<(usize, usize)> {
        let src = self.source_of(ci)?;
        Some(crate::error_stack::Lines::new(src).get(src, off))
    }
    /// The source text of the page that the code `ci` came from, for `Function.prototype.toString`. `None` for the prelude: its
    /// functions are built-ins, and their text is `[native code]`.
    fn page_source_of(&self, _ci: usize) -> Option<&str> {
        None
    }
    /// Name the text of the top level code `ci` (its URL) for the stack frames of all its functions.
    fn set_name(&mut self, _ci: usize, _name: &str) {}
    /// The name of the text that the code `ci` came from, `None` for a text with no name.
    fn name_of(&self, _ci: usize) -> Option<&str> {
        None
    }
    /// Compile `src` as a script and add it at the end of `codes`. Gives the index of its top level code: a function with no
    /// parameters (`api.rs`, `Realm::run_text`).
    fn script_in(
        &mut self, _codes: &Codes, _src: &str, _mode: crate::compile::ScriptMode,
        _chain: Option<std::rc::Rc<crate::compile::Level>>, _strict: bool, _new_target: bool,
    ) -> Result<usize, String> {
        Err("this compiler cannot add a script".into())
    }
    /// Add a stub for the top-level function `top` of the prelude, with the `name` that its `name` property gets, at the end of `codes`.
    /// Gives its index. Nothing is parsed or compiled: the first call does that (`compile`).
    fn prelude_fn(&mut self, _codes: &Codes, _top: &str, _name: &str) -> Result<usize, String> {
        Err("this compiler has no prelude".into())
    }
    /// Compile `src` as a module (`compile_module`) and add it at the end of `codes`. Gives the index of its code and its facts.
    fn module(&mut self, _codes: &Codes, _src: &str) -> Result<(usize, std::rc::Rc<crate::compile::ModInfo>), String> {
        Err("this compiler cannot add a module".into())
    }
    /// Keep the codes of the texts of the page in the code cache of this thread: the next page probably loads the same texts.
    fn keep(&self, _codes: &Codes) {}
}

/// Why `Vm::call` stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// An uncaught exception.
    Throw(Value),
    /// The budget ran out at a back edge (`Vm::fuel`).
    Fuel,
}

/// How a copy of `Vm::exec` ends: the run is over, or the loop stops at a rare event that it did not run in its own `match` and goes on at `(ci, fp, pc)`
/// (the cold function after its one instruction; the hot loop after a generator resume or a getter written in Rust).
enum Flow {
    Done(Result<Value, Exit>),
    Go(usize, usize, usize),
}

/// The two copies of `Vm::exec`.
trait Mode {
    const COLD: bool;
    type Out;
    fn done(r: Result<Value, Exit>) -> Self::Out;
    fn go(ci: usize, fp: usize, pc: usize) -> Self::Out;
}
struct Hot;
struct Cold;
impl Mode for Hot {
    const COLD: bool = false;
    type Out = Flow;
    #[inline(always)]
    fn done(r: Result<Value, Exit>) -> Self::Out {
        Flow::Done(r)
    }
    #[inline(always)]
    fn go(ci: usize, fp: usize, pc: usize) -> Self::Out {
        Flow::Go(ci, fp, pc)
    }
}
impl Mode for Cold {
    const COLD: bool = true;
    type Out = Flow;
    #[inline(always)]
    fn done(r: Result<Value, Exit>) -> Self::Out {
        Flow::Done(r)
    }
    #[inline(always)]
    fn go(ci: usize, fp: usize, pc: usize) -> Self::Out {
        Flow::Go(ci, fp, pc)
    }
}

/// The ops that the cold function runs: the arms of the cold `match` of `Vm::exec`. The hot `match` has no arm for them but this one.
macro_rules! cold_ops {
    () => {
        Op::TypeofName | Op::GetName | Op::SetName | Op::DeleteGlobal | Op::Delete | Op::Exp | Op::DeclGlobal |
        Op::DeclEval | Op::InitEval | Op::InitEvalScope | Op::ScopeGet | Op::ScopeSet | Op::ScopeObject | Op::FindScope | Op::EvalCall |
        Op::CheckLex | Op::DeclLex | Op::DeclLexC | Op::Lazy | Op::NewDataLit | Op::LoadBigInt | Op::GetTemplate |
        Op::ArraySpread | Op::ArrayHole | Op::CallSpread | Op::NewSpread | Op::CopyProps | Op::ObjRest | Op::SetProto |
        Op::DefAccessor | Op::DefAccessorElem | Op::DefMethod | Op::DefMethodElem | Op::SetHome | Op::MakeClass | Op::MakeDerived |
        Op::SetFnName | Op::DefaultCtor | Op::SetFields | Op::NewPrivateName | Op::HasPrivate |
        Op::DefPrivate | Op::DefPrivateMethod | Op::DefPrivateAccessor | Op::GetSuper | Op::GetSuperElem | Op::GetSuperElemRef | Op::SetSuper |
        Op::SetSuperElem | Op::InitSuperFields | Op::ThrowSuperDelete | Op::CallSuper | Op::CallSuperSpread | Op::RetDerived | Op::GenInit | Op::Yield | Op::YieldResult | Op::RetGen | Op::IterOpen | Op::IterClose | Op::YieldStarStep | Op::YieldOpen | Op::AsyncInit | Op::Await | Op::RetAsync |
        Op::AIterOpen | Op::AIterNext | Op::AIterUnpack | Op::AYsUnpack | Op::AIterClose | Op::AIterCloseT | Op::AIterCheck | Op::AYsCall |
        Op::ThrowConst
    };
}

/// A realm with the JS stack and the feedback of the code that it runs.
pub struct Vm {
    pub realm: Realm,
    pub stack: Vec<Value>,
    pub fbs: Vec<Option<Box<Feedback>>>,
    /// The code indexes of the default constructors (`DefaultCtor`): a base class and a derived class. Also in `Realm::dctor`.
    pub dctor: [usize; 2],
    /// Back edges that may still run. At 0 the run stops with [`Exit::Fuel`]. A call copies it to `Realm::fuel` (where the loop and a
    /// nested call count) and back.
    pub fuel: u64,
}

/// The value that a stop (`Exit::Fuel` in a nested call) is thrown as. No script can throw it: it is the marker of an uninitialized
/// binding. `unwind` runs no handler for it, and `Vm::start` turns it back into `Exit::Fuel`.
pub(crate) const STOP: Value = Value::HOLE;

fn record(stack: &[Value], fp: usize, k: usize) -> Value {
    stack[fp - REC + k]
}

/// An integer word of a frame record. The loop wrote it as `Value::int`, so the low 32 bits are the number.
#[inline(always)]
fn int_at(stack: &[Value], fp: usize, k: usize) -> i32 {
    stack[fp - REC + k].bits() as u32 as i32
}

/// The target of `SwitchI` for the table `t` (`lo`, the default, the length and the targets: `bytecode.rs`) and the value `v`. An integer
/// and a double that is an integer value (`-0` is 0, `3.0` is 3) index the table; a NaN, a fraction, a value out of range and a
/// non-number get the default (`f as i32` saturates, so the round trip tells the first group from the others).
#[inline(always)]
fn switch_int(t: &[u32], v: Value) -> usize {
    let i = v.as_int().or_else(|| v.as_f64().filter(|f| *f == f64::from(*f as i32)).map(|f| f as i32));
    // `lo + len - 1` fits an `i32` (the verifier), so a value below `lo` wraps past `len`.
    let k = i.map_or(usize::MAX, |i| i.wrapping_sub(t[0] as i32) as u32 as usize);
    (if k < t[2] as usize { t[3 + k] } else { t[1] }) as usize
}

/// The target of `SwitchA` for the table `t` and the value `v`. Out of line: the string probe is not part of the hot loop of an
/// arithmetic or call path, and a function this size inside `run` costs those paths instructions.
#[inline(never)]
fn switch_str(heap: &mut crate::heap::Heap, code: &Code, t: &[u32], v: Value) -> usize {
    let mut to = t[0];
    if let Some(s) = Realm::str_of(v) {
        // The hash of an atom or of a string that was a key before is in its cell; a rope or a new string computes it.
        let h = match s.cached_hash() {
            0 => s.hash(heap).expect("memory"),
            h => h,
        };
        let mask = t[1] as usize;
        let mut p = h as usize & mask;
        // The verifier proved an empty slot, so the probe ends.
        while let [slot_hash, atom, target] = t[2 + STR_SLOT * p..][..STR_SLOT] {
            if atom == STR_EMPTY {
                break;
            }
            let case = code.atoms[atom as usize];
            if slot_hash == h && (case == s || crate::string::Str::equals(heap, s, case).expect("memory")) {
                to = target;
                break;
            }
            p = (p + 1) & mask;
        }
    }
    to as usize
}

/// Mark the frames, from the top (`ci`, `fp`, `pc` of its safepoint) down to the frame of the host.
fn walk_frames(m: &mut Marker, prog: &Codes, stack: &[Value], mut ci: usize, mut fp: usize, mut pc: u32) {
    loop {
        let rec = fp - REC;
        m.values(&stack[rec..rec + 3]);
        m.values(&stack[rec + 8..rec + 10]);
        if pc != NOPC {
            let map = prog[ci].roots.find(pc).expect("a root map for each safepoint");
            for r in map.slots() {
                m.register(stack[fp + r]);
            }
        }
        let caller = int_at(stack, fp, 5);
        if caller == ENTRY {
            return;
        }
        pc = int_at(stack, fp, 3) as u32;
        ci = caller as usize;
        fp = fp - REC - prog[ci].nregs as usize;
    }
}

/// Find the handler for `e` thrown at `pc` of frame `(ci, fp)`, dropping frames that have none. On `Ok`, the frame, `pc` and the
/// handler register are set. `Err(e)` when the frame of the host has no handler either.
///
/// `#[cold]` is a cost fix: every `throw!` site calls this function, and the attribute marks those paths as unlikely. Measured at
/// codegen-units 16, `loopfn` goes from +4.8% to -0.6% and `objects` from +3.0% to +0.4%. The cause in the allocator is a hypothesis.
#[cold]
#[inline(never)]
fn unwind(realm: &mut Realm, prog: &Codes, stack: &mut [Value], ci: &mut usize, fp: &mut usize, pc: &mut usize, e: Value) -> Result<(), Value> {
    // The budget ran out in a nested call (`Realm::call_function` gives `STOP`): no handler runs, every frame goes away.
    let stop = e == STOP;
    // An error that has no frames yet (an internal one) gets those of the throw point (`error_stack.rs`).
    if !stop {
        realm.stack_for_throw(stack, prog, (*ci, *fp, *pc as u32), e);
    }
    loop {
        if !stop && let Some(h) = prog[*ci].handler_at(*pc as u32) {
            let rec = *fp - REC;
            let mut depth = stack[rec + 6].as_int().expect("depth");
            while depth > h.depth as i32 {
                let c = Realm::ctx(stack[rec + 2]).expect("a context to pop");
                stack[rec + 2] = c.get(0);
                depth -= 1;
            }
            stack[rec + 6] = Value::int(depth);
            stack[*fp + h.reg as usize] = e;
            *pc = h.target as usize;
            return Ok(());
        }
        if int_at(stack, *fp, 7) & GEN != 0 {
            // The frame of a generator goes away: the generator is done.
            crate::generator::abandon(stack[*fp - REC + 8]);
        }
        let caller = int_at(stack, *fp, 5);
        if caller == ENTRY {
            return Err(e);
        }
        *pc = int_at(stack, *fp, 3) as usize;
        *ci = caller as usize;
        *fp -= REC + prog[*ci].nregs as usize;
        realm.activate_function(record(stack, *fp, 0));
    }
}

/// The shared atom of the `name` and the `length` of a code, for `Realm::fn_props`.
pub(crate) fn code_info(prog: &Codes, i: usize) -> (Option<crate::string::Str>, u16) {
    prog.name_len(i)
}

impl Realm {
    /// Compile the stub at `ci` (the frame at `fp` is running it), for `Op::Lazy`. The frame is made again for the real code (it was
    /// made for the stub: no parameters, all arguments in an array). On a failure the stub stays, and it fails again at each call (its
    /// entry in the compiler is gone), so no machine has feedback made for a stub that is no longer one.
    ///
    /// It runs in any run, nested or not: `prog` is append-only (`Codes`) and the other runs hold no table that a push changes. A
    /// machine that is below in the Rust stack has its feedback vector in its loop; the loop makes the entry that it needs (`grow_fbs`).
    #[allow(clippy::too_many_arguments)]
    fn compile_stub(&mut self, prog: &Codes, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, ci: usize, fp: usize, kept: bool, np: usize) -> Result<(), String> {
        let l = self.lazy.as_mut().ok_or("a lazy function has no compiler")?;
        l.compile(prog, ci)?;
        // The `name` and the `length` of the functions that the compile added (the stub of `ci` has them already).
        self.fn_info.extend((self.fn_info.len()..prog.len()).map(|i| code_info(prog, i)));
        fbs.resize_with(prog.len(), || None);
        fbs[ci] = None;
        let ncode = &prog[ci];
        let need = fp + ncode.nregs as usize + 8;
        if need > stack.len() {
            stack.resize(need.max(2 * stack.len()).min(MAX_STACK + 8).max(need), Value::UNDEFINED);
            (self.es.top, self.es.base) = (Default::default(), stack.as_ptr() as usize);
        }
        if kept {
            // The stub had the parameter registers of the code: the frame has the arguments already.
            if ncode.nparams as usize != np || ncode.flags & (CF_ARGS | CF_REST) != 0 {
                return Err("a lazy function does not have the parameters that its stub had".into());
            }
        } else {
            let all = Realm::obj(record(stack, fp, 9)).expect("the arguments of a stub");
            let (np, given) = (ncode.nparams as usize, (ncode.nparams as usize).min(all.len() as usize));
            for i in 0..given {
                stack[fp + i] = all.get_element(i as u32).unwrap_or(Value::UNDEFINED);
            }
            stack[fp + given..fp + np].fill(Value::UNDEFINED);
            if ncode.flags & CF_ARGS == 0 {
                stack[fp - REC + 9] = if ncode.flags & CF_REST != 0 { self.rest_of(all.value(), np - 1) } else { Value::UNDEFINED };
            }
        }
        Ok(())
    }
}

/// Make the feedback vector as long as the table of codes: the program grew since this machine made its vector (a lazy compile in a
/// run above it). Cold: the loop checks the length it already checks for the index.
#[cold]
#[inline(never)]
fn grow_fbs(fbs: &mut Vec<Option<Box<Feedback>>>, n: usize) {
    fbs.resize_with(n, || None);
}

/// Drop the feedback vectors that nothing needs, and give the spare memory of the table back. A vector is rebuilt at the next run of its
/// code (`feedback`). The vector of a code that made a template object stays: the object is the same one at each run of the site, and
/// only its vector knows it. The table ends at the last vector that stays. Only for a table that no machine uses (idle).
fn drop_idle_feedback(fbs: &mut Vec<Option<Box<Feedback>>>) {
    fbs.iter_mut().filter(|s| s.as_ref().is_some_and(|f| f.tmpl.is_empty())).for_each(|s| *s = None);
    fbs.truncate(fbs.iter().rposition(Option::is_some).map_or(0, |i| i + 1));
    fbs.shrink_to_fit();
}

impl Realm {
    /// Drop the feedback of the machines of the pool (the host runs its scripts in them, `reenter.rs`): between tasks, so that the code
    /// that runs again rebuilds its caches, and the code that does not run again holds nothing. Gives `false`, and drops nothing, when a
    /// nested call is live: its machine holds a reference into its table.
    pub fn drop_feedback(&mut self) -> bool {
        if self.nest != 0 {
            return false;
        }
        self.pool.iter_mut().for_each(|m| drop_idle_feedback(&mut m.fbs));
        true
    }
}

/// The feedback of code `ci`, made at its first run. A slot of a code that never ran costs one word (`design-feedback-table.md`).
#[inline(always)]
fn feedback<'a>(fbs: &'a mut Vec<Option<Box<Feedback>>>, n: usize, ci: usize, code: &Code) -> &'a mut Feedback {
    if !matches!(fbs.get(ci), Some(Some(f)) if f.ready && f.caches.len() == code.sites.len()) {
        make_feedback(fbs, n, ci, code);
    }
    // SAFETY: the check above or `make_feedback` made slot `ci`.
    unsafe { fbs.get_unchecked_mut(ci).as_deref_mut().unwrap_unchecked() }
}

/// Make slot `ci` and its feedback: the first run of the code, or the program grew.
#[cold]
#[inline(never)]
fn make_feedback(fbs: &mut Vec<Option<Box<Feedback>>>, n: usize, ci: usize, code: &Code) {
    if ci >= fbs.len() {
        grow_fbs(fbs, n);
    }
    fbs[ci].get_or_insert_with(Box::default).init(code);
}

/// How `gen_op` ends: the first frame of the run returned (`Done`), or `ci`, `fp` and `pc` are the caller's (`reload!` follows).
enum GenExit {
    Back(usize, usize, usize),
    Done(Value),
}

/// `AsyncInit`, `Await` and `RetAsync` (`generator.rs`): as `gen_op`, in a function of their own so that `gen_op` keeps its shape.
#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn async_op(realm: &mut Realm, stack: &mut [Value], fbs: &mut [Option<Box<Feedback>>], prog: &Codes, ci: usize, fp: usize, pc: usize, op: Op, a: usize, bx: u32, c: u32, next: usize) -> Result<GenExit, Value> {
    if realm.due() {
        realm.cur = (ci, fp, pc as u32);
        let (cur, st) = (realm.cur, &stack[..]);
        realm.collect(fbs, |m| walk_frames(m, prog, st, cur.0, cur.1, cur.2));
    }
    let v = match op {
        Op::AsyncInit => {
            realm.async_init(stack, fp);
            // The same frame goes on at the next instruction.
            return Ok(GenExit::Back(ci, fp, next));
        }
        Op::Await => realm.async_await(stack, fp, ci, &prog[ci], bx, next, stack[fp + a])?,
        _ => realm.async_return(stack, fp, stack[fp + a], c != 0)?,
    };
    let (caller, dst) = (int_at(stack, fp, 5), int_at(stack, fp, 7));
    if caller == ENTRY {
        return Ok(GenExit::Done(v));
    }
    let nfp = fp - REC - prog[caller as usize].nregs as usize;
    stack[nfp + (dst & 0xffff) as usize] = v;
    Ok(GenExit::Back(caller as usize, nfp, int_at(stack, fp, 4) as usize))
}

/// `GenInit`, `Yield` and `RetGen` with the return to the caller, out of line so that the loop of `Vm::run` keeps its shape
/// (`generator.rs`). As `ret!`, for a frame that has no `new` flags (the verifier does not let a generator be constructed).
#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn gen_op(realm: &mut Realm, stack: &mut [Value], fbs: &mut [Option<Box<Feedback>>], prog: &Codes, ci: usize, fp: usize, pc: usize, op: Op, a: usize, bx: u32, c: u32, next: usize) -> Result<GenExit, Value> {
    if realm.due() {
        realm.cur = (ci, fp, pc as u32);
        let (cur, st) = (realm.cur, &stack[..]);
        realm.collect(fbs, |m| walk_frames(m, prog, st, cur.0, cur.1, cur.2));
    }
    let iter = int_at(stack, fp, 7) & ITER != 0;
    let code = &prog[ci];
    let v = match op {
        Op::GenInit => realm.gen_init(stack, fp, ci, code, bx, next)?,
        // An async generator goes on in its own frame when another request waits; else its frame is saved and the caller gets a promise.
        Op::Yield if code.gen_kind == crate::bytecode::GK_ASYNCGEN => match realm.agen_yield(stack, fp, ci, code, bx, next, stack[fp + a])? {
            Some(v) => v,
            None => return Ok(GenExit::Back(ci, fp, next)),
        },
        Op::Yield | Op::YieldResult => realm.gen_yield(stack, fp, ci, code, bx, next, stack[fp + a], iter, op == Op::YieldResult),
        _ if code.gen_kind == crate::bytecode::GK_ASYNCGEN => realm.agen_return(stack, fp, stack[fp + a], c != 0)?,
        _ => realm.gen_return(stack, fp, stack[fp + a], iter),
    };
    let (caller, dst) = (int_at(stack, fp, 5), int_at(stack, fp, 7));
    if caller == ENTRY {
        return Ok(GenExit::Done(v));
    }
    let nfp = fp - REC - prog[caller as usize].nregs as usize;
    stack[nfp + (dst & 0xffff) as usize] = v;
    Ok(GenExit::Back(caller as usize, nfp, int_at(stack, fp, 4) as usize))
}

/// The cold end of `Outcome::Enter` when `g` is no script function. With the hole as `this`, `g` is a suspended generator: push its frame on top of
/// the frame `fp` of code `ci` and give the new `ci`, `fp` and `pc`. Else the call is a `TypeError`. The code is here and not in the loop so that the
/// loop keeps its shape (`generator.rs`).
#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn gen_resume(realm: &mut Realm, stack: &mut Vec<Value>, prog: &Codes, ci: usize, fp: usize, dstw: i32, pc: usize, next: usize, g: Value, this: Value) -> Result<(usize, usize, usize), Value> {
    if !this.is_hole() {
        return Err(if realm.function_new(g).is_some() { realm.error(ErrKind::Type, "class constructor cannot be invoked without 'new'") } else { realm.error(ErrKind::Type, "not a function") });
    }
    let nf = fp + prog[ci].nregs as usize + REC;
    let (nci, rpc) = realm.gen_enter(stack, prog, nf, ci as i32, dstw, pc, next, g)?;
    realm.activate_function(record(stack, nf, 0));
    Ok((nci, nf, rpc))
}

impl Vm {
    /// Create a VM from caller-supplied bytecode.
    ///
    /// Panics if the bytecode fails verification.
    pub fn new(prog: Program, shared: Arc<SharedAtoms>) -> Vm {
        if let Err(err) = crate::verify::verify_program(&prog.codes) {
            panic!("invalid bytecode: {err}");
        }
        Self::new_with_flags(prog, shared, true)
    }

    pub(crate) fn new_compiled(prog: Program, shared: Arc<SharedAtoms>) -> Vm {
        Self::new_with_flags(prog, shared, false)
    }

    fn new_with_flags(mut prog: Program, shared: Arc<SharedAtoms>, scan: bool) -> Vm {
        let dctor = [prog.codes.len(), prog.codes.len() + 1];
        prog.codes.extend(default_ctors());
        if scan {
            scan_flags(&mut prog.codes);
        }
        let fbs = prog.codes.iter().map(|_| None).collect();
        let mut realm = Realm::new(shared);
        (realm.prog, realm.dctor) = (Rc::new(prog.codes.into()), dctor);
        realm.fn_info = (0..realm.prog.len()).map(|i| code_info(&realm.prog, i)).collect();
        Vm { realm, stack: Vec::new(), fbs, dctor, fuel: u64::MAX }
    }

    /// The feedback of code `ci`, for tests. It panics when the code did not run.
    #[cfg(test)]
    pub(crate) fn fb(&self, ci: usize) -> &Feedback {
        self.fbs[ci].as_deref().expect("the code ran")
    }

    /// A function cell for code `code` with no context.
    pub fn function(&mut self, code: usize) -> Value {
        self.realm.new_function(code, Value::UNDEFINED)
    }

    /// Call `f` with `this` and `args` from the host. The JS stack must be empty. The result is not rooted: use it before the next call
    /// into the engine. A native that wants to call a script function does not come here: see `Realm::call_function` (`reenter.rs`).
    pub fn call(&mut self, f: Value, this: Value, args: &[Value]) -> Result<Value, Exit> {
        let Vm { realm, stack, fbs, fuel, .. } = self;
        realm.fuel = *fuel;
        let r = Vm::start(realm, stack, fbs, f, this, args);
        *fuel = realm.fuel;
        r
    }

    /// Run `f` with `this` and `args` as a new entry into the interpreter, on the empty stack `stack` with the feedback `fbs` of the
    /// program. `Vm::call` uses the stack of the `Vm`, and `Realm::call_function` a machine of its own.
    pub(crate) fn start(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, f: Value, this: Value, args: &[Value]) -> Result<Value, Exit> {
        let Some((ci, ctx)) = realm.function(f) else {
            let e = realm.error(ErrKind::Type, "not a function");
            return Err(Exit::Throw(e));
        };
        Vm::start_at(realm, stack, fbs, (f, ci, ctx), this, (Value::UNDEFINED, 0), args)
    }

    /// As [`Vm::start`] for a construct call of the class or function `f` (`Realm::construct_script`): `nt` is `new.target`, and a
    /// result that is not an object is the `this` of the frame.
    pub(crate) fn start_new(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, f: Value, this: Value, nt: Value, args: &[Value]) -> Result<Value, Exit> {
        let Some((ci, ctx)) = realm.function_new(f) else {
            let e = realm.error(ErrKind::Type, "not a constructor");
            return Err(Exit::Throw(e));
        };
        Vm::start_at(realm, stack, fbs, (f, ci, ctx), this, (nt, CONSTRUCT), args)
    }

    #[inline(always)]
    fn start_at(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, (f, ci, ctx): (Value, usize, Value), this: Value, (nt, dstw): (Value, i32), args: &[Value]) -> Result<Value, Exit> {
        let previous = realm.activate_function(f);
        let prog = realm.prog.clone();
        let code = &prog[ci];
        let fp = REC;
        let need = fp + code.nregs as usize + 8;
        if stack.len() < need {
            stack.resize(need.max(256), Value::UNDEFINED);
        }
        let args_obj = if code.flags & (CF_ARGS | CF_REST) != 0 {
            realm.frame_args(code, args)
        } else {
            Value::UNDEFINED
        };
        let rec = [f, this, ctx, Value::int(0), Value::int(0), Value::int(ENTRY), Value::int(0), Value::int(dstw), nt, args_obj];
        stack[..REC].copy_from_slice(&rec);
        for i in 0..code.nparams as usize {
            stack[fp + i] = args.get(i).copied().unwrap_or(Value::UNDEFINED);
        }
        let r = Vm::run(realm, stack, fbs, &prog, ci, fp, 0);
        realm.activate_realm(previous);
        Vm::finish(realm, prog, r)
    }

    /// The end of a run that the host or `Realm::call_function` started: the stubs that a lazy compile replaced are freed when no run is
    /// active (no `&Code` can point to them then), and a stop in a nested call is the fuel.
    fn finish(realm: &mut Realm, prog: Rc<Codes>, r: Result<Value, Exit>) -> Result<Value, Exit> {
        if realm.nest == 0 && prog.has_retired() {
            drop(prog);
            if let Some(c) = Rc::get_mut(&mut realm.prog) {
                c.free_retired();
            }
        }
        match r {
            Err(Exit::Throw(e)) if e == STOP => Err(Exit::Fuel),
            r => r,
        }
    }

    /// Resume the generator `g` (the request is answered, [`Realm::gen_request`] said `Step::Enter`) as a new entry into the interpreter, on
    /// the empty stack `stack`. Gives what the generator yields or returns, with no result object ([`Realm::gen_done`] tells which).
    pub(crate) fn resume_start(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, g: Value) -> Result<Value, Exit> {
        let prog = realm.prog.clone();
        let (ci, pc) = match realm.gen_enter(stack, &prog, REC, ENTRY, 0, 0, 0, g) {
            Ok(x) => x,
            Err(e) => return Err(Exit::Throw(e)),
        };
        let previous = realm.activate_function(record(stack, REC, 0));
        let r = Vm::run(realm, stack, fbs, &prog, ci, REC, pc);
        realm.activate_realm(previous);
        Vm::finish(realm, prog, r)
    }

    /// Send `v` to the generator `g` from the host: `mode` is `MODE_NEXT`, `MODE_THROW` or `MODE_RETURN` (`generator.rs`). Gives the value that
    /// came back and whether the generator is done. The JS stack must be empty, as for [`Vm::call`].
    pub fn resume(&mut self, g: Value, mode: i32, v: Value) -> Result<(Value, bool), Exit> {
        let Vm { realm, stack, fbs, fuel, .. } = self;
        realm.fuel = *fuel;
        let r = match realm.gen_request(g, mode, v) {
            Err(e) => Err(Exit::Throw(e)),
            Ok(crate::generator::Step::Result(v, done)) => Ok((v, done)),
            Ok(crate::generator::Step::Enter) => Vm::resume_start(realm, stack, fbs, g).map(|v| (v, realm.gen_done(g))),
        };
        *fuel = realm.fuel;
        r
    }

    /// Run code `ci` (a function with no parameters and no context) as the main function.
    pub fn run_main(&mut self, ci: usize) -> Result<Value, Exit> {
        let f = self.function(ci);
        let g = self.realm.global.value();
        self.call(f, g, &[])
    }

    /// [`Realm::drop_feedback`] and the feedback of the `Vm` itself. The stack must be empty (between calls).
    pub fn drop_feedback(&mut self) -> bool {
        let done = self.realm.drop_feedback();
        if done {
            drop_idle_feedback(&mut self.fbs);
        }
        done
    }

    /// Collect now, as the gate does (for tests and the host between tasks: the stack must be empty or stopped at a safepoint).
    pub fn collect_idle(&mut self) {
        let Vm { realm, fbs, .. } = self;
        realm.collect(fbs, |_| {});
    }

    fn run(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, prog: &Codes, ci: usize, fp: usize, pc: usize) -> Result<Value, Exit> {
        // The stack and the entry frame for the errors of natives that the loop did not publish for (`error_stack.rs`); the run above gets
        // its own back when this one ends.
        let saved = (realm.es.top, realm.es.pc, realm.es.base);
        (realm.es.top, realm.es.base) = (Default::default(), stack.as_ptr() as usize);
        let r = if realm.cross_realm_enabled() {
            Self::run_loop::<true, false>(realm, stack, fbs, prog, ci, fp, pc)
        } else if Self::has_jit(realm) {
            match Self::jit_start(realm, stack, fbs, prog, ci, fp, pc) {
                Ok((ci, fp, pc)) => Self::run_loop::<false, true>(realm, stack, fbs, prog, ci, fp, pc),
                Err(e) => Err(Exit::Throw(e)),
            }
        } else {
            Self::run_loop::<false, false>(realm, stack, fbs, prog, ci, fp, pc)
        };
        (realm.es.top, realm.es.pc, realm.es.base) = saved;
        r
    }

    /// Is the compiler to machine code on (`jit`)? The loop has a copy of its own for it, so that the other copy does not count.
    fn has_jit(_realm: &Realm) -> bool {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        return _realm.jit.is_some();
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        false
    }

    /// The call that starts a run: machine code goes first, when the code has some (`jit`). Gives the place where the loop goes on.
    #[allow(unused_mut, unused_variables, clippy::ptr_arg)]
    fn jit_start(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, prog: &Codes, mut ci: usize, mut fp: usize, mut pc: usize) -> Result<(usize, usize, usize), Value> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if pc == 0
            && let code = &prog[ci]
            && let Some(at) = realm.jit_entry(feedback(fbs, prog.len(), ci, code), ci, code, 0)
        {
            let left = crate::jit::run(realm, stack, fbs, prog, at, ci, fp);
            (ci, fp, pc) = (left.ci, left.fp, left.pc);
            if let Some(e) = left.err {
                unwind(realm, prog, stack, &mut ci, &mut fp, &mut pc, e)?;
            }
        }
        Ok((ci, fp, pc))
    }

    fn run_loop<const REALMS: bool, const JIT: bool>(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, prog: &Codes, mut ci: usize, mut fp: usize, mut pc: usize) -> Result<Value, Exit> {
        loop {
            match Vm::exec::<Hot, REALMS, JIT>(realm, stack, fbs, prog, ci, fp, pc) {
                Flow::Done(r) => return r,
                Flow::Go(c, f, p) => (ci, fp, pc) = (c, f, p),
            }
        }
    }

    /// The call of the hot loop to the cold function. `#[cold]` makes LLVM treat the call as unlikely, so the spills around it stay out of
    /// the hot arms.
    #[cold]
    #[inline(never)]
    fn run_cold<const REALMS: bool>(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, prog: &Codes, ci: usize, fp: usize, pc: usize) -> Flow {
        Vm::exec::<Cold, REALMS, false>(realm, stack, fbs, prog, ci, fp, pc)
    }

    /// Separate single-realm and realm-aware loops, each with a hot and cold part. `exec::<Hot>` is the hot loop: it runs from `pc` of the frame `(ci, fp)` (0, or the resume point of a generator) until the entry
    /// frame returns. `exec::<Cold>` is the cold function: it runs the one instruction at `pc` of a cold op (`cold_ops!`) or a global cache miss and returns
    /// `Flow::Go` with the new `(ci, fp, pc)`. The macros below serve both, so an arm has one text. `M::COLD` is a constant: each copy has
    /// only its own `match`.
    ///
    /// **Where a new op goes.** A new op that is not on a hot row goes into the cold `match` (the one under `if M::COLD`) and into
    /// `cold_ops!`, by default. The hot `match` keeps the ops that run in a loop in the micro rows (`interp_load`: `loopfn`, `calls`,
    /// `fib`, `closures`, `objects`) and in the programs of the op counts (`--features op-count`, example `op_count`: `bundle_like.js` and
    /// the `eval_*.js` files). Rule of the split: the call costs about 110 to 125 instructions (measured on one cold op in a loop,
    /// `docs/internal/progress.md`, "Cold arms of `Vm::run`"), and the hot `match` gains about 0.5 to 2 instructions on each dispatch of any op. So an
    /// op that is 1 dispatch in 100 or more in one of those programs stays hot, with `cold_path()` as its first statement: `In`,
    /// `InstanceOf`, `ForInOpen`, `CreateArgs` and `Throw` (0.7% to 1.8%). An op that runs once for each function, class or declaration
    /// (`Lazy`, `DeclGlobal`, `SetFnName`, `MakeClass`, ...), a spread, a private name, `super` and an error path go cold.
    /// Why a second function: LLVM weighs every arm of one `match` the same, so the spills and the reloads that a call in a rare arm needs
    /// also hit `pc`, `fp`, `words` and `regs` in the hot arms. An arm in the cold function cannot move the hot code. Do not add a `_ =>`
    /// arm to the hot `match`: it adds a bounds check to each jump table (+9% on `loopfn`).
    ///
    /// The rules of the state across the call: the cold function gets and returns `ci`, `fp` and `pc` by value (a `&mut` would put them
    /// in memory in the hot loop). It may grow the stack, compile a function (`Op::Lazy`), enter a frame or unwind, so the hot loop calls
    /// `reload!()` after it (`regs`, `code`, `words` and `fb`). `ret!` moves `fp` first, then calls `reload!`.
    #[allow(unused_assignments, clippy::ptr_arg)]
    #[inline(never)]
    fn exec<M: Mode, const REALMS: bool, const JIT: bool>(realm: &mut Realm, stack: &mut Vec<Value>, fbs: &mut Vec<Option<Box<Feedback>>>, prog: &Codes, mut ci: usize, mut fp: usize, pc0: usize) -> M::Out {
        let mut code: &Code = &prog[ci];
        let mut words: &[u32] = &code.words;
        let mut fb: &mut Feedback = feedback(fbs, prog.len(), ci, code);
        let mut pc: usize = pc0;
        let undef = Value::UNDEFINED;
        // Register 0 of the current frame: `stack.as_mut_ptr().add(fp)`. Each time `fp` changes (`reload!`) or the stack is reallocated
        // (`ensure!`, and any native that could re-enter the VM) it must be set again; a stale `regs` is a use after free.
        // SAFETY: `fp` is in the stack: `Vm::call` and `enter!` make it hold `fp + nregs` words.
        let mut regs: *mut Value = unsafe { stack.as_mut_ptr().add(fp) };

        // Make the locals of the frame `(ci, fp)`. The feedback vector is shorter than the table when a lazy compile ran in a run above
        // this one (`grow_fbs`); the length check is the one that the index does.
        macro_rules! reload {
            () => {{
                // SAFETY: `ci` is the index of a frame on the stack. `enter!` and `Vm::start` checked it when they made the frame.
                reload!(unsafe { prog.at(ci) })
            }};
            ($c:expr) => {{
                // SAFETY: as above, the frame `fp` is inside the stack.
                regs = unsafe { stack.as_mut_ptr().add(fp) };
                code = $c;
                words = &code.words;
                fb = feedback(fbs, prog.len(), ci, code);
            }};
        }
        macro_rules! run_cold {
            () => {{
                let flow = Vm::run_cold::<REALMS>(realm, stack, fbs, prog, ci, fp, pc);
                let (nci, nfp, npc) = match flow {
                    Flow::Go(c, f, p) => (c, f, p),
                    Flow::Done(r) => return M::done(r),
                };
                (ci, fp, pc) = (nci, nfp, npc);
                // The cold function may have grown the stack, compiled a function or entered a frame: every cached local is stale.
                reload!();
                continue;
            }};
        }
        // The integer word `$k` of the frame record of the current frame (see `int_at`).
        macro_rules! rec_int {
            ($k:expr) => {
                // SAFETY: the record `REC` words below `fp` is in the stack.
                (unsafe { *regs.sub(REC - $k) }.bits() as u32 as i32)
            };
        }
        // SAFETY (`r!` and `word!`): `verify` bounds every register by `nregs` and every pc by the code, and a call or `Vm::call` makes
        // the stack hold `fp + nregs` words (`need` in `call!`). `regs` is the base of the frame (see its declaration).
        macro_rules! r {
            ($i:expr) => {
                (*unsafe { &mut *regs.add($i as usize) })
            };
        }
        macro_rules! word {
            ($i:expr) => {
                unsafe { *words.get_unchecked($i) }
            };
        }
        macro_rules! global_cache {
            ($site:expr) => {
                // SAFETY: the verifier bounds the site by code.sites. Entry and reload pair it with
                // feedback of that length. Lazy replacement resets the feedback before reload.
                unsafe { fb.caches.get_unchecked($site) }
            };
        }
        // Throw `e` at the current instruction.
        macro_rules! throw {
            ($e:expr) => {{
                let e: Value = $e;
                std::hint::cold_path();
                match unwind(realm, prog, stack, &mut ci, &mut fp, &mut pc, e) {
                    Ok(()) => {
                        reload!();
                        continue;
                    }
                    Err(e) => return M::done(Err(Exit::Throw(e))),
                }
            }};
        }
        macro_rules! err {
            ($kind:expr, $($msg:tt)*) => {{
                let e = realm.error($kind, &format!($($msg)*));
                throw!(e)
            }};
        }
        macro_rules! tri {
            ($e:expr) => {
                match $e {
                    Ok(v) => v,
                    Err(e) => throw!(e),
                }
            };
        }
        // An op that allocates collects first, when the heap is past the limit.
        macro_rules! gate {
            () => { gate!(false) };
            ($early:expr) => {
                if realm.due() || $early {
                    std::hint::cold_path();
                    realm.cur = (ci, fp, pc as u32);
                    let (cur, st) = (realm.cur, &stack[..]);
                    realm.collect(&mut fbs[..], |m| walk_frames(m, prog, st, cur.0, cur.1, cur.2));
                    fb = fbs[ci].as_deref_mut().expect("the feedback of the running code");
                }
            };
        }
        // Before a native runs: the frame of the call, for the stack of an error that the native makes (`error_stack.rs`).
        macro_rules! publish {
            () => {
                (realm.es.top.0, realm.es.pc) = (regs as *const Value, pc as u32)
            };
        }
        // The canonical atom of this realm for `code.atoms[ai]`.
        macro_rules! atom {
            ($ai:expr) => {{
                let ai = $ai as usize;
                match fb.names[ai] {
                    Some(s) => s,
                    None => {
                        let s = realm.atoms.adopt(code.atoms[ai]);
                        fb.names[ai] = Some(s);
                        s
                    }
                }
            }};
        }
        macro_rules! name {
            ($site:expr) => {
                atom!(code.sites[$site])
            };
        }
        // `dst = recv.name` at `site`: the cache hit, else the realm.
        macro_rules! get_field {
            ($dst:expr, $recv:expr, $site:expr, $next:expr) => {{
                let recv: Value = $recv;
                // SAFETY: the registers hold live values (see the module comment).
                if let Some((o, shape)) = unsafe { Obj::from_value_shape(recv) } {
                    let c = &fb.caches[$site];
                    if c.shape == shape {
                        // SAFETY: the entry was made by `Obj::loc` for an object of this shape id.
                        r!($dst) = unsafe { o.read_loc(c.loc) };
                        pc = $next;
                        continue;
                    }
                    // A prototype entry (`interp_rt.rs`): the record has shape 0 and the receiver shape in `to`.
                    if c.to == shape
                        && let Some(h) = fb.protos.get(c.loc as usize)
                        && h.epoch == realm.shapes.proto_epoch()
                    {
                        // SAFETY: the epoch is current, so `holder` is alive and `loc` is its slot (`Obj::loc_now`).
                        r!($dst) = unsafe { h.holder.read_loc(h.loc) };
                        pc = $next;
                        continue;
                    }
                }
                if fb.caches[$site].len && let Some(v) = Realm::fast_len(recv) {
                    r!($dst) = v;
                    pc = $next;
                    continue;
                }
                gate!();
                let n = name!($site);
                match tri!(realm.get_field_slow(fb, $site, n, recv)) {
                    Got::Val(v) => {
                        r!($dst) = v;
                        pc = $next;
                    }
                    Got::Get(g) => call_get!(g, recv, $dst, $next),
                }
            }};
        }
        macro_rules! set_field {
            ($recv:expr, $val:expr, $site:expr, $next:expr) => {
                set_field!($recv, $val, $site, $next, |_n| {})
            };
            ($recv:expr, $val:expr, $site:expr, $next:expr, |$nm:ident| $pre:block) => {{
                let (recv, val): (Value, Value) = ($recv, $val);
                // SAFETY: the registers hold live values.
                if let Some((o, shape)) = unsafe { Obj::from_value_shape(recv) } {
                    let c = &fb.caches[$site];
                    if c.shape == shape {
                        // SAFETY: the entry was made by `Obj::loc` for an object of this shape id; an add entry has an inline slot. A write
                        // of a slot that the shape does not have yet is harmless: the add that follows a refusal writes it again.
                        // `set_shape_id` refuses an object that a prototype entry depends on (`F_PROTO`).
                        unsafe {
                            o.write_loc(c.loc, val);
                            if c.to == 0 || o.set_shape_id(c.to) {
                                pc = $next;
                                continue;
                            }
                        }
                    }
                }
                gate!();
                let n = name!($site);
                {
                    let $nm = n;
                    $pre
                }
                match tri!(realm.set_field_slow(fb, $site, n, recv, val)) {
                    Put::Done => pc = $next,
                    Put::Set(f) => call_set!(f, recv, val, $next),
                    Put::Fail => {
                        if code.strict {
                            err!(ErrKind::Type, "cannot assign to a read-only property or a property with no setter")
                        }
                        pc = $next;
                    }
                }
            }};
        }
        // The slow path of `SetGlobal` and `SetGlobalS`: a global lexical binding, a cache entry, a setter, a write that fails.
        macro_rules! set_global {
            ($strict:expr, $v:expr, $site:expr, $next:expr) => {{
                gate!();
                let n = name!($site);
                let v: Value = $v;
                match tri!(realm.set_global_slow(fb, $site, n, v, $strict)) {
                    Put::Done => pc = $next,
                    Put::Set(f) => call_set!(f, realm.global.value(), v, $next),
                    Put::Fail => {
                        if code.strict {
                            err!(ErrKind::Type, "cannot assign to a read-only property or a property with no setter")
                        }
                        pc = $next;
                    }
                }
            }};
        }
        // Binary arithmetic: two integers, two numbers, else the realm.
        macro_rules! arith {
            ($a:expr, $x:expr, $y:expr, $next:expr, |$i:ident, $j:ident| $int:expr, |$f:ident, $g:ident| $dbl:expr, $slow:expr) => {{
                let (x, y): (Value, Value) = ($x, $y);
                r!($a) = if let (Some($i), Some($j)) = (x.as_int(), y.as_int()) {
                    $int
                } else if let (Some($f), Some($g)) = (x.as_f64(), y.as_f64()) {
                    $dbl
                } else {
                    gate!();
                    tri!(($slow)(&mut *realm, x, y))
                };
                pc = $next;
            }};
        }
        macro_rules! op_add {
            ($a:expr, $x:expr, $y:expr, $next:expr) => {
                op_add!($a, $x, $y, $next, Realm::add_slow)
            };
            ($a:expr, $x:expr, $y:expr, $next:expr, $slow:expr) => {
                arith!($a, $x, $y, $next, |i, j| i.checked_add(j).map_or_else(|| Value::number(i as f64 + j as f64), Value::int), |f, g| Value::number(f + g), $slow)
            };
        }
        macro_rules! op_sub {
            ($a:expr, $x:expr, $y:expr, $next:expr) => {
                arith!($a, $x, $y, $next, |i, j| i.checked_sub(j).map_or_else(|| Value::number(i as f64 - j as f64), Value::int), |f, g| Value::number(f - g), |rt: &mut Realm, x, y| rt.numeric_binary(Op::Sub, x, y))
            };
        }
        macro_rules! op_mul {
            ($a:expr, $x:expr, $y:expr, $next:expr) => {
                arith!($a, $x, $y, $next, |i, j| imul(i, j), |f, g| Value::number(f * g), |rt: &mut Realm, x, y| rt.numeric_binary(Op::Mul, x, y))
            };
        }
        macro_rules! op_div {
            ($a:expr, $x:expr, $y:expr, $next:expr) => {
                arith!($a, $x, $y, $next, |i, j| Realm::num(i as f64 / j as f64), |f, g| Value::number(f / g), |rt: &mut Realm, x, y| rt.numeric_binary(Op::Div, x, y))
            };
        }
        macro_rules! op_mod {
            ($a:expr, $x:expr, $y:expr, $next:expr) => {
                arith!($a, $x, $y, $next, |i, j| imod(i, j), |f, g| Value::number(f % g), |rt: &mut Realm, x, y| rt.numeric_binary(Op::Mod, x, y))
            };
        }
        macro_rules! op_exp {
            ($a:expr, $x:expr, $y:expr, $next:expr) => {
                arith!($a, $x, $y, $next, |i, j| Realm::num(pow(i as f64, j as f64)), |f, g| Value::number(pow(f, g)), |rt: &mut Realm, x, y| rt.numeric_binary(Op::Exp, x, y))
            };
        }
        macro_rules! bitop {
            ($a:expr, $x:expr, $y:expr, $next:expr, $op:ident, |$i:ident, $j:ident| $e:expr) => {{
                let (x, y): (Value, Value) = ($x, $y);
                r!($a) = if let (Some($i), Some($j)) = (x.as_int(), y.as_int()) {
                    $e
                } else if let (Some(p), Some(q)) = (x.as_f64(), y.as_f64()) {
                    let ($i, $j) = (Realm::to_int32(p), Realm::to_int32(q));
                    $e
                } else {
                    gate!();
                    tri!(realm.numeric_binary(Op::$op, x, y))
                };
                pc = $next;
            }};
        }
        // The order of two values: `Some(ord)`, or `None` for a NaN.
        macro_rules! cmp {
            ($x:expr, $y:expr) => {{
                let (x, y): (Value, Value) = ($x, $y);
                if let (Some(i), Some(j)) = (x.as_int(), y.as_int()) {
                    Some(i.cmp(&j))
                } else if let (Some(f), Some(g)) = (x.as_f64(), y.as_f64()) {
                    f.partial_cmp(&g)
                } else {
                    tri!(realm.compare(x, y))
                }
            }};
        }
        macro_rules! jump {
            ($cond:expr, $next:expr, $off:expr) => {{
                pc = if $cond { ($next as isize + $off as isize) as usize } else { $next };
            }};
        }
        macro_rules! seq {
            ($x:expr, $y:expr) => {{
                let (x, y): (Value, Value) = ($x, $y);
                if let (Some(i), Some(j)) = (x.as_int(), y.as_int()) { i == j } else { realm.strict_eq(x, y) }
            }};
        }
        macro_rules! ctx_hops {
            (0) => {
                Realm::ctx(stack[fp - REC + 2]).expect("a context")
            };
            ($hops:expr) => {{
                let mut c = Realm::ctx(stack[fp - REC + 2]).expect("a context");
                for _ in 0..$hops {
                    c = Realm::ctx(c.get(0)).expect("a parent context");
                }
                c
            }};
        }
        macro_rules! tdz {
            ($v:expr, $ai:expr) => {
                if $v.is_hole() {
                    let n = realm.text(code.atoms[$ai as usize]);
                    err!(ErrKind::Reference, "cannot access '{}' before initialization", n)
                }
            };
        }
        // Make sure that the stack has `$need` words.
        macro_rules! ensure {
            ($need:expr) => {{
                let need: usize = $need;
                if need > stack.len() {
                    if need > MAX_STACK {
                        err!(ErrKind::Range, "maximum call stack size exceeded")
                    }
                    let grown = need.max(2 * stack.len()).min(MAX_STACK + 8);
                    stack.resize(grown, undef);
                    (realm.es.top, realm.es.base) = (Default::default(), stack.as_ptr() as usize);
                    // SAFETY: the stack was reallocated; the frame `fp` is inside it.
                    regs = unsafe { stack.as_mut_ptr().add(fp) };
                }
            }};
        }
        // Push the frame of code `$ni` on top of the current one and make it the current frame (the caller sets `pc`). The `$argc`
        // arguments are at the stack index `$ab` (the registers of the caller, or values staged at the new frame). `$dstw`: the register
        // of the caller that gets the result, and the flags. `$callpc`: the key of the caller's root map. `$next`: where the caller goes on.
        macro_rules! enter {
            ($callee:expr, $ni:expr, $cctx:expr, $this:expr, $nt:expr, $dstw:expr, $callpc:expr, $next:expr, $ab:expr, $argc:expr) => {{
                let ncode = &prog[$ni];
                let new_fp = fp + code.nregs as usize + REC;
                ensure!(new_fp + ncode.nregs as usize + 8);
                let (np, argc, ab) = (ncode.nparams as usize, $argc as usize, $ab as usize);
                let (callee, this, nt): (Value, Value, Value) = ($callee, $this, $nt);
                if REALMS { realm.activate_function(callee); }
                let argsw = if ncode.flags & (CF_ARGS | CF_REST) != 0 {
                    realm.frame_args(ncode, &stack[ab..ab + argc])
                } else {
                    undef
                };
                let given = np.min(argc);
                // SAFETY: `ensure!` made the stack hold `new_fp + nregs + 8` words, so the record, the `np` parameters and the registers
                // are inside it. The arguments are at `ab..ab + given`, which ends below `new_fp - REC` (the registers of the caller) or
                // is at `new_fp` itself (staged); a forward copy is right in both cases.
                unsafe {
                    let base = stack.as_mut_ptr();
                    let rec = base.add(new_fp - REC);
                    rec.write(callee);
                    rec.add(1).write(this);
                    rec.add(2).write($cctx);
                    rec.add(3).write(Value::int($callpc as i32));
                    rec.add(4).write(Value::int($next as i32));
                    rec.add(5).write(Value::int(ci as i32));
                    rec.add(6).write(Value::int(0));
                    rec.add(7).write(Value::int($dstw as i32));
                    rec.add(8).write(nt);
                    rec.add(9).write(argsw);
                    let (dst, src) = (base.add(new_fp), base.add(ab));
                    let mut i = 0;
                    while i < given {
                        dst.add(i).write(src.add(i).read());
                        i += 1;
                    }
                    while i < np {
                        dst.add(i).write(undef);
                        i += 1;
                    }
                }
                ci = $ni;
                fp = new_fp;
                reload!(ncode);
            }};
        }
        macro_rules! call_err {
            ($callee:expr) => {{
                if realm.function_new($callee).is_some() {
                    err!(ErrKind::Type, "class constructor cannot be invoked without 'new'")
                } else {
                    err!(ErrKind::Type, "not a function")
                }
            }};
            ($callee:expr, $reg:expr) => {{
                if realm.function_new($callee).is_some() {
                    err!(ErrKind::Type, "class constructor cannot be invoked without 'new'")
                } else {
                    let e = realm.named_error(code, pc, $reg as usize, "is not a function");
                    throw!(e)
                }
            }};
        }
        // Call the native function `$callee` (`builtins.rs`) with the `$argc` arguments at the stack index `$ab`; the result goes to
        // register `$dst`. A native may ask for a call (`Outcome::Enter`), which is a frame as for any call. Ends with `continue`.
        macro_rules! native_call {
            ($id:expr, $callee:expr, $this:expr, $ab:expr, $argc:expr, $dst:expr, $next:expr) => {{
                gate!();
                let (callee, this): (Value, Value) = ($callee, $this);
                let (ab, argc) = ($ab as usize, $argc as usize);
                publish!();
                match tri!(realm.call_native_id($id, callee, this, &stack[ab..ab + argc])) {
                    Outcome::Val(v) => {
                        r!($dst) = v;
                        pc = $next;
                    }
                    Outcome::Enter { f, this } => {
                        let Some((ni, cctx)) = realm.function(f) else {
                            // `next`, `return` or `throw` of a generator (the hole as `this`): its frame goes on top of this one. Else not a function.
                            match gen_resume(realm, stack, prog, ci, fp, ($dst as i32) | ITER, pc, $next, f, this) {
                                Ok((nci, nfp, rpc)) => return M::go(nci, nfp, rpc),
                                Err(e) => throw!(e),
                            }
                        };
                        let len = realm.tail_args.len();
                        let nf = fp + code.nregs as usize + REC;
                        ensure!(nf + len + 8);
                        stack[nf..nf + len].copy_from_slice(&realm.tail_args);
                        enter!(f, ni, cctx, this, undef, $dst as i32, pc, $next, nf, len);
                        pc = 0;
                    }
                }
                continue;
            }};
        }
        // Call the helper `$h` of the prelude with the arguments in `realm.tail_args`; the result goes to register `$dst`.
        macro_rules! enter_helper {
            ($h:expr, $dst:expr, $next:expr) => {{
                let f = realm.pre[$h];
                let f = if f.is_undefined() { tri!(realm.pre_make($h)) } else { f };
                let Some((ni, cctx)) = realm.function(f) else { call_err!(f) };
                let len = realm.tail_args.len();
                let nf = fp + code.nregs as usize + REC;
                ensure!(nf + len + 8);
                stack[nf..nf + len].copy_from_slice(&realm.tail_args);
                enter!(f, ni, cctx, undef, undef, $dst as i32, pc, $next, nf, len);
                pc = 0;
                continue;
            }};
        }
        // At a call (`pc` is 0) or after a back edge: go on in machine code, when the code has some there (`jit`).
        macro_rules! jit_at {
            () => {
                #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
                if JIT && let Some(at) = realm.jit_entry(fb, ci, code, pc) {
                    let left = crate::jit::run(realm, stack, fbs, prog, at, ci, fp);
                    (ci, fp, pc) = (left.ci, left.fp, left.pc);
                    reload!();
                    if let Some(e) = left.err {
                        throw!(e);
                    }
                }
            };
        }
        // Call with a frame record. `$argbase`: the first argument register. `$this`: the value of `this`.
        macro_rules! call {
            ($a:expr, $b:expr, $argbase:expr, $argc:expr, $this:expr, $next:expr) => {{
                let callee: Value = r!($b);
                let Some((ni, cctx)) = realm.function(callee) else {
                    if let Some(id) = realm.native_id(callee) {
                        native_call!(id, callee, $this, fp + $argbase as usize, $argc, $a, $next)
                    }
                    call_err!(callee, $b)
                };
                enter!(callee, ni, cctx, $this, undef, $a as i32, pc, $next, fp + $argbase as usize, $argc);
                pc = 0;
                jit_at!();
                continue;
            }};
        }
        // A construct call. `this` comes from `$nt.prototype`, unless the callee is a derived class. A base class runs its fields first.
        macro_rules! construct {
            ($callee:expr, $ni:expr, $cctx:expr, $nt:expr, $dst:expr, $next:expr, $ab:expr, $argc:expr, $flag:expr) => {{
                let callee: Value = $callee;
                if prog[$ni].noctor {
                    err!(ErrKind::Type, "not a constructor")
                }
                construct!(@go callee, $ni, $cctx, $nt, $dst, $next, $ab, $argc, $flag)
            }};
            ($reg:expr; $callee:expr, $ni:expr, $cctx:expr, $nt:expr, $dst:expr, $next:expr, $ab:expr, $argc:expr, $flag:expr) => {{
                let callee: Value = $callee;
                if prog[$ni].noctor {
                    let e = realm.named_error(code, pc, $reg as usize, "is not a constructor");
                    throw!(e)
                }
                construct!(@go callee, $ni, $cctx, $nt, $dst, $next, $ab, $argc, $flag)
            }};
            (@go $callee:expr, $ni:expr, $cctx:expr, $nt:expr, $dst:expr, $next:expr, $ab:expr, $argc:expr, $flag:expr) => {{
                let callee: Value = $callee;
                let derived = Realm::obj(callee).is_some_and(|f| f.has_flag(F_DERIVED));
                let this = if derived { undef } else { tri!(realm.new_this($nt)) };
                enter!(callee, $ni, $cctx, this, $nt, ($dst as i32) | CONSTRUCT | $flag, pc, $next, $ab, $argc);
                if !derived && let Some((fi, fctx, ff)) = realm.fields_of(callee) {
                    if code.is_stub() {
                        std::hint::cold_path();
                        // A field can make an object of this class. That would compile the constructor, and the frame here, made for the
                        // stub, would have another size than its code says. So the constructor is compiled first.
                        pc = 0;
                        let kept = decode(words, 0).is_ok_and(|(i, _)| i.a == 0);
                        if let Err(m) = realm.compile_stub(prog, stack, fbs, ci, fp, kept, code.nparams as usize) {
                            err!(ErrKind::Plain, "{m}")
                        }
                        reload!();
                    }
                    enter!(ff, fi, fctx, this, undef, code.nregs as i32, NOPC as usize, 0usize, 0usize, 0usize);
                }
                pc = 0;
                continue;
            }};
        }
        // Run the getter `$g` with `this` and go on at `$next`; its result goes to register `$dst`.
        macro_rules! call_get {
            ($g:expr, $this:expr, $dst:expr, $next:expr) => {{
                let g: Value = $g;
                let this: Value = $this;
                let Some((ni, cctx)) = realm.function(g) else {
                    // A getter written in Rust (`Symbol.prototype.description`, the flag getters of `RegExp.prototype`), or no function: the nested call runs it or throws.
                    std::hint::cold_path();
                    r!($dst) = tri!(realm.call_function(g, this, &[]));
                    return M::go(ci, fp, $next);
                };
                enter!(g, ni, cctx, this, undef, $dst as i32, pc, $next, fp, 0usize);
                pc = 0;
                continue;
            }};
        }
        // Run the setter `$f` with `this` and the value `$v`; the result goes to the dead word past the registers.
        macro_rules! call_set {
            ($f:expr, $this:expr, $v:expr, $next:expr) => {{
                let (f, this, v): (Value, Value, Value) = ($f, $this, $v);
                let Some((ni, cctx)) = realm.function(f) else {
                    // A setter written in Rust (a host function), or no function: the nested call runs it or throws.
                    std::hint::cold_path();
                    tri!(realm.call_setter_slow(f, this, v));
                    return M::go(ci, fp, $next);
                };
                let nf = fp + code.nregs as usize + REC;
                ensure!(nf + 8);
                stack[nf] = v;
                enter!(f, ni, cctx, this, undef, code.nregs as i32, pc, $next, nf, 1usize);
                pc = 0;
                continue;
            }};
        }
        macro_rules! run_cold {
            () => {{
                let flow = Vm::run_cold::<REALMS>(realm, stack, fbs, prog, ci, fp, pc);
                let (nci, nfp, npc) = match flow {
                    Flow::Go(c, f, p) => (c, f, p),
                    Flow::Done(r) => return M::done(r),
                };
                (ci, fp, pc) = (nci, nfp, npc);
                // The cold function may have grown the stack, compiled a function or entered a frame: every cached local is stale.
                reload!();
                continue;
            }};
        }
        // The arguments of `CallSpread` and the like: the elements of the array `$arr`, staged where the new frame goes.
        macro_rules! stage_array {
            ($arr:expr) => {{
                let arr = Realm::obj($arr).expect("an array");
                let len = arr.len() as usize;
                let nf = fp + code.nregs as usize + REC;
                ensure!(nf + len + 8);
                if arr.with_dense(|v| v.len() == len && !v.contains(&Value::HOLE) && { stack[nf..nf + len].copy_from_slice(v); true }) != Some(true) {
                    for i in 0..len {
                        stack[nf + i] = arr.get_element(i as u32).unwrap_or(undef);
                    }
                }
                (nf, len)
            }};
        }
        // The home object of the running function (`super.x` starts at its prototype).
        macro_rules! home {
            () => {
                Realm::obj(record(stack, fp, 0)).map_or(undef, |f| f.slot(&realm.shapes, 2))
            };
        }
        macro_rules! ret {
            ($v:expr) => {{
                let mut v: Value = $v;
                let caller = rec_int!(5);
                let dst = rec_int!(7);
                if dst & CONSTRUCT != 0 && Realm::obj(v).is_none() {
                    v = record(stack, fp, 1);
                }
                if caller == ENTRY {
                    return M::done(Ok(v));
                }
                pc = rec_int!(4) as usize;
                ci = caller as usize;
                // SAFETY: as in `reload!`: `ci` is a frame that the stack holds. `fp` moves before the reload, which sets `regs` from it.
                let ccode = unsafe { prog.at(ci) };
                fp -= REC + ccode.nregs as usize;
                if REALMS { realm.activate_function(record(stack, fp, 0)); }
                reload!(ccode);
                r!(dst & 0xffff) = v;
                continue;
            }};
        }

        // One instruction. `$a`, `$b`, `$c`: the fields; `$bx`: the 16 (wide: 32) bits of `Abx`; `$sbx`: the same signed; `$sb`, `$sc`:
        // `b`, `c` signed; `$sj`: the offset of `Sj`; `$x`: the extra word; `$n`: the words before `x`.
        macro_rules! step {
            ($op:expr, $a:expr, $b:expr, $c:expr, $bx:expr, $sbx:expr, $sb:expr, $sc:expr, $sj:expr, $x:expr, $n:expr) => {{
                // The fields are macros, not variables: each arm decodes only what it uses (a variable would be decoded before the
                // jump to the arm, for every op).
                macro_rules! a { () => { ($a) } }
                macro_rules! b { () => { ($b) } }
                macro_rules! c { () => { ($c) } }
                macro_rules! bx { () => { ($bx) } }
                macro_rules! sbx { () => { ($sbx) } }
                macro_rules! sb { () => { ($sb) } }
                macro_rules! sc { () => { ($sc) } }
                macro_rules! sj { () => { ($sj) } }
                let next: usize = pc + $n;
                // The word after the extra word. A macro, not a variable: only the ops with an extra word compute it.
                macro_rules! nextx { () => { (next + 1) } }
                // SAFETY: `verify` accepted the code, and it rejects a byte that is no opcode; the loop reaches only the first word of
                // an instruction (the start of the code, or a verified jump target, or the word after an instruction).
                let opv: Op = unsafe { std::mem::transmute::<u8, Op>($op) };
                // Cost rule (docs/internal/progress.md, "Stable code of the hot loop"): LLVM weighs every arm of this match the same, so the
                // spills and reloads that a call in a rare arm needs also hit the loop state (`pc`, `fp`, `words`, the stack base) of the hot
                // arms. An arm of a rare op starts with `cold_path()`, as do the `throw!` and `gate!` slow paths. Then an edit in such an arm
                // does not move the hot rows. Put `cold_path()` first in each new arm of a rare op, and measure `objects` after a change here.
                // The rare ops that run once for each function, class or declaration are in the cold `match` under `if M::COLD`, and `cold_ops!`
                // names them: see `Vm::exec` for the rule of the split. Put a new rare op there.
                if M::COLD {
                    match opv {
                        Op::AddKey => op_add!(a!(), r!(b!()), r!(c!()), next, Realm::add_key_slow),
                        Op::GetGlobal => {
                            gate!();
                            let n = name!(bx!());
                            match tri!(realm.get_global_slow(fb, bx!(), n)) {
                                Got::Val(v) => {
                                    r!(a!()) = v;
                                    pc = next;
                                }
                                Got::Get(f) => call_get!(f, realm.global.value(), a!(), next),
                            }
                        }
                        Op::SetGlobal | Op::SetGlobalS => {
                            set_global!(opv == Op::SetGlobalS, r!(a!()), bx!(), next);
                        }
                        Op::NewDataLit => {
                            std::hint::cold_path();
                            gate!();
                            r!(a!()) = tri!(code.data[bx!()].build(realm));
                            pc = next;
                        }
                        Op::LoadThisS => {
                            let t = record(stack, fp, 1);
                            let t = if t.is_undefined() || t.is_null() {
                                realm.global.value()
                            } else if Realm::obj(t).is_some() {
                                t
                            } else {
                                std::hint::cold_path();
                                gate!();
                                let object = tri!(realm.to_object(t)).value();
                                stack[fp - REC + 1] = object;
                                object
                            };
                            r!(a!()) = t;
                            pc = next;
                        }
                        Op::DeclEval => {
                            std::hint::cold_path();
                            gate!();
                            let o = if a!() == 0 { realm.global.value() } else { ctx_hops!(a!() - 1).get(1) };
                            tri!(realm.declare_eval(o, name!(bx!()), a!() == 0));
                            pc = next;
                        }
                        Op::InitEval => {
                            std::hint::cold_path();
                            gate!();
                            let o = if b!() == 0 { realm.global.value() } else { ctx_hops!(b!() - 1).get(1) };
                            tri!(realm.set_prop(o, Key::Name(name!(c!())), r!(a!())));
                            pc = next;
                        }
                        Op::InitEvalScope => {
                            std::hint::cold_path();
                            let o = Realm::obj(r!(a!())).expect("an eval scope");
                            o.set_proto(&mut realm.shapes, None);
                            pc = next;
                        }
                        Op::ScopeGet => {
                            std::hint::cold_path();
                            gate!();
                            let value = tri!(realm.get_scope_binding(r!(b!()), name!(c!()), code.strict));
                            r!(a!()) = value;
                            pc = next;
                        }
                        Op::ScopeSet => {
                            std::hint::cold_path();
                            gate!();
                            tri!(realm.set_scope_binding(r!(a!()), name!(c!()), r!(b!()), code.strict));
                            pc = next;
                        }
                        Op::EvalCall => {
                            std::hint::cold_path();
                            gate!();
                            let callee = r!(b!());
                            let arr = r!(b!() + 2);
                            let value = if realm.is_eval(callee) {
                                let v = Realm::obj(arr).and_then(|a| a.get_element(0)).unwrap_or(undef);
                                tri!(realm.direct_eval(v, record(stack, fp, 1), record(stack, fp, 2), code.eval_scopes[($x) as usize].clone(), code.strict, c!() != 0))
                            } else {
                                let this = r!(b!() + 1);
                                let (nf, len) = stage_array!(arr);
                                tri!(realm.call_function(callee, this, &stack[nf..nf + len]))
                            };
                            r!(a!()) = value;
                            pc = nextx!();
                        }
                        Op::ScopeObject => {
                            std::hint::cold_path();
                            gate!();
                            r!(a!()) = tri!(realm.to_object(r!(b!()))).value();
                            pc = next;
                        }
                        Op::FindScope => {
                            std::hint::cold_path();
                            gate!();
                            let o = ctx_hops!(b!()).get(1);
                            let n = name!(($x) as usize);
                            r!(a!()) = tri!(realm.scope_binding(o, n, c!() == 1));
                            pc = nextx!();
                        }
                        Op::GetName => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(bx!());
                            r!(a!()) = tri!(realm.get_name(n, false));
                            pc = next;
                        }
                        Op::SetName => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(bx!());
                            tri!(realm.set_name(n, r!(a!())));
                            pc = next;
                        }
                        Op::TypeofName => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(bx!());
                            let v = tri!(realm.get_name(n, true));
                            r!(a!()) = realm.typeof_name(v);
                            pc = next;
                        }
                        Op::TypeofGlobal => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(bx!());
                            let v = tri!(realm.typeof_global(fb, bx!(), n));
                            r!(a!()) = realm.typeof_name(v);
                            pc = next;
                        }
                        Op::DeleteGlobal => {
                            std::hint::cold_path();
                            gate!();
                            let (g, n) = (realm.global.value(), name!(bx!()));
                            r!(a!()) = Value::bool(!realm.has_lex(n) && tri!(realm.delete_prop(g, Key::Name(n))));
                            pc = next;
                        }
                        Op::Delete => {
                            std::hint::cold_path();
                            let o = r!(b!());
                            if o.is_undefined() || o.is_null() {
                                err!(ErrKind::Type, "cannot delete a property of undefined or null")
                            }
                            let k = tri!(realm.key_of(r!(c!())));
                            let ok = tri!(realm.delete_prop(r!(b!()), k));
                            if !ok && code.strict {
                                err!(ErrKind::Type, "cannot delete a property that is not configurable")
                            }
                            r!(a!()) = Value::bool(ok);
                            pc = next;
                        }
                        Op::Exp => { std::hint::cold_path(); op_exp!(a!(), r!(b!()), r!(c!()), next) }
                        Op::ThrowConst => {
                            std::hint::cold_path();
                            let n = realm.text(code.atoms[bx!()]);
                            err!(ErrKind::Type, "assignment to constant variable '{}'", n)
                        }
                        Op::DeclGlobal => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(bx!());
                            let g = realm.global;
                            if realm.has_lex(n) {
                                let t = realm.text(n);
                                err!(ErrKind::Syntax, "Identifier '{t}' has already been declared")
                            }
                            // An own property of the global object: an inherited one (`__proto__`) does not count.
                            if realm.get_own(g, Key::Name(n)).is_none() {
                                tri!(realm.define_attrs(g, Key::Name(n), A_W | A_E, undef));
                            }
                            pc = next;
                        }
                        Op::CheckLex => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(bx!());
                            tri!(realm.check_lex(n));
                            pc = next;
                        }
                        Op::DeclLex | Op::DeclLexC => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(bx!());
                            let cx = stack[fp - REC + 2];
                            tri!(realm.declare_lex(n, cx, a!() as u32, opv == Op::DeclLexC));
                            pc = next;
                        }
                        Op::CreateRest => {
                            std::hint::cold_path();
                            gate!();
                            r!(a!()) = realm.rest_of(record(stack, fp, 9), b!());
                            pc = next;
                        }
                        Op::Lazy => {
                            std::hint::cold_path();
                            // Compile the function and run its code from pc 0, in this frame. The compile adds to `prog` and may grow the
                            // stack and `fbs`: `reload!` makes the locals again. No collection runs here (no `gate!`).
                            if let Err(m) = realm.compile_stub(prog, stack, fbs, ci, fp, a!() == 0, code.nparams as usize) {
                                // A plain `Error`, not a `SyntaxError`: the text has no early error (the pre-parse found none), and a script (or a
                                // test262 test that expects a `SyntaxError`) must not take a limit of the compiler for one.
                                err!(ErrKind::Plain, "{m}")
                            }
                            reload!();
                            pc = 0;
                            continue;
                        }
                        Op::GenInit | Op::Yield | Op::YieldResult | Op::RetGen => {
                            std::hint::cold_path();
                            match gen_op(realm, stack, fbs, prog, ci, fp, pc, opv, a!(), bx!() as u32, c!() as u32, next) {
                                Ok(GenExit::Back(nci, nfp, npc)) => {
                                    (ci, fp, pc) = (nci, nfp, npc);
                                    if REALMS { realm.activate_function(record(stack, fp, 0)); }
                                    reload!();
                                    continue;
                                }
                                Ok(GenExit::Done(v)) => return M::done(Ok(v)),
                                Err(e) => throw!(e),
                            }
                        }
                        Op::AsyncInit | Op::Await | Op::RetAsync => {
                            std::hint::cold_path();
                            match async_op(realm, stack, fbs, prog, ci, fp, pc, opv, a!(), bx!() as u32, c!() as u32, next) {
                                Ok(GenExit::Back(nci, nfp, npc)) => {
                                    (ci, fp, pc) = (nci, nfp, npc);
                                    if REALMS { realm.activate_function(record(stack, fp, 0)); }
                                    reload!();
                                    continue;
                                }
                                Ok(GenExit::Done(v)) => return M::done(Ok(v)),
                                Err(e) => throw!(e),
                            }
                        }
                        Op::IterOpen => {
                            let mut it = r!(b!());
                            let string = Realm::str_of(it).is_some();
                            if string {
                                // A string is iterated by code points: walk an array of them.
                                gate!();
                                let vals = tri!(realm.iter_values(it));
                                it = Obj::array(&mut realm.heap, &realm.shapes, realm.state.s_array, &vals).expect("memory").value();
                            }
                            let fast_array = !string && c!() == 0 && Realm::obj(it).is_some_and(|o| realm.plain_array_iterator(o));
                            // A generator is stepped by `IterNext` itself (`undefined` where an array has its index): see `generator.rs`.
                            let index = if string || fast_array {
                                Value::int(0)
                            } else if Realm::is_generator(it) {
                                undef
                            } else {
                                std::hint::cold_path();
                                gate!();
                                let Some(m) = tri!(realm.iter_method(it)) else {
                                    let e = realm.named_error(code, pc, b!() as usize, "is not iterable");
                                    throw!(e)
                                };
                                let (i, k) = tri!(realm.iter_open_method(it, m));
                                it = i;
                                k
                            };
                            r!(a!()) = it;
                            r!(a!() + 1) = index;
                            r!(a!() + 2) = Value::bool(fast_array);
                            pc = next;
                        }
                        Op::IterNext => {
                            // The hot arm found a hole. Get the value from the prototype chain.
                            let base = $x as usize;
                            let i = r!(base + 1).as_int().expect("an array index");
                            r!(base + 1) = Value::int(i + 1);
                            gate!();
                            r!(a!()) = tri!(realm.get_prop(r!(base), Key::Idx(i as u32)));
                            pc = nextx!();
                        }
                        Op::IterClose => {
                            std::hint::cold_path();
                            // The loop leaves early (`c` = 1: with a throw): `return()` of the iterator, so a generator runs its `finally` blocks.
                            if let Some(i) = r!(a!() + 1).as_int() {
                                if r!(a!() + 2) == Value::bool(true) {
                                    tri!(realm.close_array_iterator(r!(a!()), i as u32, c!() != 0));
                                }
                            } else {
                                tri!(realm.iter_close(r!(a!()), r!(a!() + 1), c!() != 0));
                            }
                            pc = next;
                        }
                        Op::AIterOpen => {
                            std::hint::cold_path();
                            gate!();
                            let (it, nx) = tri!(realm.aiter_open(r!(b!())));
                            r!(a!()) = it;
                            r!(a!() + 1) = nx;
                            r!(a!() + 2) = Value::int(0);
                            pc = next;
                        }
                        Op::AIterNext => {
                            std::hint::cold_path();
                            gate!();
                            let base = b!();
                            r!(a!()) = tri!(realm.aiter_call(r!(base), r!(base + 1), &[]));
                            pc = next;
                        }
                        Op::AIterUnpack | Op::AYsUnpack => {
                            std::hint::cold_path();
                            gate!();
                            let (v, done) = tri!(realm.aiter_unpack(r!($x as usize), opv == Op::AYsUnpack));
                            r!(a!()) = v;
                            jump!(done, nextx!(), sbx!())
                        }
                        Op::AIterClose | Op::AIterCloseT => {
                            std::hint::cold_path();
                            gate!();
                            let base = $x as usize;
                            match tri!(realm.aiter_close_call(r!(base), opv == Op::AIterCloseT)) {
                                Some(v) => {
                                    r!(a!()) = v;
                                    pc = nextx!();
                                }
                                None => jump!(true, nextx!(), sbx!()),
                            }
                        }
                        Op::AIterCheck => {
                            std::hint::cold_path();
                            if Realm::obj(r!(a!())).is_none() {
                                if b!() == 1 {
                                    err!(ErrKind::Type, "the iterator does not have a throw method")
                                }
                                err!(ErrKind::Type, "the result of return() is not an object")
                            }
                            pc = next;
                        }
                        Op::AYsCall => {
                            std::hint::cold_path();
                            gate!();
                            let base = $x as usize;
                            let mode = r!(base + 4).as_int().expect("a mode");
                            match tri!(realm.ays_call(r!(base), r!(base + 1), mode, r!(base + 3))) {
                                crate::asyncgen::YsCall::Call(v) => {
                                    r!(a!()) = v;
                                    pc = nextx!();
                                }
                                crate::asyncgen::YsCall::NoThrow => {
                                    r!(base + 4) = Value::int(3);
                                    jump!(true, nextx!(), sbx!())
                                }
                                crate::asyncgen::YsCall::NoReturn => {
                                    r!(a!()) = r!(base + 3);
                                    jump!(true, nextx!(), sbx!())
                                }
                            }
                        }
                        Op::ForInNext => {
                            gate!();
                            let base = $x as usize;
                            let i = r!(base + 1).as_int().expect("for-in index");
                            let found = tri!(realm.for_in_next(r!(base), r!(base + 2), i));
                            if let Some((key, i)) = found {
                                r!(a!()) = key;
                                r!(base + 1) = Value::int(i);
                            }
                            jump!(found.is_none(), nextx!(), sbx!());
                        }
                        Op::YieldOpen => {
                            gate!();
                            let (iter, next_method) = tri!(realm.iter_open_generic(r!(b!())));
                            r!(a!()) = iter;
                            r!(a!() + 1) = next_method;
                            r!(a!() + 2) = Value::FALSE;
                            pc = next;
                        }
                        Op::YieldStarStep => {
                            std::hint::cold_path();
                            gate!();
                            let base = $x as usize;
                            let mode = r!(base + 4).as_int().expect("a mode");
                            let sent = r!(base + 3);
                            let (v, state) = tri!(realm.yield_star_step(r!(base), r!(base + 1), mode, sent));
                            r!(a!()) = v;
                            if state == crate::iter::YS_YIELD {
                                pc = nextx!();
                            } else {
                                r!(base + 4) = Value::int(if state == crate::iter::YS_RETURN { crate::generator::MODE_RETURN } else { crate::generator::MODE_NEXT });
                                jump!(true, nextx!(), sbx!())
                            }
                        }
                        Op::LoadBigInt => {
                            std::hint::cold_path();
                            gate!();
                            let digits = code.atoms[bx!()];
                            r!(a!()) = tri!(realm.load_bigint(digits));
                            pc = next;
                        }
                        Op::GetTemplate => {
                            std::hint::cold_path();
                            gate!();
                            r!(a!()) = match fb.tmpl.iter().find(|t| t.0 == c!() as u32) {
                                Some(t) => t.1,
                                None => {
                                    let rec: Vec<u32> = code.recipes.get(b!()).expect("a recipe").to_vec();
                                    let (mut cooked, mut raw) = (Vec::new(), Vec::new());
                                    for p in rec.chunks(2) {
                                        cooked.push(if p[0] == u32::MAX { undef } else { atom!(p[0]).value() });
                                        raw.push(atom!(p[1]).value());
                                    }
                                    let t = tri!(realm.make_template(&cooked, &raw));
                                    fb.tmpl.push((c!() as u32, t));
                                    t
                                }
                            };
                            pc = next;
                        }
                        Op::ArraySpread => {
                            std::hint::cold_path();
                            gate!();
                            let vals = tri!(realm.iter_values(r!(b!())));
                            let o = Realm::obj(r!(a!())).expect("an array");
                            if o.append_block(&mut realm.heap, &vals).is_none() {
                                for v in vals {
                                    o.set_element(&mut realm.heap, o.len(), v).expect("memory");
                                }
                            }
                            pc = next;
                        }
                        Op::ArrayHole => {
                            std::hint::cold_path();
                            gate!();
                            let o = Realm::obj(r!(a!())).expect("an array");
                            o.set_len(&mut realm.heap, o.len() + 1).expect("memory");
                            pc = next;
                        }
                        Op::CallSpread => {
                            std::hint::cold_path();
                            let callee = r!(b!());
                            let Some((ni, cctx)) = realm.function(callee) else {
                                if let Some(id) = realm.native_id(callee) {
                                    gate!();
                                    let (nf, len) = stage_array!(r!(b!() + 2));
                                    native_call!(id, callee, r!(b!() + 1), nf, len, a!(), next)
                                }
                                call_err!(callee, b!())
                            };
                            let (nf, len) = stage_array!(r!(b!() + 2));
                            enter!(callee, ni, cctx, r!(b!() + 1), undef, a!() as i32, pc, next, nf, len);
                            pc = 0;
                            continue;
                        }
                        Op::NewSpread => {
                            std::hint::cold_path();
                            gate!();
                            let callee = r!(b!());
                            let Some((ni, cctx)) = realm.function_new(callee) else {
                                if realm.native_id(callee).is_some() {
                                    let (nf, len) = stage_array!(r!(b!() + 1));
                                    publish!();
                                    r!(a!()) = tri!(realm.construct_native(callee, &stack[nf..nf + len], callee));
                                    pc = next;
                                    continue;
                                }
                                let e = realm.named_error(code, pc, b!() as usize, "is not a constructor");
                                throw!(e)
                            };
                            let (nf, len) = stage_array!(r!(b!() + 1));
                            construct!(b!(); callee, ni, cctx, callee, a!(), next, nf, len, 0)
                        }
                        Op::CopyProps => {
                            std::hint::cold_path();
                            gate!();
                            let o = Realm::obj(r!(a!())).expect("an object literal");
                            if tri!(realm.copy_props(o, r!(b!()))) {
                                pc = next;
                            } else {
                                // An accessor: the helper copies; it returns the object, which goes back to the register of the object.
                                enter_helper!(crate::bi_object::H_SPREAD, a!(), next);
                            }
                        }
                        Op::ObjRest => {
                            std::hint::cold_path();
                            gate!();
                            let keys: Vec<Value> = (0..$x as usize).map(|i| r!(c!() + i)).collect();
                            match tri!(realm.obj_rest(r!(b!()), &keys)) {
                                Some(v) => {
                                    r!(a!()) = v;
                                    pc = nextx!();
                                }
                                None => enter_helper!(crate::bi_object::H_REST, a!(), nextx!()),
                            }
                        }
                        Op::SetProto => {
                            std::hint::cold_path();
                            gate!();
                            let (o, v) = (Realm::obj(r!(a!())).expect("an object literal"), r!(b!()));
                            if let Some(p) = Realm::obj(v) {
                                o.set_proto(&mut realm.shapes, Some(p.cell()));
                            } else if v.is_null() {
                                o.set_proto(&mut realm.shapes, None);
                            }
                            pc = next;
                        }
                        Op::DefAccessor => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(c!());
                            let o = Realm::obj(r!(a!())).expect("an object");
                            tri!(realm.define_accessor(o, Key::Name(n), r!(b!()), $x & 1 != 0, $x & 2 == 0));
                            pc = nextx!();
                        }
                        Op::DefAccessorElem => {
                            std::hint::cold_path();
                            gate!();
                            let o = Realm::obj(r!(a!())).expect("an object");
                            let k = tri!(realm.key_of(r!(b!())));
                            tri!(realm.define_accessor(o, k, r!(c!()), $x & 1 != 0, $x & 2 == 0));
                            pc = nextx!();
                        }
                        Op::DefMethod => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(c!());
                            let o = Realm::obj(r!(a!())).expect("an object");
                            tri!(realm.define_attrs(o, Key::Name(n), A_W | A_C, r!(b!())));
                            pc = next;
                        }
                        Op::DefMethodElem => {
                            std::hint::cold_path();
                            gate!();
                            let o = Realm::obj(r!(a!())).expect("an object");
                            let k = tri!(realm.key_of(r!(b!())));
                            tri!(realm.define_attrs(o, k, A_W | A_C, r!(c!())));
                            pc = next;
                        }
                        Op::SetHome => {
                            std::hint::cold_path();
                            Realm::obj(r!(a!())).expect("a function").set_slot(&realm.shapes, 2, r!(b!()));
                            pc = next;
                        }
                        Op::MakeClass => {
                            std::hint::cold_path();
                            gate!();
                            tri!(realm.make_class(r!(a!()), None));
                            pc = next;
                        }
                        Op::MakeDerived => {
                            std::hint::cold_path();
                            gate!();
                            if let Some((ni, _)) = realm.function_new(r!(b!()))
                                && prog[ni].noctor
                            {
                                err!(ErrKind::Type, "class extends value is not a constructor or null")
                            }
                            tri!(realm.make_class(r!(a!()), Some(r!(b!()))));
                            pc = next;
                        }
                        Op::SetFnName => {
                            std::hint::cold_path();
                            gate!();
                            let k = tri!(realm.key_of(r!(b!())));
                            tri!(realm.name_function(r!(a!()), k, c!() as u32));
                            pc = next;
                        }
                        Op::DefaultCtor => {
                            std::hint::cold_path();
                            gate!();
                            // Its code uses no context: the slot holds the place of this instruction, for `toString` (`Realm::class_text`).
                            r!(a!()) = realm.new_function(realm.dctor[b!() & 1], Value::number((ci as u64 * (1 << 26) + pc as u64) as f64));
                            pc = next;
                        }
                        Op::SetFields => {
                            std::hint::cold_path();
                            Realm::obj(r!(a!())).expect("a constructor").set_slot(&realm.shapes, 3, r!(b!()));
                            pc = next;
                        }
                        Op::NewPrivateName => {
                            std::hint::cold_path();
                            gate!();
                            let d = atom!(bx!());
                            r!(a!()) = realm.new_private_name(d);
                            pc = next;
                        }
                        Op::GetPrivate => {
                            std::hint::cold_path();
                            gate!();
                            match tri!(realm.private_get(r!(b!()), r!(c!()))) {
                                Got::Val(v) => {
                                    r!(a!()) = v;
                                    pc = next;
                                }
                                Got::Get(g) => call_get!(g, r!(b!()), a!(), next),
                            }
                        }
                        Op::SetPrivate => {
                            std::hint::cold_path();
                            gate!();
                            match tri!(realm.private_set(r!(a!()), r!(b!()), r!(c!()))) {
                                Put::Done => pc = next,
                                Put::Set(f) => call_set!(f, r!(a!()), r!(c!()), next),
                                Put::Fail => {
                                if code.strict {
                                    err!(ErrKind::Type, "cannot assign to a read-only property or a property with no setter")
                                }
                                pc = next;
                        }
                            }
                        }
                        Op::HasPrivate => {
                            std::hint::cold_path();
                            gate!();
                            let h = tri!(realm.private_has(r!(b!()), r!(c!())));
                            r!(a!()) = Value::bool(h);
                            pc = next;
                        }
                        Op::DefPrivate => {
                            std::hint::cold_path();
                            gate!();
                            tri!(realm.private_def(r!(a!()), r!(b!()), A_W, r!(c!())));
                            pc = next;
                        }
                        Op::DefPrivateMethod => {
                            std::hint::cold_path();
                            gate!();
                            tri!(realm.private_def(r!(a!()), r!(b!()), 0, r!(c!())));
                            pc = next;
                        }
                        Op::DefPrivateAccessor => {
                            std::hint::cold_path();
                            gate!();
                            tri!(realm.private_def_accessor(r!(a!()), r!(b!()), r!(c!()), $x == 1));
                            pc = nextx!();
                        }
                        Op::GetSuper => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(c!());
                            match tri!(realm.super_get(home!(), Key::Name(n), r!(b!()))) {
                                Got::Val(v) => {
                                    r!(a!()) = v;
                                    pc = next;
                                }
                                Got::Get(g) => call_get!(g, r!(b!()), a!(), next),
                            }
                        }
                        Op::GetSuperElem | Op::GetSuperElemRef => {
                            std::hint::cold_path();
                            gate!();
                            let k = tri!(realm.key_of(r!(c!())));
                            if opv == Op::GetSuperElemRef {
                                r!(c!()) = k.as_value();
                            }
                            match tri!(realm.super_get(home!(), k, r!(b!()))) {
                                Got::Val(v) => {
                                    r!(a!()) = v;
                                    pc = next;
                                }
                                Got::Get(g) => call_get!(g, r!(b!()), a!(), next),
                            }
                        }
                        Op::SetSuper => {
                            std::hint::cold_path();
                            gate!();
                            let n = name!(c!());
                            match tri!(realm.super_set(home!(), r!(a!()), Key::Name(n), r!(b!()))) {
                                Put::Done => pc = next,
                                Put::Set(f) => call_set!(f, r!(a!()), r!(b!()), next),
                                Put::Fail => {
                                if code.strict {
                                    err!(ErrKind::Type, "cannot assign to a read-only property or a property with no setter")
                                }
                                pc = next;
                        }
                            }
                        }
                        Op::SetSuperElem => {
                            std::hint::cold_path();
                            gate!();
                            let k = tri!(realm.key_of(r!(b!())));
                            match tri!(realm.super_set(home!(), r!(a!()), k, r!(c!()))) {
                                Put::Done => pc = next,
                                Put::Set(f) => call_set!(f, r!(a!()), r!(c!()), next),
                                Put::Fail => {
                                if code.strict {
                                    err!(ErrKind::Type, "cannot assign to a read-only property or a property with no setter")
                                }
                                pc = next;
                        }
                            }
                        }
                        Op::CallSuper | Op::CallSuperSpread => {
                            std::hint::cold_path();
                            gate!();
                            let Some((class, nt)) = super_info(realm, stack, fp) else { err!(ErrKind::Reference, "'super' keyword unexpected here") };
                            let Some(pv) = Realm::obj(class).and_then(|f| realm.proto_of(f)).map(|p| p.value()) else {
                                err!(ErrKind::Type, "super constructor is not a constructor")
                            };
                            let Some((ni, cctx)) = realm.function_new(pv) else {
                                if realm.native_id(pv).is_some() {
                                    // A built-in superclass creates the receiver.
                                    let (ab, argc) = if opv == Op::CallSuper { (fp + b!(), c!()) } else { stage_array!(r!(b!())) };
                                    publish!();
                                    let v = tri!(realm.construct_native(pv, &stack[ab..ab + argc], nt));
                                    r!(a!()) = v;
                                    pc = next;
                                    continue;
                                }
                                err!(ErrKind::Type, "super constructor is not a constructor")
                            };
                            let (ab, argc) = if opv == Op::CallSuper { (fp + b!(), c!()) } else { stage_array!(r!(b!())) };
                            construct!(pv, ni, cctx, nt, a!(), next, ab, argc, 0)
                        }
                        Op::InitSuperFields => {
                            gate!();
                            if let Some((class, _)) = super_info(realm, stack, fp)
                                && let Some((fi, fctx, ff)) = realm.fields_of(class)
                            {
                                enter!(ff, fi, fctx, r!(a!()), undef, code.nregs as i32, pc, next, 0usize, 0usize);
                                pc = 0;
                                continue;
                            }
                            pc = next;
                        }
                        Op::ThrowSuperDelete => {
                            gate!();
                            err!(ErrKind::Reference, "cannot delete a super property")
                        }
                        Op::RetDerived => {
                            std::hint::cold_path();
                            let (v, t) = (r!(a!()), r!(b!()));
                            let bad = if Realm::obj(v).is_some() {
                                None
                            } else if !v.is_undefined() {
                                Some((ErrKind::Type, "derived constructors may only return object or undefined"))
                            } else if t.is_hole() {
                                Some((ErrKind::Reference, "must call super constructor in derived class before returning from derived constructor"))
                            } else {
                                None
                            };
                            if let Some((kind, msg)) = bad {
                                // The error is for the caller of the constructor: a `catch` inside the constructor does not see it.
                                let e = realm.error(kind, msg);
                                let caller = int_at(stack, fp, 5);
                                if caller == ENTRY {
                                    return M::done(Err(Exit::Throw(e)));
                                }
                                pc = int_at(stack, fp, 3) as usize;
                                ci = caller as usize;
                                // SAFETY: as in `ret!`.
                                let ccode = unsafe { prog.at(ci) };
                                fp -= REC + ccode.nregs as usize;
                                reload!(ccode);
                                throw!(e)
                            }
                            ret!(if v.is_undefined() { t } else { v })
                        }
                        _ => unreachable!("an op of the hot match reached the cold function"),
                    }
                    continue;
                }
                match opv {
                    Op::Nop => pc = next,
                    Op::Wide => unreachable!("a!() Wide prefix is decoded before the dispatch"),
                    Op::Mov => {
                        r!(a!()) = r!(b!());
                        pc = next;
                    }
                    Op::LoadUndef => {
                        r!(a!()) = undef;
                        pc = next;
                    }
                    Op::LoadNull => {
                        r!(a!()) = Value::NULL;
                        pc = next;
                    }
                    Op::LoadTrue => {
                        r!(a!()) = Value::TRUE;
                        pc = next;
                    }
                    Op::LoadFalse => {
                        r!(a!()) = Value::FALSE;
                        pc = next;
                    }
                    Op::LoadThis => {
                        r!(a!()) = record(stack, fp, 1);
                        pc = next;
                    }
                    Op::LoadThisS => {
                        // Not an object: the loop of the rare ops finds the global object, or makes the wrapper.
                        let t = record(stack, fp, 1);
                        if Realm::obj(t).is_none() {
                            run_cold!()
                        }
                        r!(a!()) = t;
                        pc = next;
                    }
                    Op::LoadHole => {
                        r!(a!()) = Value::HOLE;
                        pc = next;
                    }
                    Op::LoadI => {
                        r!(a!()) = Value::int(sbx!());
                        pc = next;
                    }
                    Op::LoadN => {
                        r!(a!()) = Realm::num(code.numbers[bx!()]);
                        pc = next;
                    }
                    Op::LoadAtom => {
                        r!(a!()) = code.atoms[bx!()].value();
                        pc = next;
                    }
                    Op::CheckUnbound => {
                        if !r!(a!()).is_hole() {
                            err!(ErrKind::Reference, "super() called twice")
                        }
                        pc = next;
                    }
                    Op::CheckInit => {
                        tdz!(r!(a!()), bx!());
                        pc = next;
                    }
                    Op::GetPre => {
                        // A slot of the prelude (`prelude_pre.rs`): the value, or the first read of the slot makes it.
                        let v = realm.pre[bx!()];
                        if v.is_undefined() {
                            std::hint::cold_path();
                            gate!();
                            r!(a!()) = tri!(realm.pre_make(bx!()));
                        } else {
                            r!(a!()) = v;
                        }
                        pc = next;
                    }
                    Op::GetCtx => {
                        let v = ctx_hops!(b!()).get(1 + c!());
                        r!(a!()) = v;
                        pc = next;
                    }
                    Op::GetCtxTdz => {
                        let v = ctx_hops!(b!()).get(1 + c!());
                        tdz!(v, $x);
                        r!(a!()) = v;
                        pc = nextx!();
                    }
                    Op::SetCtx => {
                        ctx_hops!(b!()).set(1 + c!(), r!(a!()));
                        pc = next;
                    }
                    Op::SetCtxTdz => {
                        let cx = ctx_hops!(b!());
                        tdz!(cx.get(1 + c!()), $x);
                        cx.set(1 + c!(), r!(a!()));
                        pc = nextx!();
                    }
                    Op::InitCtx => {
                        ctx_hops!(b!()).set(1 + c!(), r!(a!()));
                        pc = next;
                    }
                    Op::GetCtxField => {
                        let v = ctx_hops!(b!()).get(1 + c!());
                        get_field!(a!(), v, $x as usize, nextx!());
                    }
                    Op::PushCtx => {
                        gate!();
                        let parent = stack[fp - REC + 2];
                        let cx = crate::object::Ctx::new(&mut realm.heap, bx!() + 1, Value::HOLE).expect("memory");
                        cx.set(0, parent);
                        stack[fp - REC + 2] = cx.value();
                        let d = int_at(stack, fp, 6);
                        stack[fp - REC + 6] = Value::int(d + 1);
                        pc = next;
                    }
                    Op::PopCtx => {
                        let parent = ctx_hops!(0).get(0);
                        stack[fp - REC + 2] = parent;
                        let d = int_at(stack, fp, 6);
                        stack[fp - REC + 6] = Value::int(d - 1);
                        pc = next;
                    }
                    Op::CopyCtx => {
                        gate!();
                        let cx = ctx_hops!(0).copy(&mut realm.heap).expect("memory");
                        stack[fp - REC + 2] = cx.value();
                        pc = next;
                    }
                    Op::GetGlobal => {
                        let cc = global_cache!(bx!());
                        if cc.shape == realm.shapes.watch_tag() {
                            // SAFETY: the entry has the address of a slot of the global object, made while the tag was the same, and
                            // the tag changes each time the object gets another shape (`Shapes::watch_tag`).
                            r!(a!()) = unsafe { cc.global_slot().read() };
                            pc = next;
                            continue;
                        }
                        run_cold!();
                    }
                    Op::SetGlobal | Op::SetGlobalS => {
                        let cc = global_cache!(bx!());
                        if cc.shape == realm.shapes.watch_tag() {
                            let v = r!(a!());
                            // SAFETY: as for `GetGlobal`; the entry was made for a writable data property.
                            unsafe { cc.global_slot().write(v) };
                            pc = next;
                            continue;
                        }
                        run_cold!();
                    }
                    Op::GetField => get_field!(a!(), r!(b!()), c!(), next),
                    Op::SetField => set_field!(r!(a!()), r!(b!()), c!(), next),
                    Op::SetFieldK => {
                        let v = [undef, Value::NULL, Value::FALSE, Value::TRUE][b!() & 3];
                        set_field!(r!(a!()), v, c!(), next)
                    }
                    Op::SetFieldI => set_field!(r!(a!()), Value::int(sb!()), c!(), next),
                    Op::SetFieldA => set_field!(r!(a!()), code.atoms[b!()].value(), c!(), next),
                    Op::DefField => {
                        gate!();
                        let n = name!(c!());
                        let o = Realm::obj(r!(a!())).expect("an object literal");
                        tri!(realm.define_field(fb, c!(), n, o, r!(b!())));
                        pc = next;
                    }
                    Op::GetElem | Op::GetElemI | Op::GetElemRef => {
                        let key = if opv == Op::GetElemI { Value::int(c!() as i32) } else { r!(c!()) };
                        let recv = r!(b!());
                        // SAFETY: the registers hold live values.
                        if let (Some(o), Some(i)) = (unsafe { Obj::from_value(recv) }, key.as_int())
                            && i >= 0
                            && o.is_indexed()
                            && let Some(v) = o.get_element(i as u32)
                        {
                            r!(a!()) = v;
                            pc = next;
                            continue;
                        }
                        gate!();
                        let (recv, key) = (r!(b!()), if opv == Op::GetElemI { key } else { r!(c!()) });
                        if let Some(v) = tri!(realm.quick_element(recv, key)) {
                            r!(a!()) = v;
                            pc = next;
                            continue;
                        }
                        // The base is checked before the key is converted: a script `toString` of the key must not run first.
                        if recv.is_undefined() || recv.is_null() {
                            let e = realm.key_error(recv, key, "read", "reading");
                            throw!(e)
                        }
                        let k = tri!(realm.key_of(key));
                        if opv == Op::GetElemRef {
                            r!(c!()) = k.as_value();
                        }
                        match tri!(realm.get_prop_g(recv, k)) {
                            Got::Val(v) => {
                                r!(a!()) = v;
                                pc = next;
                            }
                            Got::Get(g) => call_get!(g, recv, a!(), next),
                        }
                    }
                    Op::SetElem => {
                        let (recv, key, v) = (r!(a!()), r!(b!()), r!(c!()));
                        if put_element(recv, key, v) {
                            pc = next;
                            continue;
                        }
                        gate!();
                        let (recv, key, v) = (r!(a!()), r!(b!()), r!(c!()));
                        if tri!(realm.add_element(recv, key, v)) {
                            pc = next;
                            continue;
                        }
                        if recv.is_undefined() || recv.is_null() {
                            let e = realm.key_error(recv, key, "set", "setting");
                            throw!(e)
                        }
                        let k = tri!(realm.key_of(key));
                        match tri!(realm.set_prop_g(recv, k, v)) {
                            Put::Done => pc = next,
                            Put::Set(f) => call_set!(f, recv, v, next),
                            Put::Fail => {
                            if code.strict {
                                err!(ErrKind::Type, "cannot assign to a read-only property or a property with no setter")
                            }
                            pc = next;
                    }
                        }
                    }
                    Op::ForEachStep => {
                        std::hint::cold_path();
                        let (recv, index) = (r!(b!()), r!(c!()));
                        r!(a!() + 1) = index;
                        r!(a!() + 2) = recv;
                        let next = nextx!();
                        if let Some(i) = index.as_int()
                            && i >= 0
                            && let Some(o) = Realm::obj(recv)
                            && o.is_indexed()
                            && !o.has_flag(F_ARGS | F_HOST | F_LAZYM | F_SLOWIDX)
                            && let Some(v) = o.get_element(i as u32)
                        {
                            r!(a!()) = v;
                            pc = next;
                            continue;
                        }
                        std::hint::cold_path();
                        gate!();
                        match tri!(realm.foreach_get_g(recv, index)) {
                            Some(Got::Val(v)) => {
                                r!(a!()) = v;
                                pc = next;
                            }
                            Some(Got::Get(g)) => call_get!(g, recv, a!(), next),
                            None => {
                                r!(a!()) = undef;
                                jump!(true, next, $x as i32)
                            }
                        }
                    }
                    Op::RequireObj => {
                        let v = r!(a!());
                        if v.is_undefined() || v.is_null() {
                            err!(ErrKind::Type, "cannot destructure undefined or null")
                        }
                        pc = next;
                    }
                    Op::ToKey => {
                        gate!();
                        let recv = r!(b!());
                        if recv.is_undefined() || recv.is_null() {
                            let e = realm.key_error(recv, r!(c!()), "read", "reading");
                            throw!(e)
                        }
                        r!(a!()) = tri!(realm.key_of(r!(c!()))).as_value();
                        pc = next;
                    }
                    Op::DefElem => {
                        gate!();
                        let o = Realm::obj(r!(a!())).expect("an object literal");
                        let k = tri!(realm.key_of(r!(b!())));
                        tri!(realm.define(o, k, r!(c!())));
                        pc = next;
                    }
                    Op::NewObject => {
                        gate!();
                        r!(a!()) = Obj::new(&mut realm.heap, &realm.shapes, realm.state.s_object).expect("memory").value();
                        pc = next;
                    }
                    Op::NewObjLit => {
                        gate!();
                        let id = match fb.lits[c!()] {
                            Some(id) => id,
                            None => {
                                let keys: Vec<_> = code.recipes.get(c!()).expect("a!() recipe").iter().map(|&ai| atom!(ai)).collect();
                                let id = realm.shapes.literal(crate::cell::Layout::Object, Some(realm.object_proto.cell()), &keys).expect("a!() literal shape");
                                fb.lits[c!()] = Some(id);
                                id
                            }
                        };
                        let o = Obj::new(&mut realm.heap, &realm.shapes, id).expect("memory");
                        for i in 0..code.recipes.get(c!()).map_or(0, <[u32]>::len) {
                            o.set_slot(&realm.shapes, i as u32, r!(b!() + i));
                        }
                        r!(a!()) = o.value();
                        pc = next;
                    }
                    Op::NewArray => {
                        gate!();
                        r!(a!()) = Obj::array(&mut realm.heap, &realm.shapes, realm.state.s_array, &[]).expect("memory").value();
                        pc = next;
                    }
                    Op::NewArrLit => {
                        gate!();
                        let vals = &stack[fp + b!()..fp + b!() + c!()];
                        let o = Obj::array(&mut realm.heap, &realm.shapes, realm.state.s_array, vals).expect("memory");
                        r!(a!()) = o.value();
                        pc = next;
                    }
                    Op::ArrayPush => {
                        gate!();
                        let o = Realm::obj(r!(a!())).expect("an array");
                        o.set_element(&mut realm.heap, o.len(), r!(b!())).expect("memory");
                        pc = next;
                    }
                    Op::Closure => {
                        gate!();
                        let ctx = stack[fp - REC + 2];
                        let child = code.funcs[bx!()] as usize;
                        let f = realm.new_function(child, ctx);
                        let child_flags = prog[child].flags;
                        if child_flags & CF_GEN != 0 {
                            std::hint::cold_path();
                            realm.make_generator_function(f);
                        }
                        if child_flags & CF_LINK != 0 {
                            // The function uses `super` (or holds one that does): it gets the home object and the constructor link.
                            let (cur, nt) = (record(stack, fp, 0), record(stack, fp, 8));
                            let (co, fo) = (Realm::obj(cur).expect("a function"), Realm::obj(f).expect("a function"));
                            fo.set_slot(&realm.shapes, 2, co.slot(&realm.shapes, 2));
                            let link = if nt.is_undefined() {
                                co.slot(&realm.shapes, 4)
                            } else {
                                Obj::array(&mut realm.heap, &realm.shapes, realm.state.s_array, &[cur, nt]).expect("memory").value()
                            };
                            fo.set_slot(&realm.shapes, 4, link);
                        }
                        r!(a!()) = f;
                        pc = next;
                    }
                    Op::Call => call!(a!(), b!(), b!() + 2, c!(), r!(b!() + 1), next),
                    Op::CallU => call!(a!(), b!(), b!() + 1, c!(), undef, next),
                    Op::New => {
                        gate!();
                        let callee = r!(b!());
                        let Some((ni, cctx)) = realm.function_new(callee) else {
                            if realm.native_id(callee).is_some() {
                                let (ab, argc) = (fp + b!() + 1, c!());
                                publish!();
                                r!(a!()) = tri!(realm.construct_native(callee, &stack[ab..ab + argc], callee));
                                pc = next;
                                continue;
                            }
                            let e = realm.named_error(code, pc, b!() as usize, "is not a constructor");
                            throw!(e)
                        };
                        construct!(b!(); callee, ni, cctx, callee, a!(), next, fp + b!() + 1, c!(), 0)
                    }
                    Op::Add | Op::AddI => {
                        let y = if opv == Op::AddI { Value::int(sc!()) } else { r!(c!()) };
                        op_add!(a!(), r!(b!()), y, next)
                    }
                    Op::Sub | Op::SubI => {
                        let y = if opv == Op::SubI { Value::int(sc!()) } else { r!(c!()) };
                        op_sub!(a!(), r!(b!()), y, next)
                    }
                    Op::Mul | Op::MulI => {
                        let y = if opv == Op::MulI { Value::int(sc!()) } else { r!(c!()) };
                        op_mul!(a!(), r!(b!()), y, next)
                    }
                    Op::Div | Op::DivI => {
                        let y = if opv == Op::DivI { Value::int(sc!()) } else { r!(c!()) };
                        op_div!(a!(), r!(b!()), y, next)
                    }
                    Op::Mod | Op::ModI => {
                        let y = if opv == Op::ModI { Value::int(sc!()) } else { r!(c!()) };
                        op_mod!(a!(), r!(b!()), y, next)
                    }
                    Op::AddX => op_add!(a!(), r!(b!()), Value::int($x as i32), nextx!()),
                    Op::SubX => op_sub!(a!(), r!(b!()), Value::int($x as i32), nextx!()),
                    Op::MulX => op_mul!(a!(), r!(b!()), Value::int($x as i32), nextx!()),
                    Op::ModX => op_mod!(a!(), r!(b!()), Value::int($x as i32), nextx!()),
                    Op::BitAnd | Op::BitAndI => {
                        let y = if opv == Op::BitAndI { Value::int(sc!()) } else { r!(c!()) };
                        bitop!(a!(), r!(b!()), y, next, BitAnd, |i, j| Value::int(i & j))
                    }
                    Op::BitOr | Op::BitOrI => {
                        let y = if opv == Op::BitOrI { Value::int(sc!()) } else { r!(c!()) };
                        bitop!(a!(), r!(b!()), y, next, BitOr, |i, j| Value::int(i | j))
                    }
                    Op::BitXor => bitop!(a!(), r!(b!()), r!(c!()), next, BitXor, |i, j| Value::int(i ^ j)),
                    Op::Shl | Op::ShlI => {
                        let y = if opv == Op::ShlI { Value::int(sc!()) } else { r!(c!()) };
                        bitop!(a!(), r!(b!()), y, next, Shl, |i, j| Value::int(i << (j & 31)))
                    }
                    Op::Shr | Op::ShrI => {
                        let y = if opv == Op::ShrI { Value::int(sc!()) } else { r!(c!()) };
                        bitop!(a!(), r!(b!()), y, next, Shr, |i, j| Value::int(i >> (j & 31)))
                    }
                    Op::UShr | Op::UShrI => {
                        let y = if opv == Op::UShrI { Value::int(sc!()) } else { r!(c!()) };
                        bitop!(a!(), r!(b!()), y, next, UShr, |i, j| Realm::num(((i as u32) >> (j & 31)) as f64))
                    }
                    Op::Eq => {
                        let e = tri!(realm.loose_eq(r!(b!()), r!(c!())));
                        r!(a!()) = Value::bool(e);
                        pc = next;
                    }
                    Op::Ne => {
                        let e = tri!(realm.loose_eq(r!(b!()), r!(c!())));
                        r!(a!()) = Value::bool(!e);
                        pc = next;
                    }
                    Op::StrictEq => {
                        r!(a!()) = Value::bool(seq!(r!(b!()), r!(c!())));
                        pc = next;
                    }
                    Op::StrictNe => {
                        r!(a!()) = Value::bool(!seq!(r!(b!()), r!(c!())));
                        pc = next;
                    }
                    Op::Lt => {
                        r!(a!()) = Value::bool(cmp!(r!(b!()), r!(c!())) == Some(Ordering::Less));
                        pc = next;
                    }
                    Op::Le => {
                        r!(a!()) = Value::bool(matches!(cmp!(r!(b!()), r!(c!())), Some(Ordering::Less | Ordering::Equal)));
                        pc = next;
                    }
                    Op::Gt => {
                        r!(a!()) = Value::bool(cmp!(r!(b!()), r!(c!())) == Some(Ordering::Greater));
                        pc = next;
                    }
                    Op::Ge => {
                        r!(a!()) = Value::bool(matches!(cmp!(r!(b!()), r!(c!())), Some(Ordering::Greater | Ordering::Equal)));
                        pc = next;
                    }
                    Op::Neg => {
                        let x = r!(b!());
                        r!(a!()) = match x.as_int() {
                            Some(i) if i != 0 && i != i32::MIN => Value::int(-i),
                            _ => if let Some(f) = x.as_f64() {
                                Value::number(-f)
                            } else {
                                gate!();
                                tri!(realm.numeric_unary(Op::Neg, x))
                            },
                        };
                        pc = next;
                    }
                    Op::Plus | Op::ToNumeric => {
                        let x = r!(b!());
                        r!(a!()) = if x.is_number() {
                            x
                        } else if opv == Op::ToNumeric {
                            tri!(realm.to_numeric(x))
                        } else {
                            Realm::num(tri!(realm.to_number(x)))
                        };
                        pc = next;
                    }
                    Op::Not => {
                        r!(a!()) = Value::bool(!Realm::truthy(r!(b!())));
                        pc = next;
                    }
                    Op::BitNot => {
                        let x = r!(b!());
                        r!(a!()) = if let Some(i) = x.as_int() {
                            Value::int(!i)
                        } else if let Some(f) = x.as_f64() {
                            Value::int(!Realm::to_int32(f))
                        } else {
                            gate!();
                            tri!(realm.numeric_unary(Op::BitNot, x))
                        };
                        pc = next;
                    }
                    Op::Typeof => {
                        r!(a!()) = realm.typeof_name(r!(b!()));
                        pc = next;
                    }
                    Op::Inc | Op::Dec => {
                        let x = r!(b!());
                        let d = if opv == Op::Inc { 1 } else { -1 };
                        if let Some(i) = x.as_int() {
                            r!(a!()) = i.checked_add(d).map_or_else(|| Value::number(i as f64 + d as f64), Value::int);
                        } else if let Some(f) = x.as_f64() {
                            r!(a!()) = Value::number(f + d as f64);
                        } else {
                            gate!();
                            r!(a!()) = tri!(realm.numeric_unary(opv, x));
                        }
                        pc = next;
                    }
                    Op::ToStr => {
                        gate!();
                        let s = tri!(realm.to_str(r!(b!())));
                        r!(a!()) = s.value();
                        pc = next;
                    }
                    Op::Concat => {
                        gate!();
                        let mut acc = tri!(realm.to_str(r!(b!())));
                        for i in 1..c!() {
                            let s = tri!(realm.to_str(r!(b!() + i)));
                            acc = crate::string::Str::concat(&mut realm.heap, acc, s).expect("memory");
                        }
                        r!(a!()) = acc.value();
                        pc = next;
                    }
                    Op::Jmp => jump!(true, next, sj!()),
                    Op::JmpBack => {
                        if realm.fuel == 0 {
                            return M::done(Err(Exit::Fuel));
                        }
                        realm.fuel -= 1;
                        jump!(true, next, sj!());
                        jit_at!();
                    }
                    Op::JmpIf => jump!(Realm::truthy(r!(a!())), next, sbx!()),
                    Op::JmpIfNot => jump!(!Realm::truthy(r!(a!())), next, sbx!()),
                    Op::JmpNullish => jump!(r!(a!()).is_undefined() || r!(a!()).is_null(), next, sbx!()),
                    Op::JmpNotNullish => jump!(!(r!(a!()).is_undefined() || r!(a!()).is_null()), next, sbx!()),
                    Op::JLt => jump!(cmp!(r!(a!()), r!(b!())) == Some(Ordering::Less), nextx!(), $x as i32),
                    Op::JLe => jump!(matches!(cmp!(r!(a!()), r!(b!())), Some(Ordering::Less | Ordering::Equal)), nextx!(), $x as i32),
                    Op::JGt => jump!(cmp!(r!(a!()), r!(b!())) == Some(Ordering::Greater), nextx!(), $x as i32),
                    Op::JGe => jump!(matches!(cmp!(r!(a!()), r!(b!())), Some(Ordering::Greater | Ordering::Equal)), nextx!(), $x as i32),
                    Op::JnLt => jump!(cmp!(r!(a!()), r!(b!())) != Some(Ordering::Less), nextx!(), $x as i32),
                    Op::JnLe => jump!(!matches!(cmp!(r!(a!()), r!(b!())), Some(Ordering::Less | Ordering::Equal)), nextx!(), $x as i32),
                    Op::JnGt => jump!(cmp!(r!(a!()), r!(b!())) != Some(Ordering::Greater), nextx!(), $x as i32),
                    Op::JnGe => jump!(!matches!(cmp!(r!(a!()), r!(b!())), Some(Ordering::Greater | Ordering::Equal)), nextx!(), $x as i32),
                    Op::JEq => {
                        let e = tri!(realm.loose_eq(r!(a!()), r!(b!())));
                        jump!(e, nextx!(), $x as i32)
                    }
                    Op::JNe => {
                        let e = tri!(realm.loose_eq(r!(a!()), r!(b!())));
                        jump!(!e, nextx!(), $x as i32)
                    }
                    Op::JSEq => jump!(seq!(r!(a!()), r!(b!())), nextx!(), $x as i32),
                    Op::JSNe => jump!(!seq!(r!(a!()), r!(b!())), nextx!(), $x as i32),
                    Op::JLtI => jump!(cmp!(r!(a!()), Value::int($x as i32)) == Some(Ordering::Less), nextx!(), sbx!()),
                    Op::JLeI => jump!(matches!(cmp!(r!(a!()), Value::int($x as i32)), Some(Ordering::Less | Ordering::Equal)), nextx!(), sbx!()),
                    Op::JGtI => jump!(cmp!(r!(a!()), Value::int($x as i32)) == Some(Ordering::Greater), nextx!(), sbx!()),
                    Op::JGeI => jump!(matches!(cmp!(r!(a!()), Value::int($x as i32)), Some(Ordering::Greater | Ordering::Equal)), nextx!(), sbx!()),
                    Op::JnLtI => jump!(cmp!(r!(a!()), Value::int($x as i32)) != Some(Ordering::Less), nextx!(), sbx!()),
                    Op::JnLeI => jump!(!matches!(cmp!(r!(a!()), Value::int($x as i32)), Some(Ordering::Less | Ordering::Equal)), nextx!(), sbx!()),
                    Op::JnGtI => jump!(cmp!(r!(a!()), Value::int($x as i32)) != Some(Ordering::Greater), nextx!(), sbx!()),
                    Op::JnGeI => jump!(!matches!(cmp!(r!(a!()), Value::int($x as i32)), Some(Ordering::Greater | Ordering::Equal)), nextx!(), sbx!()),
                    Op::JEqI => {
                        let e = tri!(realm.loose_eq(r!(a!()), Value::int($x as i32)));
                        jump!(e, nextx!(), sbx!())
                    }
                    Op::JNeI => {
                        let e = tri!(realm.loose_eq(r!(a!()), Value::int($x as i32)));
                        jump!(!e, nextx!(), sbx!())
                    }
                    Op::JSEqI => jump!(seq!(r!(a!()), Value::int($x as i32)), nextx!(), sbx!()),
                    Op::JSNeI => jump!(!seq!(r!(a!()), Value::int($x as i32)), nextx!(), sbx!()),
                    Op::JSEqA => jump!(seq!(r!(a!()), code.atoms[$x as usize].value()), nextx!(), sbx!()),
                    Op::JSNeA => jump!(!seq!(r!(a!()), code.atoms[$x as usize].value()), nextx!(), sbx!()),
                    Op::JSEqB => jump!(r!(a!()) == Value::bool($x == 1), nextx!(), sbx!()),
                    Op::JSNeB => jump!(r!(a!()) != Value::bool($x == 1), nextx!(), sbx!()),
                    Op::JSEqNull => jump!(r!(a!()).is_null(), next, sbx!()),
                    Op::JSNeNull => jump!(!r!(a!()).is_null(), next, sbx!()),
                    Op::JSEqUndef => jump!(r!(a!()).is_undefined(), next, sbx!()),
                    Op::JSNeUndef => jump!(!r!(a!()).is_undefined(), next, sbx!()),
                    Op::SwitchI => pc = switch_int(&code.tables[bx!()..], r!(a!())),
                    Op::SwitchA => pc = switch_str(&mut realm.heap, code, &code.tables[bx!()..], r!(a!())),
                    Op::Ret => ret!(r!(a!())),
                    Op::RetUndef => ret!(undef),
                    Op::IterNext => {
                        let base = $x as usize;
                        let Some(i) = r!(base + 1).as_int() else {
                            std::hint::cold_path();
                            match tri!(realm.iter_step_any(r!(base), r!(base + 1))) {
                                None => jump!(true, nextx!(), sbx!()),
                                Some(v) => {
                                    r!(a!()) = v;
                                    pc = nextx!();
                                }
                            }
                            continue;
                        };
                        let arr = Realm::obj(r!(base)).expect("an array");
                        if (i as u32) < arr.len() {
                            let Some(v) = arr.get_element(i as u32) else { run_cold!() };
                            r!(base + 1) = Value::int(i + 1);
                            r!(a!()) = v;
                            pc = nextx!();
                        } else {
                            jump!(true, nextx!(), sbx!())
                        }
                    }
                    Op::LoadCallee => {
                        r!(a!()) = record(stack, fp, 0);
                        pc = next;
                    }
                    Op::LoadNewTarget => {
                        r!(a!()) = record(stack, fp, 8);
                        pc = next;
                    }
                    Op::In => {
                        std::hint::cold_path();
                        // An element of an array: the loops of the array methods ask for each index.
                        if let (Some(o), Some(i)) = (Realm::obj(r!(c!())), r!(b!()).as_int())
                            && i >= 0
                            && o.is_indexed()
                            && !o.has_flag(F_ARGS | F_HOST | F_LAZYM | F_SLOWIDX)
                            && o.get_element(i as u32).is_some()
                        {
                            r!(a!()) = Value::TRUE;
                            pc = next;
                            continue;
                        }
                        if Realm::obj(r!(c!())).is_none() {
                            err!(ErrKind::Type, "cannot use 'in' on a non-object")
                        }
                        let k = tri!(realm.key_of(r!(b!())));
                        let v = tri!(realm.has_prop(r!(c!()), k));
                        r!(a!()) = Value::bool(v);
                        pc = next;
                    }
                    Op::InstanceOf => {
                        std::hint::cold_path();
                        let v = tri!(realm.instance_of(r!(b!()), r!(c!())));
                        r!(a!()) = Value::bool(v);
                        pc = next;
                    }
                    Op::Throw => { std::hint::cold_path(); throw!(r!(a!())) }
                    Op::ArrayPut => {
                        std::hint::cold_path();
                        gate!();
                        tri!(crate::bi_array::prelude_put(realm, r!(a!()), r!(b!()), r!(c!())));
                        pc = next;
                    }
                    Op::ForInNext => {
                        let base = $x as usize;
                        let Some(found) = realm.for_in_quick(r!(base), r!(base + 2), r!(base + 1)) else { run_cold!() };
                        if let Some((key, i)) = found {
                            r!(a!()) = key;
                            r!(base + 1) = Value::int(i);
                        }
                        jump!(found.is_none(), nextx!(), sbx!())
                    }
                    Op::ForInOpen => {
                        std::hint::cold_path();
                        let recv = r!(b!());
                        // A shape hit saves the temporary snapshot allocations that can prompt a collection in this task.
                        gate!(realm.heap.idle_due_in_task() && realm.for_in_open_shape(recv).is_some());
                        let (source, keys) = tri!(realm.for_in_open(recv));
                        r!(a!()) = keys;
                        r!(a!() + 1) = Value::int(0);
                        r!(a!() + 2) = source;
                        pc = next;
                    }
                    Op::CreateArgs => {
                        std::hint::cold_path();
                        r!(a!()) = record(stack, fp, 9);
                        pc = next;
                    }
                    Op::AddKey => {
                        // Not a number: the loop of the rare ops makes the text.
                        let Some(n) = r!(b!()).as_int().zip(r!(c!()).as_int()).and_then(|(i, j)| i.checked_add(j)) else { run_cold!() };
                        r!(a!()) = Value::int(n);
                        pc = next;
                    }
                    Op::TypeofGlobal => {
                        let cc = global_cache!(bx!());
                        if cc.shape != realm.shapes.watch_tag() {
                            run_cold!()
                        }
                        // SAFETY: as for `GetGlobal`.
                        r!(a!()) = realm.typeof_name(unsafe { cc.global_slot().read() });
                        pc = next;
                    }
                    Op::GetPrivate => {
                        let Some(v) = realm.private_field(r!(b!()), r!(c!())) else { run_cold!() };
                        r!(a!()) = v;
                        pc = next;
                    }
                    Op::SetPrivate => {
                        if !realm.set_private_field(r!(a!()), r!(b!()), r!(c!())) {
                            run_cold!()
                        }
                        pc = next;
                    }
                    Op::CreateRest => {
                        // With an arguments object too, the loop of the rare ops makes the array.
                        if code.flags & CF_ARGS != 0 {
                            run_cold!()
                        }
                        r!(a!()) = record(stack, fp, 9);
                        pc = next;
                    }
                    Op::NewRegExp => {
                        gate!();
                        r!(a!()) = tri!(realm.regexp_literal(atom!(b!()), atom!(c!())));
                        pc = next;
                    }
                    cold_ops!() => run_cold!(),
                }
            }};
        }
        let _ = ITER_REGS;
        let mut ran = false;
        loop {
            if M::COLD {
                // One instruction: `continue` in an arm comes here, and the arms that fall out of the `match` come here.
                if ran {
                    return M::go(ci, fp, pc);
                }
                ran = true;
            }
            let w = word!(pc);
            let op = w as u8;
            // The hot loop counted this op before it called the cold function.
            #[cfg(feature = "op-count")]
            if !M::COLD {
                crate::opcount::tick(code, pc, if op == Op::Wide as u8 { (w >> 8) as u8 } else { op }, op == Op::Wide as u8);
            }
            if op != Op::Wide as u8 {
                step!(
                    op,
                    ((w >> 8) & 255) as usize,
                    ((w >> 16) & 255) as usize,
                    (w >> 24) as usize,
                    (w >> 16) as usize,
                    (w as i32) >> 16,
                    ((w as i32) << 8) >> 24,
                    (w as i32) >> 24,
                    (w as i32) >> 8,
                    word!(pc + 1),
                    1
                )
            } else {
                // `[Wide][op][a:16]`, then `[b:16][c:16]` (`Abc`) or one 32-bit word (the other forms); `x` follows (`bytecode.rs`).
                let op = (w >> 8) as u8;
                let a = (w >> 16) as usize;
                let w2 = word!(pc + 1);
                let (b, c) = ((w2 & 0xffff) as usize, (w2 >> 16) as usize);
                let (sb, sc) = (w2 as u16 as i16 as i32, (w2 >> 16) as u16 as i16 as i32);
                step!(op, a, b, c, w2 as usize, w2 as i32, sb, sc, w2 as i32, word!(pc + 2), 2)
            }
        }
    }
}

/// `new.target` and the class constructor of a frame that may call `super()`: the frame of the constructor itself, or an arrow
/// inside it (the arrow's function cell has the link that `Closure` made: the constructor and `new.target`).
fn super_info(realm: &Realm, stack: &[Value], fp: usize) -> Option<(Value, Value)> {
    let nt = record(stack, fp, 8);
    if !nt.is_undefined() {
        return Some((record(stack, fp, 0), nt));
    }
    let link = Realm::obj(Realm::obj(record(stack, fp, 0))?.slot(&realm.shapes, 4))?;
    Some((link.get_element(0)?, link.get_element(1)?))
}

/// The default constructors of a class: `constructor() {}` and `constructor(...args) { super(...args); }`.
fn default_ctors() -> [Code; 2] {
    let mut base = Code::new(0, 0);
    base.words = vec![Op::RetUndef as u32].into();
    let mut a = Asm::default();
    for ins in [Ins::new(Op::CreateRest, 0, 0, 0), Ins::new(Op::CallSuperSpread, 1, 0, 0), Ins::new(Op::InitSuperFields, 1, 0, 0), Ins::new(Op::LoadUndef, 2, 0, 0), Ins::new(Op::RetDerived, 2, 1, 0)] {
        a.emit(ins);
    }
    let asm = a.finish().expect("the default constructor assembles");
    let mut derived = Code::new(3, 1);
    derived.flags = CF_REST | CF_LINK;
    derived.words = asm.words.into();
    derived.roots = RootMaps::new(3);
    derived.roots.add(asm.pcs[0], [0]);
    derived.roots.add(asm.pcs[1], [0]);
    derived.roots.add(asm.pcs[2], [1]);
    derived.roots.add(asm.pcs[4], [1, 2]);
    [base, derived]
}

/// The flags that the words of `c` give (`CF_LINK` of its children is not in them: see [`scan_flags`]).
pub fn code_flags(c: &Code) -> u8 {
    let (mut pc, mut f) = (0, 0);
    while let Ok((ins, n)) = decode(&c.words, pc) {
        f |= ins.op.emitted_flags();
        if ins.op == Op::Lazy && ins.a != 0 {
            f |= CF_ARGS;
        }
        pc += n;
    }
    // A stub has the kind of its function too (`script.rs`: `stub`).
    if c.gen_kind != 0 {
        f |= CF_GEN;
    }
    f
}

/// Fill `Code::flags` of each code: `CF_ARGS` for a code that reads all its arguments, `CF_LINK` for one that uses `super` or holds a
/// function that does.
fn scan_flags(codes: &mut [Code]) {
    for c in codes.iter_mut() {
        c.flags = code_flags(c);
    }
    loop {
        let mut changed = false;
        for i in 0..codes.len() {
            if codes[i].flags & CF_LINK == 0 && codes[i].funcs.iter().any(|&k| codes.get(k as usize).is_some_and(|c| c.flags & CF_LINK != 0)) {
                codes[i].flags |= CF_LINK;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// `x * y` on integers: an overflow or a result of -0 is a double.
fn imul(i: i32, j: i32) -> Value {
    match i.checked_mul(j) {
        Some(0) if i < 0 || j < 0 => Value::number(-0.0),
        Some(v) => Value::int(v),
        None => Value::number(i as f64 * j as f64),
    }
}

/// `x % y` on integers: the sign of the result is the sign of `x`, so a zero remainder of a negative `x` is -0.
fn imod(i: i32, j: i32) -> Value {
    if j == 0 {
        Value::number(f64::NAN)
    } else if j == -1 {
        if i < 0 { Value::number(-0.0) } else { Value::int(0) }
    } else {
        match i % j {
            0 if i < 0 => Value::number(-0.0),
            r => Value::int(r),
        }
    }
}

/// `x ** y` with the rules of JavaScript where Rust's `powf` differs.
pub(crate) fn pow(x: f64, y: f64) -> f64 {
    if y.is_nan() || (x.abs() == 1.0 && y.is_infinite()) { f64::NAN } else { x.powf(y) }
}

#[cfg(test)]
#[path = "interp_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "interp_global_site_tests.rs"]
mod global_site_tests;

#[cfg(test)]
#[path = "interp_program_boundary_tests.rs"]
mod program_boundary_tests;

#[cfg(test)]
#[path = "interp_feedback_idle_tests.rs"]
mod feedback_idle_tests;

#[cfg(test)]
#[path = "interp_fields_stub_tests.rs"]
mod fields_stub_tests;
