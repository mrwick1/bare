//! The baseline compiler (`docs/internal/design-jit.md`): machine code for the functions and loops that run often. macOS on arm64 only, and off
//! by default (`BARE_JIT`, `Realm::set_jit`). The interpreter stays complete: each op can leave to it.
//!
//! **One frame format.** Machine code runs on the stack of the interpreter with the frame record of `interp.rs`, and keeps no value in a
//! machine register from one op to the next. So the interpreter can go on at any op, and the collector needs nothing new.
//!
//! **In.** The interpreter counts the calls and the back edges of a code (`Feedback::heat`). At the threshold the code gets machine code,
//! which a later call or back edge enters ([`Realm::jit_entry`], [`run`]).
//!
//! **Out.** An op with no template, an input that its template does not take, a throw, an empty budget and a return to a frame of the interpreter
//! leave with the `pc` of the op, the code and the frame. The interpreter runs that op.
//!
//! **Calls.** A call from machine code to a code with machine code writes the usual record and jumps: the native stack does not grow. The word
//! `fp-6` then holds the offset of the return point in its high half, where the interpreter writes the int tag. `int_at` reads the low half
//! only.
//!
//! **Caches.** Machine code reads the site records of the interpreter (`Cache`). It holds no shape id and no address of a cell, so a
//! collection, a moved cell and a new shape need no patch. One compile serves each machine of the realm (`reenter.rs`): the address of the
//! caches is in [`Attached`], in the feedback of the machine.
//!
//! **Memory.** One region of [`REGION`] bytes of addresses for each realm that compiles, with pages in use only when they hold code. The
//! thread can write it or run it, never both (`MAP_JIT`). A full region ends the compiles of the realm.
//!
//! SAFETY of the machine code. The templates rest on what the interpreter rests on: the verifier bounds the registers, the sites and the
//! jumps, the stack holds `fp + nregs` words and each pointer in a register is live. Nothing moves while machine code runs: the stack of
//! this machine (a frame that does not fit leaves), its feedback table (a nested run has its own) and the codes (`codes.rs`).
use crate::bytecode::Code;
use crate::codes::Codes;
use crate::interp_rt::{Cache, Feedback, Realm};
use crate::value::Value;
use std::any::Any;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

mod asm;
#[cfg(test)]
mod asm_tests;
mod compile;
mod helpers;
#[cfg(test)]
mod run_tests;

/// The addresses of a region. The branches of the templates reach all of it.
const REGION: usize = 16 << 20;
/// The calls and back edges of a code before it gets machine code (design 2.3).
const THRESHOLD: u32 = 512;

/// The settings of a realm that compiles.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Compile a code at this count of calls and back edges.
    pub threshold: u32,
    /// Tests: the ops whose number in the code is `.0` modulo `.1` leave.
    pub skip: Option<(u32, u32)>,
}

impl Settings {
    /// From the environment: `BARE_JIT=on`, or `BARE_JIT=N` for the threshold. `BARE_JIT_SKIP=K/N` is [`Settings::skip`].
    fn env() -> Option<Settings> {
        static ENV: LazyLock<Option<Settings>> = LazyLock::new(|| {
            let v = std::env::var("BARE_JIT").ok()?;
            let threshold = if v == "on" { THRESHOLD } else { v.parse().ok().filter(|n| *n > 0)? };
            let skip = std::env::var("BARE_JIT_SKIP").ok().and_then(|s| {
                let (k, n) = s.split_once('/')?;
                Some((k.parse().ok()?, n.parse().ok().filter(|n| *n > 0)?))
            });
            Some(Settings { threshold, skip })
        });
        *ENV
    }
}

/// A place where the interpreter can enter: the pc, and the offset in the region.
#[derive(Clone, Copy, Debug)]
struct Entry {
    pc: u32,
    at: u32,
}

/// The machine code of a code, in the feedback of one machine. Machine code reads the first four fields.
#[repr(C)]
#[derive(Debug)]
pub struct Attached {
    /// Where a call from machine code jumps to. Null: only the interpreter makes the frame.
    call: *const u8,
    caches: *const Cache,
    nregs: u32,
    nparams: u32,
    entries: Rc<[Entry]>,
}

/// Why machine code left.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Status {
    /// Run the op at the pc.
    Again,
    Throw,
    Panic,
}

/// The state of one run of machine code. Its fields are at the offsets that the templates take from `offset_of!`.
#[repr(C)]
struct Ctx {
    realm: *mut Realm,
    prog: *const Codes,
    fbs: *mut Option<Box<Feedback>>,
    fbs_len: usize,
    stack_end: *const Value,
    fuel: *mut u64,
    watch_tag: *const u32,
    base: *const u8,
    func_shape: u32,
    loc_code: u32,
    loc_ctx: u32,
    status: Status,
    /// Out: the code and the registers of the frame. A helper reads the registers too.
    ci: u64,
    regs: *const Value,
    err: Value,
    panic: Option<Box<dyn Any + Send>>,
}

/// The `mmap` and the write protection of macOS.
mod sys {
    unsafe extern "C" {
        pub fn mmap(at: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
        pub fn munmap(at: *mut u8, len: usize) -> i32;
        pub fn pthread_jit_write_protect_np(on: i32);
        pub fn sys_icache_invalidate(at: *const u8, len: usize);
    }
    pub const READ_WRITE_EXEC: i32 = 1 | 2 | 4;
    /// `MAP_PRIVATE | MAP_ANON | MAP_JIT`.
    pub const FLAGS: i32 = 0x2 | 0x1000 | 0x800;
}

struct Region {
    base: *mut u8,
    used: usize,
}

impl Region {
    fn new() -> Option<Region> {
        // SAFETY: a new mapping at an address that the system chooses.
        let base = unsafe { sys::mmap(std::ptr::null_mut(), REGION, sys::READ_WRITE_EXEC, sys::FLAGS, -1, 0) };
        (base.addr() != usize::MAX).then_some(Region { base, used: 0 })
    }

    /// Add `words` at the end. `false`: the region is full.
    fn put(&mut self, words: &[u32]) -> bool {
        let len = size_of_val(words);
        if len > REGION - self.used {
            return false;
        }
        // SAFETY: the range is in the region and past all code that was handed out. This thread runs no machine code now: a compile runs from
        // the interpreter, and the protection is for each thread.
        unsafe {
            let at = self.base.add(self.used);
            sys::pthread_jit_write_protect_np(0);
            std::ptr::copy_nonoverlapping(words.as_ptr().cast(), at, len);
            sys::pthread_jit_write_protect_np(1);
            sys::sys_icache_invalidate(at, len);
        }
        self.used += len;
        true
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: the mapping of `new`. The realm goes away, so no frame and no feedback of it runs again.
        unsafe { sys::munmap(self.base, REGION) };
    }
}

/// The compiler of a realm.
pub struct Jit {
    set: Settings,
    region: Option<Region>,
    stubs: compile::Stubs,
    buffers: compile::Buffers,
    /// The codes that were compiled. `None`: this one stays in the interpreter.
    made: HashMap<usize, Option<Made>>,
}

struct Made {
    direct: bool,
    entries: Rc<[Entry]>,
}

impl Jit {
    fn new(set: Settings) -> Jit {
        Jit { set, region: None, stubs: Default::default(), buffers: Default::default(), made: HashMap::new() }
    }

    fn compile(&mut self, ci: usize, code: &Code) -> Option<Made> {
        if !compile::can(code) {
            return None;
        }
        if self.region.is_none() {
            let mut r = Region::new()?;
            self.stubs = compile::prologue(&mut self.buffers.a);
            r.put(&self.buffers.a.words);
            self.region = Some(r);
        }
        let region = self.region.as_mut()?;
        self.buffers.skip = self.set.skip;
        let made = compile::compile(&mut self.buffers, self.stubs, region.used, ci, code)?;
        region.put(&self.buffers.a.words).then(|| Made { direct: made.direct, entries: made.entries.into() })
    }

    /// Give the feedback `fb` of code `ci` its machine code, made at the first request.
    #[cold]
    #[inline(never)]
    fn attach(&mut self, fb: &mut Feedback, ci: usize, code: &Code) {
        fb.heat = 0;
        if !self.made.contains_key(&ci) {
            let made = self.compile(ci, code);
            self.made.insert(ci, made);
        }
        let (Some(Some(m)), Some(r)) = (self.made.get(&ci), &self.region) else { return };
        let first = m.entries[0];
        debug_assert_eq!(first.pc, 0);
        fb.jit = Some(Box::new(Attached {
            // SAFETY: an offset that `compile` made for this region.
            call: if m.direct { unsafe { r.base.add(first.at as usize) } } else { std::ptr::null() },
            caches: fb.caches.as_ptr(),
            nregs: code.nregs.into(),
            nparams: code.nparams.into(),
            entries: m.entries.clone(),
        }));
    }
}

impl Realm {
    /// Turn the compiler on or off (`None`) for this realm. Call it before the first script of the realm runs.
    pub fn set_jit(&mut self, set: Option<Settings>) {
        self.jit = set.map(|s| Box::new(Jit::new(s)));
    }

    /// The setting of the environment, for a new realm.
    pub(crate) fn jit_from_env() -> Option<Box<Jit>> {
        Settings::env().map(|s| Box::new(Jit::new(s)))
    }

    /// The machine code of the code `ci` at `pc`: a call (0) or the target of a back edge. Counts the run when there is none yet.
    #[inline]
    pub(crate) fn jit_entry(&mut self, fb: &mut Feedback, ci: usize, code: &Code, pc: usize) -> Option<u32> {
        if fb.jit.is_none() {
            let jit = self.jit.as_deref_mut()?;
            fb.heat += 1;
            if fb.heat < jit.set.threshold {
                return None;
            }
            jit.attach(fb, ci, code);
        }
        let entries = &fb.jit.as_ref()?.entries;
        entries.binary_search_by_key(&(pc as u32), |e| e.pc).ok().map(|i| entries[i].at)
    }
}

/// Where the interpreter goes on after machine code.
pub(crate) struct Left {
    pub(crate) ci: usize,
    pub(crate) fp: usize,
    pub(crate) pc: usize,
    /// Throw this at `pc`.
    pub(crate) err: Option<Value>,
}

/// Run machine code from the entry `at` ([`Realm::jit_entry`]) in the frame `(ci, fp)`.
#[inline(never)]
pub(crate) fn run(realm: &mut Realm, stack: &mut [Value], fbs: &mut [Option<Box<Feedback>>], prog: &Codes, at: u32, ci: usize, fp: usize) -> Left {
    let base = realm.jit.as_ref().and_then(|j| j.region.as_ref()).expect("the region of the code").base;
    let caches = fbs[ci].as_ref().expect("the feedback of the running code").caches.as_ptr();
    let (func_shape, loc_code, loc_ctx) = realm.func_places();
    let regs = stack.as_mut_ptr_range();
    let mut cx = Ctx {
        prog,
        fbs: fbs.as_mut_ptr(),
        fbs_len: fbs.len(),
        stack_end: regs.end,
        fuel: &raw mut realm.fuel,
        watch_tag: realm.shapes.watch_tag_ptr(),
        base,
        func_shape,
        loc_code,
        loc_ctx,
        status: Status::Again,
        ci: ci as u64,
        // SAFETY: the frame is in the stack.
        regs: unsafe { regs.start.add(fp) },
        err: Value::UNDEFINED,
        panic: None,
        realm: &raw mut *realm,
    };
    // SAFETY: the first bytes of the region are the entry of `compile::prologue`, which has this type and keeps the callee-saved registers.
    // See the module comment for what the code itself rests on.
    let pc = unsafe {
        let enter: unsafe extern "C" fn(*mut Ctx, *const Value, *const Cache, *const u8) -> u64 = std::mem::transmute(base);
        enter(&raw mut cx, cx.regs, caches, base.add(at as usize))
    };
    if let Some(p) = cx.panic {
        std::panic::resume_unwind(p);
    }
    // SAFETY: the frame that machine code left is in the same stack.
    let fp = unsafe { cx.regs.offset_from(regs.start) } as usize;
    Left { ci: cx.ci as usize, fp, pc: pc as usize, err: (cx.status == Status::Throw).then_some(cx.err) }
}
