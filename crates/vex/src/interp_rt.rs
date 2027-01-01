//! Runtime services of the interpreter (`interp.rs`, plan step S2.6): the realm, the feedback vectors with their caches, and the slow
//! paths that the loop calls: conversions, arithmetic that is not on integers or doubles, property access, errors.
//!
//! **Realm.** One heap, one shape table, one atom table, the global object and the prototypes. Every pointer that the realm keeps is
//! walked as a root by [`Realm::collect`] (`consts`) or pinned as a shape (`pins`).
//!
//! **Collection.** The loop calls [`Realm::gate`] at the start of each op that allocates. It collects when the heap has passed the
//! task limit (`Heap::task_due`), with the frames of the JS stack as roots, and then the op runs with no collection inside. So an op
//! may keep a cell in a Rust local after the gate, and the slow paths here never collect. A task may pass the limit by one op, and the
//! slack of the limit (8 MiB, `heap.rs`) is far above what one op allocates.
//!
//! **Feedback.** Each code has one [`Feedback`] for the realm: a [`Cache`] for each site (same index as `Code::sites`), the atoms of
//! the code made canonical for this realm, and the shapes of its object literals. The code holds no realm pointer (design 6.11 item 11).
//!
//! Cache states of a property site (`Cache::state`), and the transitions:
//!
//! | State | Meaning | On a miss |
//! | --- | --- | --- |
//! | `FRESH` | never ran | the slow path runs and the state becomes `SEEN`; no entry is made, so code that runs once costs no entry |
//! | `SEEN` | ran once | the slow path runs; for a cacheable shape the record gets the entry and the state becomes `MONO` |
//! | `MONO` | one entry in the record: (shape, place, shape after an add) | for another cacheable shape: the entries go to a pool, the record keeps the first, state `POLY` |
//! | `POLY` | 2 to 4 entries; the pool holds all, the record one of them | the pool is scanned in the slow path; a fifth shape makes the state `MEGA` |
//! | `MEGA` | too many shapes | the lookup runs with no cache work. The record has shape 0, which no object has |
//!
//! A hit is the compare of the shape id of the receiver with `Cache::shape`, then one load or store at `Cache::loc` (`Obj::loc`).
//! A set that adds a property is a hit too: the entry has the shape after the add, and the hit stores the value and the new shape id.
//! That entry is made only when the new slot is inline, so no allocation is needed. A cache guarded by shape ID does not take
//! dictionary shapes (`Shapes::cacheable`). Global sites instead guard the address of an own data slot with the global mutation tag.
//!
//! **Prototype entries** (`docs/internal/design-js2-proto-ic.md`). A read that finds a data property on the prototype chain makes an entry too.
//! The record keeps `shape` 0 (the own-property hit never matches), the shape of the receiver in `to` (a shape id is never 0), and the
//! index of a [`ProtoHit`] in `Feedback::protos` in `loc`. An entry for an accessor (on the chain, or of the receiver itself) has the bit
//! `ACC` in its epoch, so the hit in the loop fails and the slow path gives the getter. The hit compares the shape of the receiver, then the entry's epoch with
//! `Shapes::proto_epoch`, then reads the slot of the holder. The shape of the receiver fixes its prototype, so the chain below the
//! receiver changes only when an object on it changes: `fill_proto` marks the holder and each link with `F_PROTO`, and each shape
//! change of a marked object bumps the epoch (`Obj::set_shape`). A read of a string, a number or a boolean uses the keys `K_STR`,
//! `K_NUM` and `K_BOOL` in `to`, and the slow path only. A collection bumps the epoch too, so an entry never outlives a collection
//! and no pointer of an entry is a root. A site that is stale `PROTO_REFILLS` times goes to `MEGA`.
//!
//! After a collection that freed a shape (`Shapes::epoch` changed) [`Realm::collect`] clears every record, because an id may name
//! another shape now.
//!
//! The slow operator paths use the conversions here. `ToPrimitive` calls script and native methods (`builtins.rs`).
use crate::atoms::{Atoms, SharedAtoms};
use crate::bytecode::{CF_ARGS, Code};
use crate::cell::Layout;
use crate::gc::{Marker, collect};
use crate::heap::Heap;
use crate::codes::Codes;
use crate::interp::LazyCompile;
use crate::reenter::Machine;
use crate::builtins::{Hint, Native};
use crate::object::K_PROXY;
use crate::object::{Ctx, F_ARGS, F_CLASS, F_ELEMS_FIXED, F_ELEMS_RO, F_HOST, F_LAZY, F_LAZYM, F_LAZYTAB, F_LEN_RO, F_NATIVE, F_NOEXT, F_PROTO, F_SLOWIDX, K_WRAP, ODD_ELEMS, Obj};
use crate::shapes::{A_ACC, A_C, A_E, A_W, Entry, ShapeId, Shapes};
use crate::string::{Chars, Str};
use crate::value::{Kind, Value};
use std::rc::Rc;
use std::collections::HashMap;
use std::sync::Arc;

/// The switches of the segregated idle evacuation, read once. `BARE_EVAC_SEG=1`: the host's idle collection separates the hot cells
/// from the cold ones (`Heap::evacuate`) after a hotness window (`Realm::raw_evac_window`, `BARE_EVAC_WINDOW_MS`, 2,500 by default).
/// `BARE_COLD_SEG=1` (off by default) does that and then writes the cold blocks to the spill file (`Realm::spill_cold`):
/// the pure-cold blocks of the evacuation and the untouched blocks that stayed in place. The cold policy of every 30 s
/// (`Heap::cold_tick`) does not run then.
struct Seg {
    evac: bool,
    cold: bool,
    window: std::time::Duration,
}

fn seg() -> &'static Seg {
    static SEG: std::sync::LazyLock<Seg> = std::sync::LazyLock::new(|| {
        let on = |k: &str| std::env::var_os(k).is_some_and(|v| v == "1");
        // Off by default: the spill gave no idle gain on Teams and its restores can stall the main thread.
        let cold = on("BARE_COLD_SEG");
        let ms = std::env::var("BARE_EVAC_WINDOW_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(2500);
        Seg { evac: cold || on("BARE_EVAC_SEG"), cold, window: std::time::Duration::from_millis(ms) }
    });
    &SEG
}

#[cfg(test)]
thread_local! {
    /// The calls of [`Realm::get_field_slow`]: a read that missed its inline cache (tests count the hits with it).
    pub(crate) static SLOW_GETS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A thrown value (the result of a failed op).
pub type R<T> = Result<T, Value>;

pub const FRESH: u8 = 0;
pub const SEEN: u8 = 1;
pub const MONO: u8 = 2;
pub const POLY: u8 = 3;
pub const MEGA: u8 = 4;
/// Entries of a polymorphic site.
const POLY_MAX: usize = 4;
/// The default of `Realm::evac_min`: an evacuation gives back at least 4 MiB net.
const EVAC_MIN: usize = 4 << 20;
/// Bit of `to` in a pool entry of a read site: the entry is a prototype entry, and the other bits are its index in `Feedback::protos`.
const PROTO: u32 = 1 << 31;
/// The receiver keys of a prototype entry for a string, a number and a boolean. A shape id is below `SHAPE_CAP`, so none collides.
const K_STR: u32 = u32::MAX - 1;
const K_NUM: u32 = u32::MAX - 2;
const K_BOOL: u32 = u32::MAX - 3;
/// Times that a prototype entry may be made again after its epoch changed (between two collections) before the site goes to `MEGA`.
const PROTO_REFILLS: u32 = 16;

/// The hot part of a feedback record (design 6.10 item 12): 16 bytes. `shape` is the shape id of the receiver (0: no entry). `loc` is
/// the place of the slot (`Obj::loc`). `to` is the shape id after an add (0: the property is there already). `poly` is the index of
/// the pool entry in the state `POLY`.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct Cache {
    pub shape: u32,
    pub loc: u32,
    pub to: u32,
    pub state: u8,
    /// The site read the `length` of an array or a string: the loop asks [`Realm::fast_len`] before the slow path.
    pub len: bool,
    pub poly: u16,
}

impl Cache {
    /// A site of `GetGlobal` or `SetGlobal` holds in `shape` the tag of the global object (`Shapes::watch_tag`, never a shape id) and in
    /// `loc` and `to` the address of the slot of the global (low and high 32 bits), so a hit is one compare and one load or store.
    #[inline]
    pub fn global_slot(&self) -> *mut Value {
        std::ptr::with_exposed_provenance_mut((self.loc as u64 | (self.to as u64) << 32) as usize)
    }

    fn global_entry(tag: u32, slot: *mut Value) -> Cache {
        let a = slot.expose_provenance() as u64;
        Cache { shape: tag, loc: a as u32, to: (a >> 32) as u32, state: MONO, len: false, poly: 0 }
    }

    /// The record's entry as a pool entry (`Poly::e`): `(shape or receiver key, loc, to)`.
    fn tuple(&self) -> (u32, u32, u32) {
        if self.shape == 0 && self.to != 0 { (self.to, 0, PROTO | self.loc) } else { (self.shape, self.loc, self.to) }
    }
}

/// Added to the epoch of a prototype entry whose slot holds the getter of an accessor. No epoch gets so large, so the loop, which reads only data
/// entries, leaves such an entry to the slow path.
const ACC: u64 = 1 << 63;
/// The epoch of an entry for an own accessor of the receiver: the shape of the receiver fixes it, so it is never stale. `holder` is not used.
const OWN_ACC: u64 = u64::MAX;

/// A prototype entry: the object that holds the property, the place of its slot (`Obj::loc_now`) and the epoch of `Shapes` at which
/// the entry was made. It is valid while the epoch is the current one (see the module comment), and then the holder is alive.
#[derive(Clone, Copy, Debug)]
pub struct ProtoHit {
    pub holder: Obj,
    pub loc: u32,
    pub epoch: u64,
    refills: u32,
}

impl ProtoHit {
    /// The answer of a read that found `v` in the slot of the entry.
    #[inline]
    fn got(&self, v: Value) -> Got {
        if self.epoch & ACC == 0 {
            Got::Val(v)
        } else if v.is_undefined() {
            Got::Val(Value::UNDEFINED)
        } else {
            Got::Get(v)
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Poly {
    n: u8,
    /// How many times `last` missed the record with no miss of another shape between (see [`Poly::missed`]).
    missed: u8,
    /// The shape that missed the record last.
    last: u32,
    e: [(u32, u32, u32); POLY_MAX],
}

/// An entry of [`Realm::mega`]: what a read of `name` on an object with the shape `shape` finds. An own data property has `holder`
/// `None`. An entry of a prototype is valid while its epoch is the current one, as [`ProtoHit`].
#[derive(Clone, Copy, Default)]
struct MegaHit {
    name: u64,
    shape: u32,
    loc: u32,
    proto: Option<ProtoHit>,
}

/// Entries of [`Realm::mega`], a power of two.
const MEGA_LEN: usize = 1024;

/// The feedback vector of one code for one realm.
#[derive(Debug, Default)]
pub struct Feedback {
    pub caches: Box<[Cache]>,
    /// `Code::atoms[i]` as the canonical atom of this realm, made at the first use.
    pub names: Box<[Option<Str>]>,
    /// The shape of each object literal recipe, made at the first use. It is pinned.
    pub lits: Box<[Option<ShapeId>]>,
    poly: Vec<Poly>,
    /// The prototype entries of the sites. Nothing here is a root; an entry is read only while its epoch is current.
    pub protos: Vec<ProtoHit>,
    /// The template object of each tagged template site (`GetTemplate`): the site and the object.
    pub tmpl: Vec<(u32, Value)>,
    pub ready: bool,
    /// The calls and the back edges since the machine code of the code was asked for (`jit`).
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub(crate) heat: u32,
    /// The machine code of the code. It has the address of `caches`.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub(crate) jit: Option<Box<crate::jit::Attached>>,
}

impl Poly {
    /// `shape` missed the record of the site: must its entry go there? The next object of this shape then hits in the loop: a class whose
    /// objects got more room (`Shapes::made_root`) leaves the old shape behind. Only after 16 misses with no other shape between, because the
    /// move is lost work at a site whose shapes take turns.
    fn missed(&mut self, shape: u32) -> bool {
        if std::mem::replace(&mut self.last, shape) != shape {
            self.missed = 0;
        }
        self.missed = (self.missed + 1) % 16;
        self.missed == 0
    }
}

impl Feedback {
    pub fn init(&mut self, code: &Code) {
        if self.ready {
            *self = Self::default();
        }
        self.caches = vec![Cache::default(); code.sites.len()].into();
        self.names = vec![None; code.atoms.len()].into();
        self.lits = vec![None; code.recipes.len()].into();
        self.ready = true;
    }

    fn clear(&mut self) {
        self.caches.iter_mut().for_each(|c| *c = Cache::default());
        self.poly.clear();
        self.protos.clear();
    }

    /// Rewrite the atoms and the template objects to their copies after an evacuation. The entries hold shape ids and slot places, so
    /// they stay.
    fn fix(&mut self, m: &crate::heap::Moving) {
        use crate::heap::Fix;
        self.names.fix(m);
        self.tmpl.iter_mut().for_each(|t| t.1.fix(m));
    }

    /// A collection bumped the epoch: every entry is stale, and a site may fill again.
    fn collected(&mut self) {
        self.protos.iter_mut().for_each(|p| p.refills = 0);
    }

    /// Mark what the vector keeps alive: its atoms and literal shapes.
    pub fn walk(&self, m: &mut Marker) {
        self.names.iter().flatten().for_each(|s| m.value(s.value()));
        self.lits.iter().flatten().for_each(|s| m.shape(*s));
        self.tmpl.iter().for_each(|t| m.value(t.1));
    }

    /// Entries in the pool for the site, for tests.
    pub fn entries(&self, site: usize) -> usize {
        let c = &self.caches[site];
        match c.state {
            MONO => 1,
            POLY => self.poly[c.poly as usize].n as usize,
            _ => 0,
        }
    }

    /// Record an entry after a slow path found `(shape, loc, to)` for the site. See the table in the module comment.
    fn fill(&mut self, site: usize, shape: u32, loc: u32, to: u32) {
        let c = &mut self.caches[site];
        match c.state {
            FRESH => c.state = SEEN,
            SEEN => *c = if to & PROTO != 0 { Cache { shape: 0, loc: to & !PROTO, to: shape, state: MONO, len: false, poly: 0 } } else { Cache { shape, loc, to, state: MONO, len: false, poly: 0 } },
            MONO => match u16::try_from(self.poly.len()) {
                Ok(i) => {
                    let mut p = Poly { n: 2, ..Poly::default() };
                    p.e[0] = c.tuple();
                    p.e[1] = (shape, loc, to);
                    self.poly.push(p);
                    c.poly = i;
                    c.state = POLY;
                }
                Err(_) => *c = Cache { state: MEGA, ..Cache::default() },
            },
            POLY => {
                let p = &mut self.poly[c.poly as usize];
                if (p.n as usize) < POLY_MAX {
                    p.e[p.n as usize] = (shape, loc, to);
                    p.n += 1;
                } else {
                    *c = Cache { state: MEGA, ..Cache::default() };
                }
            }
            _ => {}
        }
    }

    /// The index in `protos` of the prototype entry of the site for the receiver key `key` (a shape id or `K_STR`, ...).
    #[inline]
    fn proto_idx(&mut self, site: usize, key: u32) -> Option<usize> {
        let c = &mut self.caches[site];
        if c.shape == 0 && c.to == key {
            return Some(c.loc as usize);
        }
        if c.state != POLY {
            return None;
        }
        let p = &mut self.poly[c.poly as usize];
        let i = p.e[..p.n as usize].iter().find(|e| e.0 == key && e.2 & PROTO != 0)?.2 & !PROTO;
        if p.missed(key) {
            (c.shape, c.loc, c.to) = (0, i, key);
        }
        Some(i as usize)
    }

    /// Record a prototype entry for the receiver key `key` of a site (the site is `SEEN` or has entries). A stale one is made again.
    fn add_proto(&mut self, site: usize, key: u32, hit: ProtoHit) {
        if let Some(i) = self.proto_idx(site, key) {
            self.protos[i] = ProtoHit { refills: self.protos[i].refills + 1, ..hit };
            return;
        }
        let i = self.protos.len() as u32;
        if i < PROTO >> 1 {
            self.protos.push(hit);
            self.fill(site, key, 0, PROTO | i);
        }
    }

    /// The pool entry of a `POLY` site for `shape`. It may go to the record (`Poly::missed`).
    fn poly_find(&mut self, site: usize, shape: u32) -> Option<(u32, u32)> {
        let c = &mut self.caches[site];
        if c.state != POLY {
            return None;
        }
        let p = &mut self.poly[c.poly as usize];
        let e = *p.e[..p.n as usize].iter().find(|e| e.0 == shape)?;
        if e.2 & PROTO == 0 && p.missed(shape) {
            (c.shape, c.loc, c.to) = e;
        }
        Some((e.1, e.2))
    }
}

/// The result of a property read that may need a call: the value, or the getter that the interpreter must call with the receiver.
#[derive(Clone, Copy, Debug)]
pub enum Got {
    Val(Value),
    Get(Value),
}

/// The result of a property write that may need a call: done, or the setter that the interpreter must call with the receiver and the
/// value.
#[derive(Clone, Copy, Debug)]
pub enum Put {
    Done,
    Set(Value),
    /// The write did not happen (a read-only property, an accessor with no setter, a primitive): strict code throws a TypeError.
    Fail,
}

/// What a property lookup found: a data value, or the getter and the setter of an accessor.
#[derive(Clone, Copy, Debug)]
pub enum Slot {
    Proxy(Obj),
    Typed(Obj, usize),
    Data(Value),
    Acc(Value, Value),
}

/// A property key: an array index or a name (a canonical atom of the realm).
#[derive(Clone, Copy, Debug)]
pub enum Key {
    Idx(u32),
    Name(Str),
}

impl Key {
    /// Encode a converted key in a register for a later property access.
    pub(crate) fn as_value(self) -> Value {
        match self {
            Key::Idx(i) => Realm::num(i as f64),
            Key::Name(s) => s.key_value(),
        }
    }
}

/// The kinds of error that the interpreter throws. The value is the index in `Realm::error_protos`.
#[derive(Clone, Copy, Debug)]
pub enum ErrKind {
    Type,
    Reference,
    Range,
    Syntax,
    Plain,
}

/// The execution state and heap for the active ECMAScript realm.
pub struct Realm {
    pub(crate) shared_memory: Option<Box<crate::shared_memory::SharedMemory>>,
    realms: Option<Box<realms::Realms>>,
    pub heap: Heap,
    pub shapes: Shapes,
    pub atoms: Atoms,
    pub(crate) state: RealmState,
    pub k_constructor: Str,
    pub k_raw: Str,
    /// Counter of the private names (`NewPrivateName`).
    pub private_n: u32,
    pub k_prototype: Str,
    /// The hidden property that holds the `[[PrimitiveValue]]` of a wrapper object (`bi_wrap.rs`).
    pub k_prim: Str,
    pub k_length: Str,
    pub k_name: Str,
    pub k_message: Str,
    pub k_value_of: Str,
    pub k_to_string: Str,
    /// The `Promise` built-ins, the job queue and the rejections (`promise.rs`).
    pub(crate) pr: crate::promise::Promises,
    /// The module records and the `import()` calls that wait for the host (`module.rs`).
    pub(crate) md: crate::module::Modules,
    pub(crate) unscopables: Option<Str>,
    /// `Symbol.isConcatSpreadable`, from the first read of a member of `Symbol`.
    pub(crate) concat_spreadable: Option<Str>,
    pub(crate) wk: [Str; crate::bi_symbol::WK],
    /// The registry of `Symbol.for`: an object with no prototype, made at the first call. It is a root.
    pub(crate) registry: Option<Obj>,
    pub(crate) proxy_natives: Option<usize>,
    pub(crate) proxy_depth: u32,
    /// The built-ins written in Rust (`builtins.rs`).
    pub natives: Vec<Native>,
    /// The shared atom of the `name` and the `length` of each code (`Code::fn_name`, `Code::fn_len`), for `Realm::fn_props`.
    pub fn_info: Vec<(Option<Str>, u16)>,
    /// The index of the native that runs a bound function.
    pub(crate) bound_id: i32,
    /// While a native runs: the function cell that was called, and `new.target` (`undefined` for a plain call).
    pub callee: Value,
    pub nt: Value,
    /// A native that asks the interpreter to call a function (`call`, `apply`, a bound function): the function and `this`. The
    /// arguments are in `tail_args`.
    pub tail: Option<(Value, Value)>,
    pub tail_args: Vec<Value>,
    /// Nesting of conversions that call built-ins (`toString` of an array of arrays): a cycle ends with a `RangeError`.
    pub(crate) depth: u32,
    /// The state of `Math.random` (0: not seeded yet).
    pub(crate) rng: u64,
    /// `typeof` results: undefined, object, boolean, number, string, function, symbol, bigint.
    tnames: [Str; 8],
    /// Every value that the realm keeps and the collector must mark.
    pub(crate) consts: Vec<Value>,
    /// The index in `consts` of [`Realm::nothing`] (0: not made yet).
    nothing: usize,
    /// How copies between plain objects go (`copy_plan.rs`).
    pub(crate) plans: crate::copy_plan::Plans,
    /// The entry for the `length` of the last list of the host that an array iterator read: the shape of the list, where the getter is, and
    /// the getter when it is the one of the host (else `undefined`), so that the host can answer with no call. The slot can get another getter
    /// with no change of the epoch, so each use compares the two.
    list_len: Option<(u32, ProtoHit, Value)>,
    /// The last answers of `Object.prototype.toString` (`bi_object.rs`), by shape id. Empty until the first call.
    pub(crate) tags: Vec<Option<crate::bi_object::TagHit>>,
    /// Shapes that no object may have yet.
    pub(crate) pins: Vec<ShapeId>,
    /// The top frame when a collection runs: code index, frame pointer, `pc` of the safepoint.
    pub cur: (usize, usize, u32),
    /// The state of `Error.stack` (`error_stack.rs`).
    pub(crate) es: crate::error_stack::ErrStack,
    /// The program that the realm runs, the code indexes of its default constructors, and the back edges that may still run (`Vm` sets
    /// the first two, and copies the third at each call from the host). A native that calls a script function needs all three.
    pub(crate) prog: Rc<Codes>,
    pub(crate) dctor: [usize; 2],
    pub(crate) fuel: u64,
    /// Machines (a JS stack and a feedback vector) that no nested call uses now, and the nesting of nested calls: `reenter.rs`.
    pub(crate) pool: Vec<Machine>,
    /// The reads of the sites with too many shapes (`MEGA`), by shape and name. Empty until the first one, and after each collection:
    /// a collection can free a shape id or an atom.
    mega: Vec<MegaHit>,
    /// The compiler to machine code. `None`: off.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub(crate) jit: Option<Box<crate::jit::Jit>>,
    pub(crate) nest: u32,
    /// Bytes of Rust stack in the segments that nested calls grew (`Realm::grow`); the budget of `reenter.rs` bounds it.
    pub(crate) grown: usize,
    /// The state of the interface to the host (`api.rs`).
    pub(crate) api: crate::api::ApiState,
    /// The compiler of the stubs of the program, if it has any (`Op::Lazy`, in any run: `Realm::compile_stub`).
    pub lazy: Option<Box<dyn LazyCompile>>,
    /// The texts that a classic script or an indirect eval may run again with no new code: the hash of the text, the mode and the
    /// name, the mode, and the code index of the top level, oldest first (`Realm::script_code_reused`).
    pub(crate) reuse: Vec<(u64, crate::compile::ScriptMode, usize)>,
    /// The code indexes of the functions that `Function` and its kin made (`dynamic_function`), with the length of their keyword.
    /// `Function.prototype.toString` adds the name `anonymous` to their text, as the spec's source text has it.
    pub(crate) dynamic_fns: HashMap<usize, usize>,
    /// Recent short strings that `JSON.parse` and the structured clone made (`Realm::value_str`).
    pub(crate) value_strs: Option<Box<crate::bi_string::ValueStrs>>,
    epoch: u32,
    pub collections: u32,
    /// The time of the last step of the cold policy (`Heap::cold_tick`).
    cold_tick: Option<std::time::Instant>,
    /// The idle collection writes the cold blocks to the spill file (`BARE_COLD_SEG`, `Realm::spill_cold`). Tests that drive the
    /// spill by hand turn it off.
    pub(crate) cold_seg: bool,
    /// The length of the hotness window before the idle collection (`Realm::raw_evac_window`, `BARE_EVAC_WINDOW_MS`).
    pub evac_window: std::time::Duration,
    /// The fault-backs that the last `coldback:` log line gave.
    backs_logged: usize,
    /// When the last `vexmem:` log line was printed.
    mem_logged: Option<std::time::Instant>,
    /// What the last collection counted.
    pub last_gc: crate::gc::Stats,
    /// Evacuation of sparse blocks (`Heap::evacuate`) in the collections that the host runs between tasks: the least net bytes that an
    /// evacuation must give back. `None`: off (`BARE_EVAC=0`; on by default, `BARE_EVAC_MIN_KIB` sets the bytes).
    pub evac_min: Option<usize>,
    /// Evacuation runs only in the host's idle collection: the page took no input and no navigation for this long. The host reads it
    /// (`Realm::raw_evac_idle`); timers, network and message tasks may run in that time.
    pub evac_idle: std::time::Duration,
    /// The idle collection moves cells only when no script ran from the top for this long, so that it does not see the temporaries of
    /// a task. The time of the last run is `ApiState::ran`. 250 ms by default, so that a timer of one second does not block it;
    /// `BARE_EVAC_QUIET_MS` sets it.
    pub evac_quiet: std::time::Duration,
    /// What the last evacuation found and did.
    pub last_evac: crate::heap::EvacStats,
    /// `RegExp`: `None` until the first use (`regexp_rt.rs`).
    pub(crate) rx: Option<Box<crate::regexp_rt::Rx>>,
    /// `Map`, `Set`, `WeakMap` and `WeakSet` (`bi_collections.rs`).
    pub(crate) coll: Option<Box<crate::bi_collections::Colls>>,
    pub(crate) intl: Option<Box<crate::bi_intl::State>>,
}

/// The global environment and intrinsic state of one realm.
pub struct RealmState {
    pub global: Obj,
    pub object_proto: Obj,
    pub function_proto: Obj,
    pub array_proto: Obj,
    /// The prototype epoch and the proof that the stock array chain has no named indices.
    array_push_proof: (u64, bool),
    /// The last shape of a function with the `Symbol.hasInstance` of `Function.prototype`, and the `Shapes::proto_epoch` at which that was so.
    plain_instance: (u32, u64),
    pub(crate) array_ctor: Value,
    /// The getter `Array[Symbol.species]` of the start.
    pub(crate) array_species: Value,
    pub error_proto: Obj,
    pub s_object: ShapeId,
    pub s_array: ShapeId,
    pub s_func: ShapeId,
    /// The shape of an arguments object: an array with the prototype of `Object`.
    s_args: Option<ShapeId>,
    /// `%Array.prototype.values%`, the value of `Symbol.iterator` of each arguments object; made at the first one (`Realm::new_args`).
    pub(crate) args_iter: Value,
    /// The raw id of `s_func` and the places of its two hidden slots (the code index and the context): the call reads them with no
    /// shape lookup.
    func_shape: u32,
    loc_code: u32,
    loc_ctx: u32,
    pub string_proto: Obj,
    pub number_proto: Obj,
    pub boolean_proto: Obj,
    /// `Symbol.prototype`, and the well-known symbols in the order of `bi_symbol::WK` (`bi_symbol.rs`). The members of `Symbol` and of
    /// the prototype are made at the first use of either (`Realm::fn_props`).
    pub symbol_proto: Obj,
    pub(crate) bigint_intrinsics: Option<(Obj, Obj)>,
    pub symbol_ctor: Option<Obj>,
    /// The lazy tables of the built-in objects (`lazy.rs`).
    pub(crate) ltab: crate::lazy::Lazy,
    pub(crate) intl_locale_proto: Option<Obj>,
    /// `TypeError.prototype` and the others, by `ErrKind`.
    pub error_protos: [Obj; 7],
    pub(crate) date_proto: Obj,
    /// The shape of a built-in function cell: slot 0 is the index in `natives`, slots 1 to 3 are free for the function (a bound function).
    pub s_native: ShapeId,
    /// The generator prototype, the shape of an iterator result and the names of the hidden slots of a generator (`gen.rs`).
    pub(crate) genr: crate::generator::GenRealm,
    /// The slots of the prelude (`prelude_pre.rs`): `undefined` until the first read. The first slots are the helpers that natives call
    /// through the tail channel (`bi_object.rs`).
    pub(crate) pre: [Value; crate::prelude_pre::NPRE],
    /// The global lexical environment: the top-level `let`, `const` and `class` names of the scripts that ran, each with its context
    /// and slot (`DeclLex`). A global read that the global object does not answer looks here. The collector marks the names and contexts.
    pub(crate) lex: HashMap<u64, (Str, Value, u32, bool)>,
}

struct RealmBootstrapKeys {
    k_code: Str,
    k_ctx: Str,
    k_home: Str,
    k_fields: Str,
    k_link: Str,
    k_prim: Str,
    k_then: Str,
    k_pstate: Str,
    k_presult: Str,
    hidden: [Str; 4],
    k_value: Str,
    k_done: Str,
    gkeys: [Str; 6],
    empty: Str,
}

struct RealmBootstrap {
    state: RealmState,
    pr: crate::promise::Promises,
    consts: Vec<Value>,
    pins: Vec<ShapeId>,
}

impl RealmState {
    /// Rewrite the cells of the realm's own objects to their copies after an evacuation (`Realm::fix_roots`).
    pub(crate) fn fix(&mut self, m: &crate::heap::Moving) {
        use crate::heap::Fix;
        [&mut self.global, &mut self.object_proto, &mut self.function_proto, &mut self.array_proto, &mut self.error_proto, &mut self.string_proto, &mut self.number_proto, &mut self.boolean_proto, &mut self.symbol_proto, &mut self.date_proto]
            .into_iter()
            .for_each(|o| o.fix(m));
        self.error_protos.fix(m);
        self.array_ctor.fix(m);
        self.array_species.fix(m);
        self.args_iter.fix(m);
        self.bigint_intrinsics.fix(m);
        self.symbol_ctor.fix(m);
        self.intl_locale_proto.fix(m);
        self.ltab.fix(m);
        let g = &mut self.genr;
        g.proto.fix(m);
        g.keys.fix(m);
        g.func_proto.fix(m);
        g.async_proto.fix(m);
        [&mut g.ag.proto, &mut g.ag.func_proto, &mut g.ag.iter_proto, &mut g.ag.afs_proto].into_iter().for_each(|o| o.fix(m));
        g.ag.afs_next.fix(m);
        self.pre.fix(m);
        for (k, c, _, _) in self.lex.values_mut() {
            k.fix(m);
            c.fix(m);
        }
    }

    fn mark_roots(&self, m: &mut Marker) {
        if let Some(proto) = self.intl_locale_proto {
            m.value(proto.value());
        }
        for (key, context, _, _) in self.lex.values() {
            m.value(key.value());
            m.value(*context);
        }
    }

    fn allocate(heap: &mut Heap, shapes: &mut Shapes, keys: RealmBootstrapKeys) -> RealmBootstrap {
        let RealmBootstrapKeys { k_code, k_ctx, k_home, k_fields, k_link, k_prim, k_then, k_pstate, k_presult, hidden, k_value, k_done, gkeys, empty } = keys;
        let root = shapes.root(Layout::Object, None, 4);
        let object_proto = Obj::new(heap, shapes, root).expect("memory");
        let proto = Some(object_proto.cell());
        let s_object = shapes.root(Layout::Object, proto, 4);
        let function_proto_shape = shapes.add(s_object, hidden[0], 0).expect("shape");
        let function_proto = Obj::new(heap, shapes, function_proto_shape).expect("memory");
        let array_proto_shape = shapes.root(Layout::Indexed, proto, 2);
        let array_proto = Obj::new(heap, shapes, array_proto_shape).expect("memory");
        let error_proto = Obj::new(heap, shapes, s_object).expect("memory");
        let global = Obj::new(heap, shapes, s_object).expect("memory");
        let s_array = shapes.root(Layout::Indexed, Some(array_proto.cell()), 0);
        let f = shapes.root(Layout::Object, Some(function_proto.cell()), 4);
        let f = shapes.add(f, k_code, 0).expect("shape");
        let f = shapes.add(f, k_ctx, 0).expect("shape");
        let f = shapes.add(f, k_home, 0).expect("shape");
        let f = shapes.add(f, k_fields, 0).expect("shape");
        let s_func = shapes.add(f, k_link, 0).expect("shape");
        let wrapper = shapes.add(s_object, k_prim, 0).expect("shape");
        let [string_proto, number_proto, boolean_proto] =
            [empty.value(), Value::int(0), Value::bool(false)].map(|v| Obj::new_wrapper(heap, shapes, wrapper, v));
        let symbol_proto = Obj::new(heap, shapes, s_object).expect("memory");
        let pr = crate::promise::Promises::new(heap, shapes, s_object, k_then, k_pstate, k_presult);
        // The prototypes of `TypeError` and the others inherit from `Error.prototype`.
        let eshape = shapes.root(Layout::Object, Some(error_proto.cell()), 4);
        let mut error_protos = [error_proto; 7];
        for (i, p) in error_protos.iter_mut().enumerate() {
            if i != 4 {
                *p = Obj::new(heap, shapes, eshape).expect("memory");
            }
        }
        let s_native = hidden.iter().fold(shapes.root(Layout::Object, Some(function_proto.cell()), 4), |f, k| shapes.add(f, *k, 0).expect("shape"));
        let gen_proto = Obj::new(heap, shapes, s_object).expect("memory");
        let s_iter = {
            let s = shapes.root(Layout::Object, proto, 2);
            let s = shapes.add(s, k_value, A_W | A_E | A_C).expect("shape");
            shapes.add(s, k_done, A_W | A_E | A_C).expect("shape")
        };
        let mut consts: Vec<Value> = [object_proto, function_proto, array_proto, error_proto, global, string_proto, number_proto, boolean_proto, symbol_proto].iter().map(|o| o.value()).collect();
        consts.extend(error_protos.iter().map(|o| o.value()));
        consts.extend(hidden.iter().chain(&gkeys).chain([&k_value, &k_done]).map(|s| s.value()));
        consts.push(gen_proto.value());
        let pins = vec![s_object, s_array, s_func, s_native, s_iter, pr.shape];
        let probe = Obj::new(heap, shapes, s_func).expect("memory");
        let (func_shape, loc_code, loc_ctx) = (s_func.raw(), probe.loc(shapes, 0), probe.loc(shapes, 1));
        assert!(loc_code >> 9 == 0 && loc_ctx >> 9 == 0, "the code and the context of a function are inline slots");

        RealmBootstrap {
            state: Self {
                global,
                object_proto,
                function_proto,
                array_proto,
                array_push_proof: (0, false),
                plain_instance: (0, 0),
                array_ctor: Value::UNDEFINED,
                array_species: Value::UNDEFINED,
                error_proto,
                s_object,
                s_array,
                s_func,
                s_args: None,
                args_iter: Value::UNDEFINED,
                func_shape,
                loc_code,
                loc_ctx,
                string_proto,
                number_proto,
                boolean_proto,
                symbol_proto,
                bigint_intrinsics: None,
                symbol_ctor: None,
                ltab: Default::default(),
                intl_locale_proto: None,
                error_protos,
                date_proto: object_proto,
                s_native,
                genr: crate::generator::GenRealm { proto: gen_proto, s_iter, keys: gkeys, func_proto: None, async_proto: None, async_shape: None, ag: Default::default() },
                pre: [Value::UNDEFINED; crate::prelude_pre::NPRE],
                lex: HashMap::new(),
            },
            pr,
            consts,
            pins,
        }
    }
}

impl std::ops::Deref for Realm {
    type Target = RealmState;

    fn deref(&self) -> &RealmState {
        &self.state
    }
}

impl std::ops::DerefMut for Realm {
    fn deref_mut(&mut self) -> &mut RealmState {
        &mut self.state
    }
}

const TYPEOF: [&str; 8] = ["undefined", "object", "boolean", "number", "string", "function", "symbol", "bigint"];

fn element_of(o: Value, key: Value) -> Option<(Obj, u32)> {
    Some((Realm::obj(o)?, u32::try_from(key.as_int()?).ok()?))
}

/// `o[key] = v` when `o` is an array with plain elements and has the element. False: nothing changed. Out of line: the loop of the
/// interpreter keeps its registers.
#[inline(never)]
pub(crate) fn put_element(o: Value, key: Value, v: Value) -> bool {
    element_of(o, key).is_some_and(|(o, i)| o.is_indexed() && !o.has_flag(ODD_ELEMS) && o.put_dense(i, v, false))
}

impl Realm {
    /// The word `fp-1` of a frame of `code` with `CF_ARGS` or `CF_REST`: the arguments object, or the array of the rest parameter.
    #[inline(never)]
    pub(crate) fn frame_args(&mut self, code: &Code, args: &[Value]) -> Value {
        if code.flags & CF_ARGS != 0 {
            return self.new_args(args);
        }
        let rest = args.get(code.nparams as usize - 1..).unwrap_or(&[]);
        Obj::array(&mut self.heap, &self.shapes, self.state.s_array, rest).expect("memory").value()
    }

    /// The array of the rest parameter `i` from the arguments object `all`.
    pub(crate) fn rest_of(&mut self, all: Value, i: usize) -> Value {
        let all = Realm::obj(all).expect("the arguments of the frame");
        let vals: Vec<Value> = (i as u32..all.len()).map(|i| all.get_element(i).unwrap_or(Value::UNDEFINED)).collect();
        Obj::array(&mut self.heap, &self.shapes, self.state.s_array, &vals).expect("memory").value()
    }

    /// Make an arguments object with own properties for its length and iterator.
    pub(crate) fn new_args(&mut self, args: &[Value]) -> Value {
        if self.args_iter.is_undefined() {
            self.args_iter = self.array_values();
        }
        let shape = match self.s_args {
            Some(shape) => shape,
            None => {
                let shape = self.shapes.root(Layout::Indexed, Some(self.object_proto.cell()), 2);
                let shape = self.shapes.add(shape, self.k_length, crate::builtins::HIDDEN).expect("shape");
                let key = self.wk[crate::bi_symbol::ITERATOR];
                let shape = self.shapes.add(shape, key, crate::builtins::HIDDEN).expect("shape");
                self.pins.push(shape);
                self.s_args = Some(shape);
                shape
            }
        };
        let o = Obj::array(&mut self.heap, &self.shapes, shape, args).expect("memory");
        o.set_slot(&self.shapes, 0, Realm::num(args.len() as f64));
        o.set_slot(&self.shapes, 1, self.args_iter);
        o.set_flag(F_ARGS);
        o.value()
    }

    /// Turn the hotness window and the segregated idle evacuation of this realm on or off (`BARE_EVAC_SEG=1` does it for every realm).
    pub fn set_evac_seg(&mut self, on: bool) {
        self.heap.evac_seg = on;
    }

    /// Start the hotness window of the idle collection (`Heap::watch_begin`), when `BARE_EVAC_SEG=1` or `BARE_COLD_SEG=1` asks for it.
    /// Gives when to ask again: `None` means the window is long enough (or off), so the host may run the idle collection now
    /// (`raw_evac_open`, `raw_collect`). A collection that is not the idle one closes the window, so the next call opens it again.
    pub fn raw_evac_window(&mut self) -> Option<std::time::Instant> {
        if !self.heap.evac_seg || self.evac_min.is_none() {
            return None;
        }
        let wait = match self.heap.watch_age() {
            Some(age) => self.evac_window.checked_sub(age)?,
            None if self.heap.watch_begin() => self.evac_window,
            None => return None,
        };
        Some(std::time::Instant::now() + wait)
    }

    pub fn new(shared: Arc<SharedAtoms>) -> Realm {
        let mut heap = Heap::default();
        // Cold blocks (`heap.rs`) are off until a policy uses them; `BARE_COLD=1` turns the mechanism on.
        if std::env::var_os("BARE_COLD").is_some_and(|v| v == "1") || seg().cold {
            heap.enable_cold();
        }
        heap.evac_seg = seg().evac;
        let mut shapes = Shapes::default();
        // The names that `typeof` gives are shared atoms, as the string literals of the code are (`LoadAtom` loads the shared atom), so a
        // comparison with a literal is a pointer test whatever the order of compile and `Realm::new`.
        let tnames = TYPEOF.map(|s| shared.intern(Chars::One(s.as_bytes())).expect("memory"));
        let mut atoms = Atoms::new(shared);
        let mut atom = |s: &str| atoms.intern(&mut heap, Chars::One(s.as_bytes())).expect("memory");
        let (k_code, k_ctx, k_prototype, k_length, k_name, k_message) = (atom("\0code"), atom("\0ctx"), atom("prototype"), atom("length"), atom("name"), atom("message"));
        let (k_home, k_fields, k_link, k_constructor, k_raw) = (atom("\0home"), atom("\0fields"), atom("\0link"), atom("constructor"), atom("raw"));
        let (k_value_of, k_to_string, k_prim) = (atom("valueOf"), atom("toString"), atom("\0prim"));
        let (k_then, k_pstate, k_presult) = (atom("then"), atom("\0pstate"), atom("\0presult"));
        let hidden = ["\0native", "\0n1", "\0n2", "\0n3"].map(&mut atom);
        let (k_value, k_done) = (atom("value"), atom("done"));
        let gkeys = ["\0gstate", "\0gframe", "\0gsent", "\0gmode", "\0gpromise", "\0gentry"].map(&mut atom);
        let empty = atom("");
        let RealmBootstrap { state, pr, mut consts, pins } = RealmState::allocate(&mut heap, &mut shapes, RealmBootstrapKeys {
            k_code, k_ctx, k_home, k_fields, k_link, k_prim, k_then, k_pstate, k_presult, hidden, k_value, k_done, gkeys, empty,
        });
        shapes.watch(state.global.cell().as_ptr() as usize);
        let wk = crate::bi_symbol::well_known(&mut heap);
        consts.extend([k_prim, k_code, k_ctx, k_prototype, k_length, k_name, k_message, k_home, k_fields, k_link, k_constructor, k_raw, k_value_of, k_to_string].iter().map(|s| s.value()));
        consts.extend(tnames.iter().map(|s| s.value()));
        consts.extend(wk.iter().map(|s| s.key_value()));
        let epoch = shapes.epoch();
        let mut rt = Realm {
            realms: None,
            shared_memory: None,
            heap,
            shapes,
            atoms,
            state,
            k_constructor,
            k_raw,
            private_n: 0,
            k_prototype,
            k_prim,
            k_length,
            k_name,
            k_message,
            k_value_of,
            k_to_string,
            pr,
            md: Default::default(),
            wk,
            unscopables: None,
            concat_spreadable: None,
            registry: None,
            proxy_natives: None,
            proxy_depth: 0,
            natives: Vec::new(),
            fn_info: Vec::new(),
            bound_id: 0,
            callee: Value::UNDEFINED,
            nt: Value::UNDEFINED,
            tail: None,
            tail_args: Vec::new(),
            depth: 0,
            rng: 0,
            tnames,
            consts,
            nothing: 0,
            plans: Default::default(),
            list_len: None,
            tags: Vec::new(),
            pins,
            cur: (0, 0, 0),
            es: Default::default(),
            prog: Rc::default(),
            dctor: [0, 0],
            fuel: u64::MAX,
            pool: Vec::new(),
            mega: Vec::new(),
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            jit: Realm::jit_from_env(),
            nest: 0,
            grown: 0,
            api: Default::default(),
            lazy: None,
            reuse: Vec::new(),
            dynamic_fns: HashMap::new(),
            value_strs: None,
            epoch,
            collections: 0,
            cold_tick: None,
            backs_logged: 0,
            cold_seg: seg().cold,
            evac_window: seg().window,
            mem_logged: None,
            last_gc: Default::default(),
            evac_min: std::env::var_os("BARE_EVAC").is_none_or(|v| v != "0").then(|| {
                std::env::var("BARE_EVAC_MIN_KIB").ok().and_then(|v| v.parse::<usize>().ok()).map_or(EVAC_MIN, |k| k << 10)
            }),
            evac_idle: std::time::Duration::from_secs(30),
            evac_quiet: std::time::Duration::from_millis(std::env::var("BARE_EVAC_QUIET_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(250)),
            last_evac: Default::default(),
            rx: None,
            coll: None,
            intl: None,
        };
        rt.install_builtins();
        rt
    }

    /// Does an op that allocates have to collect first? See the module comment.
    #[inline(always)]
    pub fn due(&self) -> bool {
        self.heap.task_due()
    }

    /// Collect with the frames of the stack as roots. `walk_frames` marks them (see `interp.rs`); the realm adds its own.
    pub fn collect(&mut self, fbs: &mut [Option<Box<Feedback>>], walk_frames: impl FnOnce(&mut Marker)) {
        // A nested call holds the collector (`Realm::call_function`), so no machine is in use now: the idle ones keep their feedback.
        debug_assert!(self.nest == 0, "a collection inside a nested call");
        let Realm { heap, shapes, atoms, consts, pins, state, pool, pr, api, rx, intl, realms, shared_memory, .. } = self;
        let (shared_blocks, async_waits) = shared_memory.as_deref_mut()
            .map_or((None, None), |shared| (Some(&mut shared.blocks), shared.waits.as_ref()));
        let mut walk_frames = Some(walk_frames);
        let stats = {
            // The promise state is marked in the walk; its weak list is cleared after the marking.
            struct Rr<'a, F: FnMut(&mut Marker)>(F, &'a mut crate::promise::Promises, &'a mut crate::api::ApiState,
                &'a mut Option<Box<crate::bi_intl::State>>, &'a mut Option<Box<realms::Realms>>, Option<&'a mut crate::shared_memory::SharedBlocks>);
            impl<F: FnMut(&mut Marker)> crate::gc::Roots for Rr<'_, F> {
                fn walk(&mut self, m: &mut Marker) {
                    (self.0)(m);
                    m.src = crate::heap::PIN_PROMISE;
                    self.1.walk(m);
                    self.2.mark(m);
                    if let Some(realms) = self.4 { realms.mark(m); }
                }
                fn owners(&mut self, live: &crate::gc::Live, round: u32, out: &mut Vec<Value>) -> usize {
                    self.2.trace_owners(live, round, out)
                }
                fn weak(&mut self, live: &crate::gc::Live) {
                    // SAFETY: the list holds cells of this heap that the last collection did not free: a dead one is dropped here.
                    self.1.weak_list().retain(|v| unsafe { live.value(*v) });
                    live.set_src(crate::heap::PIN_OWNER);
                    self.2.prune_owners(live);
                    live.set_src(crate::heap::PIN_WEAK_HOLDER);
                    if let Some(blocks) = &mut self.5 {
                        // SAFETY: the entries refer to wrapper objects from this heap.
                        blocks.retain(|_, (object, _)| unsafe { live.value(*object) });
                    }
                    if let Some(realms) = self.4 { realms.prune(live); }
                    if let Some(intl) = self.3 {
                        // SAFETY: each key is an object in this heap and is removed before it can be freed.
                        intl.retain_live(|v| unsafe { live.value(v) });
                    }
                }
            }
            let roots = |m: &mut Marker| {
                consts.iter().for_each(|v| m.value(*v));
                state.mark_roots(m);
                if let Some(waits) = async_waits { waits.mark(m); }
                pins.iter().for_each(|s| m.shape(*s));
                if let Some(rx) = rx {
                    rx.mark(m);
                }
                fbs.iter().flatten().for_each(|f| f.walk(m));
                pool.iter().flat_map(|p| p.fbs.iter().flatten()).for_each(|f| f.walk(m));
                if let Some(w) = walk_frames.take() {
                    w(m);
                }
            };
            pr.collected();
            collect(heap, shapes, atoms, &mut Rr(roots, pr, api, intl, realms, shared_blocks))
        };
        self.last_gc = stats;
        self.collections += 1;
        // A collection takes back the spilled blocks that a touch read back (`Heap::start_mark`): log each change, with the time, so
        // that a run can tell the fault-backs of the idle time from those of later steps.
        // With the log on, at most every 20 s: the bytes of this heap, to tell what stays resident at idle.
        if std::env::var_os("BARE_EVAC_LOG").is_some() && self.mem_logged.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(20)) {
            self.mem_logged = Some(std::time::Instant::now());
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let c = self.heap.cold_stats();
            let mib = |b: usize| b as f64 / 1048576.0;
            eprintln!(
                "vexmem: t_ms={t} heap={:p} live_mib={:.1} mapped_mib={:.1} large_mib={:.1} cold_blocks={} armed_blocks={} cold_block_mib={:.1} summary_mib={:.1}",
                &self.heap, mib(self.last_gc.live_bytes), mib(self.heap.mapped_bytes()), mib(self.heap.large_bytes()), c.cold, c.armed,
                mib(c.cold * crate::heap::BLOCK), mib(c.summary_bytes)
            );
        }
        let (spilled, backs) = self.heap.cold_fault_backs();
        if spilled != 0 && backs != self.backs_logged && (std::env::var_os("BARE_EVAC_LOG").is_some() || std::env::var_os("BARE_COLD_LOG").is_some()) {
            self.backs_logged = backs;
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            let (_, restores) = bare_os::cold::counts();
            eprintln!("coldback: t_ms={t} heap={:p} spilled_total={spilled} fault_backs={backs} restores_all={restores} restore_ms_all={:.1}", &self.heap, bare_os::cold::restore_nanos() as f64 / 1e6);
        }
        if self.heap.pinning {
            // The idle collection: the page is quiet, so the shapes give back their spare memory too.
            self.shapes.shrink();
            self.evacuate(fbs);
            self.spill_cold();
        }
        // The free pages of sparse blocks go back to the OS (`heap.rs`); `BARE_HEAP_RELEASE=0` turns it off.
        static RELEASE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("BARE_HEAP_RELEASE").is_none_or(|v| v != "0"));
        if *RELEASE {
            self.heap.release_free_pages();
        }
        // Cold blocks (`heap.rs`), when `BARE_COLD=1` turned them on: at most one policy step per 30 s, at most 64 MiB armed per step.
        if self.heap.cold_on() && !seg().cold && self.cold_tick.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(30)) {
            self.cold_tick = Some(std::time::Instant::now());
            let (evicted, armed) = self.heap.cold_tick(&self.shapes, 64 << 20);
            if std::env::var_os("BARE_COLD_LOG").is_some() {
                let (s, (touches, restores)) = (self.heap.cold_stats(), bare_os::cold::counts());
                let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                eprintln!("cold: t={t} evicted={evicted} armed={armed} now_armed={} now_cold={} summary_bytes={} touches={touches} restores={restores}", s.armed, s.cold, s.summary_bytes);
            }
        }
        // The pages of mapped source texts go back too (`source_map.rs`).
        crate::source_map::give_back_due();
        // A holder may be gone: every prototype entry is stale from now on (the module comment).
        self.shapes.bump_proto_epoch();
        self.mega = Vec::new();
        fbs.iter_mut().flatten().for_each(|f| f.collected());
        self.pool.iter_mut().flat_map(|p| p.fbs.iter_mut().flatten()).for_each(|f| f.collected());
        if self.shapes.epoch() != self.epoch {
            self.epoch = self.shapes.epoch();
            self.ltab.array_iter_spot = None;
            fbs.iter_mut().flatten().for_each(|f| f.clear());
            self.pool.iter_mut().flat_map(|p| p.fbs.iter_mut().flatten()).for_each(|f| f.clear());
        }
    }

    /// The step of [`Realm::collect`] after the marking of a collection with `Heap::pinning` set: move the cells of the sparse blocks
    /// (`Heap::evacuate`), rewrite each place outside the heap that names a moved cell (`Realm::fix_roots`), and fix the hash chains of
    /// `Map` and `Set`. The inline caches stay: they hold shape ids, and a prototype entry dies at each collection (the module comment).
    /// The global caches hold the address of a slot of the global object: they refill when that object or its slot record moved.
    fn evacuate(&mut self, fbs: &mut [Option<Box<Feedback>>]) {
        let t0 = std::time::Instant::now();
        static LOG: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("BARE_EVAC_LOG").is_some());
        let mut colls = Vec::new();
        self.heap.pin_log = *LOG;
        let (s, moving) = self.heap.evacuate(&self.shapes, self.evac_min.unwrap_or(0), &mut colls);
        if let Some(mv) = moving {
            self.fix_roots(fbs, &mv);
            for p in colls {
                // SAFETY: `Heap::evacuate` gives live `Map` and `Set` objects; a live cell starts with its header.
                let h = unsafe { p.cast::<crate::cell::CellHeader>().read() };
                let o = Realm::obj(Value::pointer(crate::value::Kind::Object, p)).expect("an object");
                // SAFETY: the keys of a live table are live cells.
                self.coll_rechain(o, (h.flags() & crate::object::F_KIND) >> crate::object::KIND_SHIFT, |c| unsafe { crate::heap::moved(c) });
            }
            // A global cache holds the address of a slot: of the inline slots of the global object, of its slot record, or of the context
            // of a global lexical binding.
            let g = self.state.global;
            // SAFETY: a live cell starts with its header.
            let n = self.shapes.of(unsafe { g.cell().cast::<crate::cell::CellHeader>().read() }).slots;
            // SAFETY: the global object and its slot record are live cells; `moved` reads the header of their block.
            let moved = |a: *mut Value| unsafe { crate::heap::moved(std::ptr::NonNull::new(a.cast::<u8>()).expect("a slot")) };
            if unsafe { crate::heap::moved(g.cell()) } || !self.lex.is_empty() || (n > 0 && (moved(g.slot_addr(&self.shapes, 0)) || moved(g.slot_addr(&self.shapes, n - 1)))) {
                self.shapes.watch(g.cell().as_ptr() as usize);
                self.shapes.changed(g.cell().as_ptr() as usize);
            }
            self.heap.evac_done(mv);
        }
        self.last_evac = s;
        if *LOG {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
            eprintln!(
                "evac: t={t} heap={:p} us={} live_kib={} sparse={}/{}KiB pinned={}/{}KiB moved={}/{}KiB cells={} moved_kib={} new={} fixed={}/{}KiB fixed_live_kib={}",
                &self.heap,
                t0.elapsed().as_micros(),
                self.heap.marked_bytes() >> 10,
                s.sparse,
                s.sparse_bytes >> 10,
                s.pinned,
                s.pinned_bytes >> 10,
                s.moved_blocks,
                s.freed_bytes >> 10,
                s.moved_cells,
                s.moved_bytes >> 10,
                s.new_blocks,
                s.fixed,
                s.fixed_bytes >> 10,
                s.fixed_live >> 10
            );
            let mut agg: Vec<(u16, usize)> = Vec::new();
            for &(m, b) in &self.heap.pin_masks {
                match agg.iter_mut().find(|e| e.0 == m) {
                    Some(e) => e.1 += b,
                    None => agg.push((m, b)),
                }
            }
            let masks: Vec<String> = agg.iter().map(|(m, b)| format!("{m:x}:{}", b >> 10)).collect();
            eprintln!("evacsrc: heap={:p} moved={} src_kib={:?} masks={}", &self.heap, s.moved_blocks, s.pin_src.map(|b| b >> 10), masks.join(","));
            if seg().evac {
                eprintln!(
                    "evacseg: heap={:p} hot_mib={:.1} cold_mib={:.1} cold_blocks={} watch_faults={}",
                    &self.heap,
                    s.hot_bytes as f64 / 1048576.0,
                    s.cold_bytes as f64 / 1048576.0,
                    s.cold_blocks,
                    bare_os::cold::watch_faults()
                );
            }
        }
    }

    /// After an idle evacuation, when `BARE_COLD_SEG=1`: write the cold blocks to the spill file (`Heap::spill_cold_dest`).
    /// `BARE_EVAC_LOG=1` or `BARE_COLD_LOG=1` prints one line: `hot_mib` and `cold_mib` are the cells that this evacuation packed
    /// into hot and cold blocks, `spilled_blocks` the cold blocks written now, `spilled_total` and `fault_backs` the blocks that this
    /// heap wrote so far and that a touch read back (counted at each collection).
    fn spill_cold(&mut self) {
        if !self.cold_seg || !self.heap.cold_on() {
            return;
        }
        let (st, sp) = (self.last_evac, self.heap.spill_cold_dest(&self.shapes));
        if std::env::var_os("BARE_EVAC_LOG").is_some() || std::env::var_os("BARE_COLD_LOG").is_some() {
            let (total, backs) = self.heap.cold_fault_backs();
            eprintln!(
                "coldseg: heap={:p} hot_mib={:.1} cold_mib={:.1} cold_blocks={} spilled_blocks={} spilled_mib={:.1} refused={} in_place_dense={} in_place_other={} in_place_mib={:.1} in_place_refused={} large_mib={:.1} spilled_total={total} fault_backs={backs}",
                &self.heap,
                st.hot_bytes as f64 / 1048576.0,
                st.cold_bytes as f64 / 1048576.0,
                st.cold_blocks,
                sp.blocks,
                sp.bytes as f64 / 1048576.0,
                sp.refused,
                sp.dense,
                sp.kept,
                sp.in_place_bytes as f64 / 1048576.0,
                sp.in_place_refused,
                sp.large_bytes as f64 / 1048576.0
            );
            self.backs_logged = backs;
        }
    }

    /// Rewrite each place outside the heap that names a cell that the running evacuation moved: the roots of [`Realm::collect`] that
    /// the marker does not pin (`heap::PIN_KEEP`), and the Rust fields of the realm that name the same cells. The scratch fields of a
    /// call (`callee`, `nt`, `tail`, `tail_args`) and the stacks of idle machines are not roots: they may name dead cells, so they are
    /// left alone, and no code reads them before it writes them.
    fn fix_roots(&mut self, fbs: &mut [Option<Box<Feedback>>], m: &crate::heap::Moving) {
        use crate::heap::Fix;
        self.consts.fix(m);
        self.state.fix(m);
        [&mut self.k_constructor, &mut self.k_raw, &mut self.k_prototype, &mut self.k_prim, &mut self.k_length, &mut self.k_name, &mut self.k_message, &mut self.k_value_of, &mut self.k_to_string]
            .into_iter()
            .for_each(|s| s.fix(m));
        self.unscopables.fix(m);
        self.concat_spreadable.fix(m);
        self.wk.fix(m);
        self.tnames.fix(m);
        self.fn_info.iter_mut().for_each(|f| f.0.fix(m));
        self.registry.fix(m);
        self.pr.fix(m);
        self.md.fix(m);
        self.es.fix(m);
        self.api.fix(m);
        if let Some(rx) = &mut self.rx {
            rx.fix(m);
        }
        if let Some(c) = &mut self.coll {
            c.fix(m);
        }
        if let Some(i) = &mut self.intl {
            i.fix(m);
        }
        if let Some(r) = &mut self.realms {
            r.fix(m);
        }
        if let Some(sm) = &mut self.shared_memory {
            sm.fix(m);
        }
        fbs.iter_mut().flatten().for_each(|f| f.fix(m));
        self.pool.iter_mut().flat_map(|p| p.fbs.iter_mut().flatten()).for_each(|f| f.fix(m));
    }

    // ---- values to cells ----

    /// The object of a value. The interpreter's invariant is that every pointer in a register, a context or an object is a live cell of
    /// this heap: the collector marks them all, and a stale pointer is a bug of the roots (`roots.rs`, rules).
    #[inline]
    pub fn obj(v: Value) -> Option<Obj> {
        // SAFETY: by the invariant above.
        unsafe { Obj::from_value(v) }
    }

    #[inline]
    pub fn str_of(v: Value) -> Option<Str> {
        // SAFETY: by the invariant above.
        unsafe { Str::from_value(v) }
    }

    /// The program blob of a value, if it is one (`regexp_rt.rs`).
    #[inline]
    pub(crate) fn blob_of(v: Value) -> Option<crate::blob::Blob> {
        // SAFETY: by the invariant of `Realm::obj`.
        unsafe { crate::blob::Blob::from_value(v) }
    }

    #[inline]
    pub(crate) fn big_of(v: Value) -> Option<crate::blob::Blob> {
        // SAFETY: by the invariant of `Realm::obj`.
        unsafe { crate::blob::Blob::from_bigint(v) }
    }

    /// The symbol of a value of kind `Symbol`.
    #[inline]
    pub fn sym_of(v: Value) -> Option<Str> {
        // SAFETY: by the invariant above.
        unsafe { Str::from_symbol(v) }
    }

    #[inline]
    pub fn ctx(v: Value) -> Option<Ctx> {
        // SAFETY: by the invariant above.
        unsafe { Ctx::from_value(v) }
    }

    // ---- errors ----

    pub fn error(&mut self, kind: ErrKind, msg: &str) -> Value {
        let m = Str::from_str(&mut self.heap, msg).expect("memory");
        self.make_error(self.error_protos[kind as usize], Some(m.value()))
    }

    pub fn type_error<T>(&mut self, msg: &str) -> R<T> {
        Err(self.error(ErrKind::Type, msg))
    }

    /// The text of an error value, for tests and for the host: `Name: message`.
    pub fn error_text(&self, v: Value) -> String {
        let Some(o) = Realm::obj(v) else { return format!("{v:?}") };
        let s = |k| match self.lookup_ro(o, k) {
            Some(Slot::Data(x)) => Realm::str_of(x).map(|s| self.text(s)).unwrap_or_default(),
            _ => String::new(),
        };
        format!("{}: {}", s(self.k_name), s(self.k_message))
    }

    /// Is `v` an object that has `Error.prototype` in its chain?
    pub fn is_error(&self, v: Value) -> bool {
        // The prototype objects of the errors are ordinary objects.
        Realm::obj(v).is_some_and(|o| self.has_error_proto(o) && !self.error_protos.contains(&o))
    }

    /// Is `Error.prototype` in the chain above `o`?
    pub(crate) fn has_error_proto(&self, mut o: Obj) -> bool {
        while let Some(p) = self.proto_of(o) {
            if p == self.error_proto {
                return true;
            }
            o = p;
        }
        false
    }

    // ---- strings ----

    pub fn intern(&mut self, s: &str) -> Str {
        if s.is_ascii() {
            self.atoms.intern(&mut self.heap, Chars::One(s.as_bytes())).expect("memory")
        } else {
            let u: Vec<u16> = s.encode_utf16().collect();
            self.atoms.intern(&mut self.heap, Chars::Two(&u)).expect("memory")
        }
    }

    pub fn string(&mut self, s: &str) -> Value {
        Str::from_str(&mut self.heap, s).expect("memory").value()
    }

    /// The text of a string. A rope is read in place.
    pub fn text(&self, s: Str) -> String {
        match s.resolve().chars() {
            Some(Chars::One(b)) => bare_js_api::latin1_text(b),
            Some(Chars::Two(u)) => bare_js_api::utf16_text(u).unwrap_or_else(|| String::from_utf16_lossy(u)),
            // A rope that is not flattened: read its leaves left to right. The heap does not change.
            None => {
                let mut units: Vec<u16> = Vec::with_capacity(s.len());
                let mut stack = vec![s];
                while let Some(n) = stack.pop() {
                    let n = n.resolve();
                    match n.chars() {
                        Some(c) => units.extend(c.units()),
                        None => {
                            let [l, r] = n.children();
                            stack.extend(r);
                            stack.extend(l);
                        }
                    }
                }
                String::from_utf16_lossy(&units)
            }
        }
    }

    pub(crate) fn flat(&mut self, s: Str) -> Str {
        s.flatten(&mut self.heap).expect("memory")
    }

    pub fn typeof_name(&self, v: Value) -> Value {
        let i = match v.as_pointer() {
            _ if v.is_undefined() => 0,
            _ if v.is_null() => 1,
            _ if v.as_bool().is_some() => 2,
            _ if v.is_number() => 3,
            Some((Kind::String, _)) => 4,
            Some((Kind::Symbol, _)) => 6,
            Some((Kind::BigInt, _)) => 7,
            Some((Kind::Object, _)) => Realm::obj(v).map_or(1, |o| if o.is_callable() { 5 } else { 1 }),
            None => 0,
        };
        self.tnames[i].value()
    }

    // ---- conversions ----

    pub fn truthy(v: Value) -> bool {
        if let Some(b) = v.as_bool() {
            b
        } else if let Some(i) = v.as_int() {
            i != 0
        } else if let Some(f) = v.as_f64() {
            f != 0.0 && !f.is_nan()
        } else if v.is_undefined() || v.is_null() {
            false
        } else if let Some(s) = Realm::str_of(v) {
            !s.is_empty()
        } else if let Some(b) = Realm::big_of(v) {
            !b.bigint().is_zero()
        } else {
            true
        }
    }

    /// `ToNumber`.
    pub fn to_number(&mut self, v: Value) -> R<f64> {
        if let Some(f) = v.as_f64() {
            return Ok(f);
        }
        if v.is_undefined() {
            return Ok(f64::NAN);
        }
        if v.is_null() {
            return Ok(0.0);
        }
        if let Some(b) = v.as_bool() {
            return Ok(b as u8 as f64);
        }
        if let Some(s) = Realm::str_of(v) {
            let s = self.flat(s);
            return Ok(crate::bi_number::string_to_number(&self.text(s)));
        }
        if Realm::obj(v).is_some() {
            let p = self.to_primitive(v, Hint::Number)?;
            return self.to_number(p);
        }
        let what = if Realm::sym_of(v).is_some() { "a Symbol value" } else if v.is_bigint() { "a BigInt value" } else { "a value" };
        self.type_error(&format!("cannot convert {what} to a number"))
    }

    pub fn to_int32(f: f64) -> i32 {
        // Below 2^63 the cast is exact, and its low bits are the answer (NaN gives 0). It gives the first or the last `i64` for the others.
        let i = f as i64;
        if i > i64::MIN && i < i64::MAX {
            i as i32
        } else {
            std::hint::cold_path();
            if f.is_finite() { (f % 4294967296.0) as i64 as i32 } else { 0 }
        }
    }

    /// A number as a value: an integer when it is one (and not -0).
    #[inline]
    pub fn num(f: f64) -> Value {
        let i = f as i32;
        if i as f64 == f && (i != 0 || f.is_sign_positive()) { Value::int(i) } else { Value::number(f) }
    }

    pub fn num_to_string(f: f64) -> String {
        if f.is_nan() {
            "NaN".into()
        } else if f.is_infinite() {
            if f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
        } else if f == 0.0 {
            "0".into()
        } else if (1e-6..1e21).contains(&f.abs()) {
            format!("{f}")
        } else {
            // The exponent form of Number::toString: the shortest digits, `n` is the place of the decimal point.
            let e = format!("{:e}", f.abs());
            let (m, x) = e.split_once('e').unwrap_or((&e, "0"));
            let digits: String = m.chars().filter(|c| *c != '.').collect();
            let n: i32 = x.parse::<i32>().unwrap_or(0) + 1;
            let (sign, ex) = (if f < 0.0 { "-" } else { "" }, n - 1);
            let es = format!("e{}{}", if ex < 0 { '-' } else { '+' }, ex.abs());
            if digits.len() == 1 { format!("{sign}{digits}{es}") } else { format!("{sign}{}.{}{es}", &digits[..1], &digits[1..]) }
        }
    }

    /// `ToString`.
    pub fn to_str(&mut self, v: Value) -> R<Str> {
        if let Some(s) = Realm::str_of(v) {
            return Ok(s);
        }
        let t = if let Some(i) = v.as_int() {
            i.to_string()
        } else if let Some(f) = v.as_f64() {
            Realm::num_to_string(f)
        } else if v.is_undefined() {
            "undefined".into()
        } else if v.is_null() {
            "null".into()
        } else if let Some(b) = v.as_bool() {
            b.to_string()
        } else if Realm::obj(v).is_some() {
            let p = self.to_primitive(v, Hint::String)?;
            return self.to_str(p);
        } else if let Some(b) = Realm::big_of(v) {
            self.bigint_text(b, 10)?
        } else {
            let what = if Realm::sym_of(v).is_some() { "a Symbol value" } else { "a value" };
            return self.type_error(&format!("cannot convert {what} to a string"));
        };
        Ok(Str::from_str(&mut self.heap, &t).expect("memory"))
    }

    /// The property key of a value (`ToPropertyKey`).
    pub fn key_of(&mut self, v: Value) -> R<Key> {
        if let Some(i) = v.as_int().filter(|i| *i >= 0) {
            return Ok(Key::Idx(i as u32));
        }
        if let Some(f) = v.as_f64()
            && f >= 0.0
            && f < u32::MAX as f64
            && f.fract() == 0.0
        {
            return Ok(Key::Idx(f as u32));
        }
        let v = if Realm::obj(v).is_some() { self.to_primitive(v, Hint::String)? } else { v };
        if let Some(sym) = Realm::sym_of(v) {
            return Ok(Key::Name(sym));
        }
        let s = self.to_str(v)?;
        let s = self.flat(s);
        if let Some(Chars::One(b)) = s.chars()
            && !b.is_empty()
            && b.len() <= 10
            && b.iter().all(u8::is_ascii_digit)
            && (b[0] != b'0' || b.len() == 1)
            && let Ok(n) = std::str::from_utf8(b).unwrap_or("x").parse::<u32>()
            && n != u32::MAX
        {
            return Ok(Key::Idx(n));
        }
        Ok(Key::Name(self.atoms.atomize(&mut self.heap, s).expect("memory")))
    }

    /// The atom of the decimal text of an index (an integer key of a plain object).
    pub(crate) fn idx_atom(&mut self, i: u32) -> Str {
        self.atoms.intern_index(&mut self.heap, i).expect("memory")
    }

    /// Look up an index name without creating an atom for a missing property.
    pub(crate) fn find_idx_atom(&self, i: u32) -> Option<Str> {
        self.atoms.peek_index(i)
    }

    /// The existing decimal atom for an index, if this shape can have an index name.
    pub(crate) fn find_index_name(&self, o: Obj, index: u32) -> Option<Str> {
        if index != u32::MAX && !self.shapes.may_have_indexed_name(o.shape(&self.shapes)) {
            return None;
        }
        self.find_idx_atom(index)
    }

    // ---- operators ----

    /// Addition for a computed member key. Intern short Latin-1 results before making a value string.
    pub(crate) fn add_key_slow(&mut self, x: Value, y: Value) -> R<Value> {
        let atom = if let (Some(i), Some(s)) = (y.as_int(), Self::str_of(x)) {
            self.atoms.intern_int_concat(&mut self.heap, s, i, false)
        } else if let (Some(i), Some(s)) = (x.as_int(), Self::str_of(y)) {
            self.atoms.intern_int_concat(&mut self.heap, s, i, true)
        } else {
            None
        };
        match atom {
            Some(s) => Ok(s.expect("memory").value()),
            None => self.add_slow(x, y),
        }
    }

    /// `a + b` when the fast path (two numbers) did not apply.
    pub fn add_slow(&mut self, mut x: Value, mut y: Value) -> R<Value> {
        if Realm::obj(x).is_some() {
            x = self.to_primitive(x, Hint::Default)?;
        }
        if Realm::obj(y).is_some() {
            y = self.to_primitive(y, Hint::Default)?;
        }
        let (a, b) = (Realm::str_of(x), Realm::str_of(y));
        if let (Some(a), Some(b)) = (a, b) {
            return Ok(Str::concat(&mut self.heap, a, b).expect("memory").value());
        }
        if let Some(s) = a.or(b) {
            let int_first = a.is_none();
            let v = if int_first { x } else { y };
            if let Some(i) = v.as_int() {
                return Ok(Str::concat_int(&mut self.heap, s, i, int_first).expect("memory").value());
            }
            let t = self.to_str(v)?;
            let (a, b) = if int_first { (t, s) } else { (s, t) };
            return Ok(Str::concat(&mut self.heap, a, b).expect("memory").value());
        }
        if x.is_bigint() || y.is_bigint() {
            return self.bigint_binary(crate::bytecode::Op::Add, x, y);
        }
        let (a, b) = (self.to_number(x)?, self.to_number(y)?);
        Ok(Value::number(a + b))
    }

    /// The abstract relational comparison: `Some(ordering)` or `None` for a NaN.
    pub fn compare(&mut self, mut x: Value, mut y: Value) -> R<Option<std::cmp::Ordering>> {
        if Realm::obj(x).is_some() {
            x = self.to_primitive(x, Hint::Number)?;
        }
        if Realm::obj(y).is_some() {
            y = self.to_primitive(y, Hint::Number)?;
        }
        if let (Some(a), Some(b)) = (Realm::str_of(x), Realm::str_of(y)) {
            let (a, b) = (self.flat(a), self.flat(b));
            let (ca, cb) = (a.chars().expect("flat"), b.chars().expect("flat"));
            return Ok(Some(ca.order(&cb)));
        }
        if let Some(a) = Realm::big_of(x) {
            return self.bigint_order(a, y);
        }
        if let Some(b) = Realm::big_of(y) {
            return Ok(self.bigint_order(b, x)?.map(std::cmp::Ordering::reverse));
        }
        let (a, b) = (self.to_number(x)?, self.to_number(y)?);
        Ok(a.partial_cmp(&b))
    }

    pub fn strict_eq(&mut self, x: Value, y: Value) -> bool {
        if x == y {
            return x.as_f64().is_none_or(|f| !f.is_nan());
        }
        if let (Some(a), Some(b)) = (x.as_f64(), y.as_f64()) {
            return a == b;
        }
        match (Realm::str_of(x), Realm::str_of(y)) {
            (Some(a), Some(b)) => Str::equals(&mut self.heap, a, b).expect("memory"),
            _ => match (Realm::big_of(x), Realm::big_of(y)) {
                (Some(a), Some(b)) => crate::bigint::cmp(a.bigint(), b.bigint()).is_eq(),
                _ => false,
            },
        }
    }

    /// `==`.
    pub fn loose_eq(&mut self, mut x: Value, mut y: Value) -> R<bool> {
        // The usual cases first: two numbers, or two strings.
        if let (Some(a), Some(b)) = (x.as_f64(), y.as_f64()) {
            return Ok(a == b);
        }
        if Realm::str_of(x).is_some() && Realm::str_of(y).is_some() {
            return Ok(self.strict_eq(x, y));
        }
        let nullish = |v: Value| v.is_undefined() || v.is_null();
        if nullish(x) || nullish(y) {
            return Ok(nullish(x) && nullish(y));
        }
        let (ox, oy) = (Realm::obj(x).is_some(), Realm::obj(y).is_some());
        if ox && oy {
            return Ok(x == y);
        }
        if ox {
            x = self.to_primitive(x, Hint::Default)?;
        } else if oy {
            y = self.to_primitive(y, Hint::Default)?;
        }
        if let (Some(_), Some(_)) = (Realm::str_of(x), Realm::str_of(y)) {
            return Ok(self.strict_eq(x, y));
        }
        // A symbol is equal to itself only; it never converts to a number.
        if x.as_pointer().is_some_and(|p| p.0 == Kind::Symbol) || y.as_pointer().is_some_and(|p| p.0 == Kind::Symbol) {
            return Ok(x == y);
        }
        if let Some(a) = Realm::big_of(x) {
            return Ok(!nullish(y) && self.bigint_order(a, y)?.is_some_and(|ord| ord.is_eq()));
        }
        if let Some(b) = Realm::big_of(y) {
            return Ok(!nullish(x) && self.bigint_order(b, x)?.is_some_and(|ord| ord.is_eq()));
        }
        let (a, b) = (self.to_number(x)?, self.to_number(y)?);
        Ok(a == b)
    }

    // ---- properties ----

    /// The prototype of an object as an object.
    pub(crate) fn proto_of(&self, o: Obj) -> Option<Obj> {
        o.proto(&self.shapes).and_then(|p| Realm::obj(Value::pointer(Kind::Object, p)))
    }

    /// `o[key]` of a typed array or of a plain object with no getter on the way. The key is an integer, or an atom that is no index. None:
    /// the caller takes all the steps.
    #[inline(never)]
    pub(crate) fn quick_element(&mut self, o: Value, key: Value) -> R<Option<Value>> {
        let Some((mut o, i)) = element_of(o, key) else { return Ok(self.quick_name(o, key)) };
        if o.is_kind(crate::object::K_TYPED) && !o.has_flag(F_HOST) {
            if let Some(v) = self.typed_get_quick(o, i as usize) {
                return Ok(Some(v));
            }
            return Ok(Some(self.typed_get(o, i as usize)?.unwrap_or(Value::UNDEFINED)));
        }
        let mut name = None;
        while o.has_only_named() {
            if self.shapes.may_have_indexed_name(o.shape(&self.shapes))
                && let Some(k) = *name.get_or_insert_with(|| self.atoms.find_index(i))
                && let Some(e) = self.shapes.find(o.shape(&self.shapes), k)
            {
                return Ok((e.attrs() & A_ACC == 0).then(|| o.slot(&self.shapes, e.slot())));
            }
            let Some(p) = self.proto_of(o) else { return Ok(Some(Value::UNDEFINED)) };
            o = p;
        }
        Ok(None)
    }

    fn quick_name(&self, o: Value, key: Value) -> Option<Value> {
        let k = Realm::str_of(key).filter(|k| k.is_atom() && !matches!(k.chars(), Some(Chars::One([b'0'..=b'9', ..]))))?;
        let k = if k.is_shared() { self.atoms.adopt(k) } else { k };
        let mut o = Realm::obj(o)?;
        while o.has_only_named() && !o.has_flag(F_LAZYTAB) {
            if let Some(e) = self.shapes.find(o.shape(&self.shapes), k) {
                return (e.attrs() & A_ACC == 0).then(|| o.slot(&self.shapes, e.slot()));
            }
            match self.proto_of(o) {
                Some(p) => o = p,
                None => return Some(Value::UNDEFINED),
            }
        }
        None
    }

    /// `o[key] = v` that no script and no prototype can see: a new element of a plain array (a hole, or the next one), an element of a
    /// typed array, or a property that a plain object has. False: nothing changed, and the caller takes all the steps.
    #[inline(never)]
    pub(crate) fn add_element(&mut self, o: Value, key: Value, v: Value) -> R<bool> {
        let Some((o, i)) = element_of(o, key) else { return Ok(false) };
        if o.is_indexed() {
            return Ok(!o.has_flag(ODD_ELEMS)
                && o.proto(&self.shapes) == Some(self.array_proto.cell())
                && self.clean_array_push_prototypes()
                && (o.put_dense(i, v, true) || (i == o.len() && o.append_dense(&mut self.heap, v).is_some())));
        }
        if o.has_only_named() {
            if self.shapes.may_have_indexed_name(o.shape(&self.shapes))
                && let Some(k) = self.atoms.find_index(i)
                && let Some(e) = self.shapes.find(o.shape(&self.shapes), k)
                && e.attrs() & (A_ACC | A_W) == A_W
            {
                o.set_slot(&self.shapes, e.slot(), v);
                return Ok(true);
            }
            return Ok(false);
        }
        if !o.is_kind(crate::object::K_TYPED) || o.has_flag(F_HOST) {
            return Ok(false);
        }
        if self.typed_set_quick(o, i as usize, v) {
            return Ok(true);
        }
        let typed = !self.typed_immutable(o);
        if typed {
            self.typed_set(o, Some(i as usize), v)?;
        }
        Ok(typed)
    }

    pub(crate) fn clean_array_push_prototypes(&mut self) -> bool {
        // Dense element writes and host flags can change without a shape transition.
        if !self.array_proto.is_empty() || self.array_proto.has_flag(F_HOST | F_LAZYM) || self.object_proto.has_flag(F_HOST | F_LAZYM) {
            return false;
        }
        let (epoch, clean) = self.array_push_proof;
        if epoch == self.shapes.proto_epoch() { clean } else { self.refresh_array_push_proof() }
    }

    #[cold]
    fn refresh_array_push_proof(&mut self) -> bool {
        let a = self.array_proto;
        let o = self.object_proto;
        a.set_flag(F_PROTO);
        o.set_flag(F_PROTO);
        let clean = a.proto(&self.shapes) == Some(o.cell())
            && o.proto(&self.shapes).is_none()
            && !self.shapes.has_indexed_name(a.shape(&self.shapes))
            && !self.shapes.has_indexed_name(o.shape(&self.shapes));
        self.array_push_proof = (self.shapes.proto_epoch(), clean);
        clean
    }

    /// Is `o` an array with no own named property, and are `constructor` and `Symbol.species` still those of the start? Then the array
    /// methods make a plain array, and the two reads call no script.
    pub(crate) fn has_stock_species(&self, o: Obj) -> bool {
        o.shape(&self.shapes) == self.s_array
            && !o.has_flag(F_HOST | F_LAZYM)
            && matches!(self.slot_at(self.array_proto, self.k_constructor), Some(Slot::Data(c)) if c == self.array_ctor)
            && Realm::obj(self.array_ctor).and_then(|c| self.slot_at(c, self.wk[crate::bi_symbol::SPECIES])).is_some_and(|s| matches!(s, Slot::Acc(get, _) if get == self.array_species))
    }

    /// What `o` itself holds for `key`.
    fn slot_at(&self, o: Obj, key: Str) -> Option<Slot> {
        let e = self.shapes.find(o.shape(&self.shapes), key)?;
        Some(if e.attrs() & A_ACC != 0 {
            Slot::Acc(o.slot(&self.shapes, e.slot()), o.slot(&self.shapes, e.slot() + 1))
        } else {
            Slot::Data(o.slot(&self.shapes, e.slot()))
        })
    }

    /// Look up `key` along the prototype chain: what the first object that has it holds. A name that a lazy table (`lazy.rs`) has and
    /// that is not made yet is made on the way.
    pub fn lookup_g(&mut self, mut o: Obj, key: Str) -> Option<Slot> {
        loop {
            if o.is_kind(K_PROXY) {
                return Some(Slot::Proxy(o));
            }
            if o.is_kind(crate::object::K_TYPED)
                && let Some(i) = crate::bi_typed::numeric_key(Key::Name(key))
            {
                return i.filter(|&i| i < self.typed_len(o)).map(|i| Slot::Typed(o, i));
            }
            self.lazy_prep(o, key);
            if let Some(s) = self.slot_at(o, key) {
                return Some(s);
            }
            o = self.proto_of(o)?;
        }
    }

    /// An index can be a named property, an array element, or a character of a String wrapper.
    #[cold]
    fn lookup_index_g(&mut self, mut o: Obj, index: u32) -> Option<Slot> {
        let key = self.atoms.find_index(index);
        loop {
            if o.is_kind(K_PROXY) {
                return Some(Slot::Proxy(o));
            }
            if o.is_kind(crate::object::K_TYPED) {
                let i = index as usize;
                return (i < self.typed_len(o)).then_some(Slot::Typed(o, i));
            }
            if let Some(s) = key.and_then(|k| self.slot_at(o, k)) {
                return Some(s);
            }
            o = self.proto_of(o)?;
            if let Some(v) = if o.is_indexed() {
                o.get_element(index)
            } else if let Some(s) = self.string_wrapper(o) {
                self.string_own(s, Key::Idx(index))
            } else {
                None
            } {
                return Some(Slot::Data(v));
            }
        }
    }

    /// An array or String wrapper can supply a length outside its shape.
    #[cold]
    fn lookup_length_g(&mut self, mut o: Obj) -> Option<Slot> {
        loop {
            if o.is_kind(K_PROXY) {
                return Some(Slot::Proxy(o));
            }
            match self.get_own(o, Key::Name(self.k_length)) {
                Some(crate::bi_object::Own::Data(v, _)) => return Some(Slot::Data(v)),
                Some(crate::bi_object::Own::Acc(g, s, _)) => return Some(Slot::Acc(g, s)),
                None => o = self.proto_of(o)?,
            }
        }
    }

    /// [`Realm::lookup_g`] for a name that no lazy table has (`name`, `message`), where the realm is not mutable.
    fn lookup_ro(&self, mut o: Obj, key: Str) -> Option<Slot> {
        loop {
            if let Some(s) = self.slot_at(o, key) {
                return Some(s);
            }
            o = self.proto_of(o)?;
        }
    }

    /// The value of an own or inherited data property. An accessor throws: use [`Realm::get_prop_g`] where the interpreter can call.
    pub(crate) fn lookup(&mut self, o: Obj, key: Str) -> R<Option<Value>> {
        self.fn_props(o);
        match self.lookup_g(o, key) {
            Some(Slot::Data(v)) => Ok(Some(v)),
            Some(Slot::Typed(o, i)) => self.typed_get(o, i),
            Some(Slot::Acc(..)) => self.type_error("accessors are not supported here (the host needs a call)"),
            Some(Slot::Proxy(proxy)) => self.proxy_get(proxy, Key::Name(key), o.value()).map(Some),
            None if key == self.k_prototype && self.needs_prototype(o) => self.make_prototype(o).map(Some),
            None => Ok(None),
        }
    }

    pub(crate) fn got(&mut self, s: Option<Slot>, key: Key, receiver: Value) -> R<Got> {
        Ok(match s {
            Some(Slot::Data(v)) => Got::Val(v),
            Some(Slot::Typed(o, i)) => Got::Val(self.typed_get(o, i)?.unwrap_or(Value::UNDEFINED)),
            Some(Slot::Acc(g, _)) if !g.is_undefined() => Got::Get(g),
            Some(Slot::Proxy(proxy)) => Got::Val(self.proxy_get(proxy, key, receiver)?),
            _ => Got::Val(Value::UNDEFINED),
        })
    }

    fn get_named_g(&mut self, o: Obj, key: Str, receiver: Value) -> R<Got> {
        let slot = self.lookup_g(o, key);
        self.got(slot, Key::Name(key), receiver)
    }

    pub(crate) fn setter(s: Value) -> Put {
        if s.is_undefined() { Put::Fail } else { Put::Set(s) }
    }

    fn undefined_read<T>(&mut self, recv: Value, name: &str) -> R<T> {
        let what = if recv.is_null() { "null" } else { "undefined" };
        self.type_error(&format!("Cannot read properties of {what} (reading '{name}')"))
    }

    /// `recv[key]`; an accessor with a getter gives [`Got::Get`].
    pub fn get_prop_g(&mut self, recv: Value, key: Key) -> R<Got> {
        if let Some(o) = Realm::obj(recv) {
            if o.is_kind(K_PROXY) {
                return self.proxy_get(o, key, recv).map(Got::Val);
            }
            if let Some(s) = self.string_wrapper(o)
                && let Some(v) = self.string_own(s, key)
            {
                return Ok(Got::Val(v));
            }
            if self.api.hs.active {
                match self.hs_walk(o, key, true)? {
                    crate::api_host::Walk::Hit(g) => return Ok(g),
                    crate::api_host::Walk::Miss => return Ok(Got::Val(Value::UNDEFINED)),
                    crate::api_host::Walk::NoHost => {}
                }
            }
            self.fn_props(o);
            return match key {
                Key::Idx(i) => {
                    if o.is_kind(crate::object::K_TYPED) {
                        return Ok(Got::Val(self.typed_get(o, i as usize)?.unwrap_or(Value::UNDEFINED)));
                    }
                    if o.is_indexed()
                        && let Some(v) = o.get_element(i)
                    {
                        return Ok(Got::Val(v));
                    }
                    let slot = self.lookup_index_g(o, i);
                    self.got(slot, key, recv)
                }
                Key::Name(k) => {
                    if k == self.k_length {
                        if self.is_array(o) {
                            return Ok(Got::Val(Realm::num(o.len() as f64)));
                        }
                        let slot = self.lookup_length_g(o);
                        return self.got(slot, key, recv);
                    }
                    self.fn_prep(o, k);
                    match self.lookup_g(o, k) {
                        None if k == self.k_prototype && self.needs_prototype(o) => self.make_prototype(o).map(Got::Val),
                        s => self.got(s, key, recv),
                    }
                }
            };
        }
        if let Some(s) = Realm::str_of(recv) {
            // The length of a rope is in its cell: no copy.
            if matches!(key, Key::Name(k) if k == self.k_length) {
                return Ok(Got::Val(Realm::num(s.len() as f64)));
            }
            let s = self.flat(s);
            return Ok(match key {
                Key::Idx(i) => Got::Val(match s.unit_at(i as usize) {
                    Some(u) => {
                        let t = String::from_utf16_lossy(&[u]);
                        self.string(&t)
                    }
                    None => Value::UNDEFINED,
                }),
                Key::Name(k) => return self.get_named_g(self.string_proto, k, recv),
            });
        }
        if recv.is_number() || recv.as_bool().is_some() {
            let proto = if recv.is_number() { self.number_proto } else { self.boolean_proto };
            return Ok(match key {
                Key::Name(k) => return self.get_named_g(proto, k, recv),
                Key::Idx(_) => Got::Val(Value::UNDEFINED),
            });
        }
        if recv.as_pointer().is_some_and(|p| p.0 == Kind::Symbol) {
            self.fn_props(self.symbol_proto);
            return Ok(match key {
                Key::Name(k) => return self.get_named_g(self.symbol_proto, k, recv),
                Key::Idx(_) => Got::Val(Value::UNDEFINED),
            });
        }
        if recv.is_bigint() {
            let proto = self.bigint_intrinsics().1;
            let k = match key { Key::Name(k) => k, Key::Idx(i) => self.idx_atom(i) };
            return self.get_named_g(proto, k, recv);
        }
        if recv.is_undefined() || recv.is_null() {
            let name = match key {
                Key::Idx(i) => i.to_string(),
                Key::Name(k) => self.text(k),
            };
            return self.undefined_read(recv, &name);
        }
        Ok(Got::Val(Value::UNDEFINED))
    }

    /// `recv[key]` for Rust code: a getter runs through [`Realm::call_function`].
    pub fn get_prop(&mut self, recv: Value, key: Key) -> R<Value> {
        match self.get_prop_g(recv, key)? {
            Got::Val(v) => Ok(v),
            Got::Get(g) => self.call_function(g, recv, &[]),
        }
    }

    /// The generic forEach step. Test presence first even when the property value is undefined.
    #[cold]
    pub(crate) fn foreach_get_g(&mut self, recv: Value, index: Value) -> R<Option<Got>> {
        let key = self.key_of(index)?;
        if self.has_prop(recv, key)? { self.get_prop_g(recv, key).map(Some) } else { Ok(None) }
    }

    /// `recv[key] = v`. A write to a primitive does nothing. A setter gives [`Put::Set`]. A write that the object refuses (not writable,
    /// not extensible) gives [`Put::Fail`]: sloppy code goes on, strict code throws. [`Realm::set_checked`] throws always.
    pub fn set_prop_g(&mut self, recv: Value, key: Key, v: Value) -> R<Put> {
        let Some(o) = Realm::obj(recv) else {
            if recv.is_undefined() || recv.is_null() {
                let name = match key {
                    Key::Idx(i) => i.to_string(),
                    Key::Name(k) => self.text(k),
                };
                let what = if recv.is_null() { "null" } else { "undefined" };
                return self.type_error(&format!("Cannot set properties of {what} (setting '{name}')"));
            }
            return Ok(Put::Fail);
        };
        if o.is_kind(K_PROXY) {
            return self.proxy_set(o, key, v, recv).map(|ok| if ok { Put::Done } else { Put::Fail });
        }
        if self.api.hs.active && o.has_flag(F_HOST) && let Some(ok) = self.hs_write(o, key, crate::api_host::HsWrite::Set(v))? {
            return Ok(if ok { Put::Done } else { Put::Fail });
        }
        if self.has_string_own(o, key) {
            return Ok(Put::Fail);
        }
        self.fn_props(o);
        match key {
            Key::Idx(i) if self.shapes.get(o.shape(&self.shapes)).layout == Layout::Indexed && !o.has_flag(F_SLOWIDX) => {
                if o.get_element(i).is_some() {
                    if o.has_flag(F_ELEMS_RO) {
                        return Ok(Put::Fail);
                    }
                } else {
                    if let Some(put) = self.index_proto_setter(o, i, v)? {
                        return Ok(put);
                    }
                    if o.has_flag(F_NOEXT) || (o.has_flag(F_LEN_RO) && i >= o.len()) {
                        return Ok(Put::Fail);
                    }
                }
                if o.set_element(&mut self.heap, i, v).is_none() {
                    return Err(self.error(ErrKind::Range, "invalid array length"));
                }
                Ok(Put::Done)
            }
            Key::Idx(i) => {
                if o.is_kind(crate::object::K_TYPED) {
                    if self.typed_immutable(o) {
                        return Ok(Put::Fail);
                    }
                    self.typed_set(o, Some(i as usize), v)?;
                    return Ok(Put::Done);
                }
                let k = self.idx_atom(i);
                if self.store_entry(o, k)?.is_some() {
                    return self.set_named(o, k, v);
                }
                if let Some(put) = self.index_proto_setter(o, i, v)? {
                    return Ok(put);
                }
                if !o.extensible() || (o.is_indexed() && o.has_flag(F_LEN_RO) && i >= o.len()) {
                    return Ok(Put::Fail);
                }
                self.add_named(o, k, v)?;
                if o.is_indexed() && i >= o.len() {
                    o.set_len(&mut self.heap, i + 1).expect("memory");
                }
                Ok(Put::Done)
            }
            Key::Name(k) => {
                if o.is_kind(crate::object::K_TYPED)
                    && let Some(i) = crate::bi_typed::numeric_key(key)
                {
                    if self.typed_immutable(o) {
                        return Ok(Put::Fail);
                    }
                    self.typed_set(o, i, v)?;
                    return Ok(Put::Done);
                }
                if k == self.k_length && self.is_array(o) {
                    if o.has_flag(F_LEN_RO) {
                        return Ok(Put::Fail);
                    }
                    let d = crate::bi_object::Desc { value: Some(v), ..Default::default() };
                    return Ok(if self.define_length(o, &d)? { Put::Done } else { Put::Fail });
                }
                self.set_named(o, k, v)
            }
        }
    }

    /// `recv[key] = v` for Rust code: a setter runs through [`Realm::call_function`].
    pub fn set_prop(&mut self, recv: Value, key: Key, v: Value) -> R<()> {
        match self.set_prop_g(recv, key, v)? {
            Put::Done | Put::Fail => Ok(()),
            Put::Set(f) => self.call_function(f, recv, &[v]).map(|_| ()),
        }
    }

    /// An inherited index can supply a setter or prevent creation of an own element.
    #[cold]
    fn index_proto_setter(&mut self, o: Obj, i: u32, v: Value) -> R<Option<Put>> {
        let key = Key::Idx(i);
        let mut proto = self.proto_of(o);
        while let Some(p) = proto {
            if p.is_kind(K_PROXY) {
                return self.proxy_set(p, key, v, o.value()).map(|ok| Some(if ok { Put::Done } else { Put::Fail }));
            }
            if p.is_kind(crate::object::K_TYPED) {
                if self.typed_immutable(p) {
                    return Ok(Some(Put::Fail));
                }
                return Ok((i as usize >= self.typed_len(p)).then_some(Put::Done));
            }
            match self.get_own(p, key) {
                Some(crate::bi_object::Own::Acc(_, set, _)) => return Ok(Some(Self::setter(set))),
                Some(crate::bi_object::Own::Data(_, attrs)) => return Ok((attrs & A_W == 0).then_some(Put::Fail)),
                None => proto = self.proto_of(p),
            }
        }
        Ok(None)
    }

    /// Find the descriptor for a store. Ask the host for a lazy member before treating the key as absent.
    fn store_entry(&mut self, o: Obj, k: Str) -> R<Option<Entry>> {
        let mut entry = self.shapes.find(o.shape(&self.shapes), k);
        if entry.is_none() && o.has_flag(F_LAZYM) && self.hs_lazy(o, Some(Key::Name(k)))? {
            entry = self.shapes.find(o.shape(&self.shapes), k);
        }
        Ok(entry)
    }

    /// A setter or a rejected write from the first descriptor on the prototype chain.
    fn proto_setter(&mut self, o: Obj, k: Str, value: Value) -> R<Option<Put>> {
        let mut proto = self.proto_of(o);
        while let Some(p) = proto {
            if p.is_kind(K_PROXY) {
                return self.proxy_set(p, Key::Name(k), value, o.value()).map(|ok| Some(if ok { Put::Done } else { Put::Fail }));
            }
            if p.is_kind(crate::object::K_TYPED)
                && let Some(i) = crate::bi_typed::numeric_key(Key::Name(k))
            {
                if self.typed_immutable(p) {
                    return Ok(Some(Put::Fail));
                }
                return Ok((!i.is_some_and(|i| i < self.typed_len(p))).then_some(Put::Done));
            }
            if k == self.k_length {
                if self.is_array(p) {
                    return Ok(p.has_flag(F_LEN_RO).then_some(Put::Fail));
                }
                if self.has_string_own(p, Key::Name(k)) {
                    return Ok(Some(Put::Fail));
                }
            }
            self.lazy_prep(p, k);
            if let Some(e) = self.store_entry(p, k)? {
                // An accessor: its setter. A data property that is not writable: nothing is written (`Put::Fail`).
                return Ok(if e.attrs() & A_ACC != 0 {
                    Some(Self::setter(p.slot(&self.shapes, e.slot() + 1)))
                } else if e.attrs() & A_W == 0 {
                    Some(Put::Fail)
                } else {
                    None
                });
            }
            proto = self.proto_of(p);
        }
        Ok(None)
    }

    /// Set an own named property: write it if it is there and writable, else call the setter that a prototype gives, else add it (when
    /// the object is extensible).
    fn set_named(&mut self, o: Obj, k: Str, v: Value) -> R<Put> {
        self.fn_prep(o, k);
        match self.store_entry(o, k)? {
            Some(e) if e.attrs() & A_ACC != 0 => Ok(Self::setter(o.slot(&self.shapes, e.slot() + 1))),
            Some(e) => {
                if e.attrs() & A_W == 0 {
                    return Ok(Put::Fail);
                }
                o.set_slot(&self.shapes, e.slot(), v);
                Ok(Put::Done)
            }
            None => {
                if let Some(p) = self.proto_setter(o, k, v)? {
                    return Ok(p);
                }
                if !o.extensible() {
                    return Ok(Put::Fail);
                }
                self.add_named(o, k, v).map(|_| Put::Done)
            }
        }
    }

    pub(crate) fn add_named(&mut self, o: Obj, k: Str, v: Value) -> R<u32> {
        match o.add(&mut self.heap, &mut self.shapes, k, A_W | A_E | A_C, &[v]) {
            Some(slot) => Ok(slot),
            None => Err(self.error(ErrKind::Range, "out of memory")),
        }
    }

    /// The `length` of an array or a string: it is in the elements or in the cell, not in a shape.
    #[inline(never)]
    pub fn fast_len(recv: Value) -> Option<Value> {
        let n = match Realm::obj(recv) {
            Some(o) if o.is_indexed() && !o.has_flag(F_ARGS) => o.len() as usize,
            Some(_) => return None,
            None => Realm::str_of(recv)?.len(),
        };
        Some(Realm::num(n as f64))
    }

    /// The place of `name` for the shape id `id` in [`Realm::mega`].
    fn mega_at(id: u32, name: Str) -> (usize, u64) {
        let bits = name.cell().as_ptr().addr();
        (((bits >> 4) ^ (id as usize).wrapping_mul(0x9E37_79B1) >> 7) & (MEGA_LEN - 1), bits as u64)
    }

    /// `o.name` at a site with too many shapes, when the table of the realm has it.
    fn mega_get(&self, o: Obj, id: u32, name: Str) -> Option<Got> {
        let (i, bits) = Realm::mega_at(id, name);
        let h = self.mega.get(i).filter(|h| h.shape == id && h.name == bits)?;
        match h.proto {
            // SAFETY: `loc` was made by `Obj::loc` for this shape id, a tree shape, and no collection ran since (it empties the table).
            None => Some(Got::Val(unsafe { o.read_loc(h.loc) })),
            // SAFETY: the epoch is current, so `holder` is alive and `loc` is its slot.
            Some(p) => (p.epoch & !ACC == self.shapes.proto_epoch()).then(|| p.got(unsafe { p.holder.read_loc(p.loc) })),
        }
    }

    /// After the plain read of `o.name` at a site with too many shapes: put what it found in the table of the realm. It leaves out what
    /// [`Realm::fill_proto`] leaves out, and an own accessor.
    fn mega_fill(&mut self, o: Obj, name: Str) {
        let id = o.shape(&self.shapes);
        if name == self.k_prototype || name == self.k_length || o.is_kind(K_WRAP) || o.is_kind(crate::object::K_TYPED)
            || o.has_flag(F_HOST | F_LAZYM) || !self.shapes.cacheable(id)
        {
            return;
        }
        let (loc, proto) = match self.shapes.find(id, name) {
            Some(e) if e.attrs() & A_ACC == 0 => (o.loc(&self.shapes, e.slot()), None),
            Some(_) => return,
            None => match self.proto_target(self.proto_of(o), name, false) {
                Some(p) => (0, Some(p)),
                None => return,
            },
        };
        if self.mega.is_empty() {
            self.mega = vec![MegaHit::default(); MEGA_LEN];
        }
        let (i, bits) = Realm::mega_at(id.raw(), name);
        self.mega[i] = MegaHit { name: bits, shape: id.raw(), loc, proto };
    }

    /// `recv.name` at a site, with the cache work of the module comment. The loop tried the hit already.
    pub fn get_field_slow(&mut self, fb: &mut Feedback, site: usize, name: Str, recv: Value) -> R<Got> {
        #[cfg(test)]
        SLOW_GETS.with(|n| n.set(n.get() + 1));
        if name == self.k_length && let Some(v) = Realm::fast_len(recv) {
            fb.caches[site].len = true;
            return Ok(Got::Val(v));
        }
        let Some(o) = Realm::obj(recv) else {
            // The `length` of a string is no property of the prototype chain.
            return if name == self.k_length { self.get_prop_g(recv, Key::Name(name)) } else { self.get_prim_field(fb, site, name, recv) };
        };
        self.get_obj_field(fb, site, name, o, recv)
    }

    /// `get_field_slow` for an object.
    #[inline(never)]
    fn get_obj_field(&mut self, fb: &mut Feedback, site: usize, name: Str, o: Obj, recv: Value) -> R<Got> {
        if o.is_kind(K_PROXY) || o.has_flag(F_HOST) && self.hs_first(o) {
            return self.get_prop_g(recv, Key::Name(name));
        }
        self.lazy_prep(o, name);
        let id = o.shape(&self.shapes);
        if fb.caches[site].state == MEGA && let Some(got) = self.mega_get(o, id.raw(), name) {
            return Ok(got);
        }
        if fb.caches[site].state == POLY
            && let Some((loc, 0)) = fb.poly_find(site, id.raw())
        {
            // SAFETY: the pool entry was made by `Obj::loc` for this shape id, and a cache holds tree shapes only.
            return Ok(Got::Val(unsafe { o.read_loc(loc) }));
        }
        if let Some(got) = self.proto_probe(fb, site, id.raw(), name, Some(o), false) {
            return Ok(got);
        }
        if fb.caches[site].state != MEGA
            && self.shapes.cacheable(id)
            && let Some(e) = self.shapes.find(id, name)
            && e.attrs() & A_ACC == 0
        {
            let loc = o.loc(&self.shapes, e.slot());
            fb.fill(site, id.raw(), loc, 0);
            return Ok(Got::Val(o.slot(&self.shapes, e.slot())));
        }
        let was = fb.caches[site].state;
        if was == FRESH {
            fb.caches[site].state = SEEN;
        }
        let got = self.get_prop_g(recv, Key::Name(name))?;
        if was == MEGA {
            self.mega_fill(o, name);
        } else if was != FRESH {
            self.fill_proto(fb, site, o, name, false);
        }
        Ok(got)
    }

    /// The receiver key of a prototype entry and the prototype, for a string, a number or a boolean.
    #[inline]
    pub(crate) fn prim_key(&self, v: Value) -> Option<(u32, Obj)> {
        if Realm::str_of(v).is_some() {
            Some((K_STR, self.string_proto))
        } else if v.is_number() {
            Some((K_NUM, self.number_proto))
        } else {
            v.as_bool().map(|_| (K_BOOL, self.boolean_proto))
        }
    }

    /// `recv.name` for a string, a number or a boolean: the prototype entry of the site, else the plain read.
    fn get_prim_field(&mut self, fb: &mut Feedback, site: usize, name: Str, recv: Value) -> R<Got> {
        let Some((key, proto)) = self.prim_key(recv) else { return self.get_prop_g(recv, Key::Name(name)) };
        if let Some(got) = self.proto_probe(fb, site, key, name, Some(proto), false) {
            return Ok(got);
        }
        let was = fb.caches[site].state;
        if was == FRESH {
            fb.caches[site].state = SEEN;
        }
        if was != FRESH && was != MEGA && let Some(hit) = self.proto_target(Some(proto), name, false) {
            fb.add_proto(site, key, hit);
            // SAFETY: `loc` was made by `Obj::loc_now` just now, and nothing ran in between.
            return Ok(hit.got(unsafe { hit.holder.read_loc(hit.loc) }));
        }
        self.get_prop_g(recv, Key::Name(name))
    }

    /// The property `name` that the chain from `start` gives: the entry for its value or its getter. It marks the objects that the
    /// walk passed with `F_PROTO` (so a change of one of them bumps `Shapes::proto_epoch`). `None` when no object has the key. `set`: the entry for its
    /// setter, and `None` when the first object that has the key holds a value.
    pub(crate) fn proto_target(&mut self, start: Option<Obj>, name: Str, set: bool) -> Option<ProtoHit> {
        let start = start?;
        let mut o = start;
        let (holder, slot, acc) = loop {
            if o.is_kind(K_PROXY) || o.is_kind(crate::object::K_TYPED) || o.has_flag(F_HOST) && self.hs_first(o) || name == self.k_length && (o.is_indexed() || o.is_kind(K_WRAP)) {
                return None;
            }
            self.lazy_prep(o, name);
            if let Some(e) = self.shapes.find(o.shape(&self.shapes), name) {
                let acc = e.attrs() & A_ACC != 0;
                if set && !acc {
                    return None;
                }
                break (o, e.slot() + set as u32, if acc { ACC } else { 0 });
            }
            match self.proto_of(o) {
                Some(p) => o = p,
                None if !set && self.none_has(start, name) => {
                    // No object has it: the entry reads a slot that is always `undefined`.
                    let nothing = self.nothing();
                    break (nothing, 0, 0);
                }
                None => return None,
            }
        };
        let mut p = start;
        loop {
            if !p.has_flag(F_PROTO) {
                p.set_flag(F_PROTO);
            }
            if p == holder {
                break;
            }
            let Some(next) = self.proto_of(p) else { break };
            p = next;
        }
        Some(ProtoHit { holder, loc: holder.loc_now(&self.shapes, slot), epoch: self.shapes.proto_epoch() | acc, refills: 0 })
    }

    /// The value in the slot of the entry `h`. None: the entry is stale, or it is for an accessor.
    #[inline]
    pub(crate) fn proto_now(&self, h: &ProtoHit) -> Option<Value> {
        // SAFETY: the epoch is current and has no `ACC`, so no object changed and no collection ran since `loc` was made for `holder`.
        (h.epoch == self.shapes.proto_epoch()).then(|| unsafe { h.holder.read_loc(h.loc) })
    }

    /// Is `o` the object of an entry for a property that no object of the chain has?
    pub(crate) fn is_nothing(&self, o: Obj) -> bool {
        self.nothing != 0 && self.consts[self.nothing] == o.value()
    }

    /// Is `o` a list whose `length` is the one of the host now, by the entry of [`Realm::list_length`]?
    pub(crate) fn host_length(&self, o: Obj) -> bool {
        self.list_len.is_some_and(|(key, h, host)| {
            key == o.shape(&self.shapes).raw()
                && h.epoch & !ACC == self.shapes.proto_epoch()
                && !host.is_undefined()
                // SAFETY: the epoch is current, so `holder` lives and `loc` is right.
                && unsafe { h.holder.read_loc(h.loc) } == host
        })
    }

    /// `o.length`. For a list of the host the getter is found once, and again only after a change of the epoch (`ProtoHit`): an iterator reads it
    /// at each step.
    pub(crate) fn list_length(&mut self, o: Obj) -> R<Value> {
        let (name, id) = (self.k_length, o.shape(&self.shapes));
        if !o.has_flag(F_HOST) || self.hs_first(o) || !self.shapes.cacheable(id) {
            return self.get_prop(o.value(), Key::Name(name));
        }
        if self.host_length(o)
            && let Some(n) = self.hs_len(o)?
        {
            return Ok(Realm::num(n));
        }
        if let Some((key, h, _)) = self.list_len
            && key == id.raw()
            && h.epoch & !ACC == self.shapes.proto_epoch()
        {
            // SAFETY: the epoch is current, so no object changed and no collection ran since `loc` was made for `holder`.
            return match h.got(unsafe { h.holder.read_loc(h.loc) }) {
                Got::Val(v) => Ok(v),
                Got::Get(g) => self.call_function(g, o.value(), &[]),
            };
        }
        let v = self.get_prop(o.value(), Key::Name(name))?;
        // The read can run script, so the shape is read again.
        let id = o.shape(&self.shapes);
        self.list_len = None;
        if self.shapes.cacheable(id)
            && self.shapes.find(id, name).is_none()
            && let Some(h) = self.proto_target(self.proto_of(o), name, false)
            && (self.nothing == 0 || h.holder != self.nothing())
        {
            // SAFETY: `h` was made now.
            let host = match h.got(unsafe { h.holder.read_loc(h.loc) }) {
                Got::Get(g) if self.native_id(g) == Some(self.api.natives[0]) && self.hs_len(o)? == v.as_f64() => g,
                _ => Value::UNDEFINED,
            };
            self.list_len = Some((id.raw(), h, host));
        }
        Ok(v)
    }

    /// Is a read of `name` that no shape of the chain from `start` has `undefined`, now and until the next change of the epoch? Not for the
    /// names that an object can have outside its shape, for a host-filled object, and when the host may still define a lazy member.
    fn none_has(&self, start: Obj, name: Str) -> bool {
        let mut o = Some(start);
        while let Some(x) = o {
            if x.has_flag(F_HOST | F_LAZY) || x.has_flag(F_LAZYM) && !self.hs_asked(x, name) {
                return false;
            }
            o = self.proto_of(x);
        }
        name != self.k_length && name != self.k_name && name != self.k_prototype
    }

    /// The object that a prototype entry of an absent property reads: its slot 0 is always `undefined`.
    fn nothing(&mut self) -> Obj {
        if self.nothing == 0 {
            let root = self.shapes.root(Layout::Object, None, 1);
            let shape = self.shapes.add(root, self.k_prim, 0).expect("shape");
            let o = Obj::new(&mut self.heap, &self.shapes, shape).expect("memory");
            self.keep(o.value());
            self.nothing = self.consts.len() - 1;
        }
        Realm::obj(self.consts[self.nothing]).expect("an object")
    }

    /// What the prototype entry of the site for the receiver key `key` gives, made again if its epoch is stale. `recv` is the receiver, or the
    /// prototype of a primitive. `None`: no entry, or the entry could not be made again (the site goes to `MEGA`).
    #[inline]
    fn proto_probe(&mut self, fb: &mut Feedback, site: usize, key: u32, name: Str, recv: Option<Obj>, set: bool) -> Option<Got> {
        let i = fb.proto_idx(site, key)?;
        let h = fb.protos[i];
        let now = self.shapes.proto_epoch();
        if h.epoch & !ACC == now {
            // SAFETY: the epoch is current, so no object changed and no collection ran since `loc` was made for `holder`.
            return Some(h.got(unsafe { h.holder.read_loc(h.loc) }));
        }
        if h.epoch == OWN_ACC {
            // SAFETY: `loc` was made by `Obj::loc` for an object of the shape id `key`, which `recv` has.
            return Some(h.got(unsafe { recv?.read_loc(h.loc) }));
        }
        let start = if key >= K_BOOL { recv } else { self.proto_of(recv?) };
        if h.refills < PROTO_REFILLS
            && let Some(hit) = self.proto_target(start, name, set)
        {
            fb.protos[i] = ProtoHit { refills: h.refills + 1, ..hit };
            // SAFETY: as above, for the entry just made.
            return Some(hit.got(unsafe { hit.holder.read_loc(hit.loc) }));
        }
        if h.refills < PROTO_REFILLS && !set {
            // The host must say again that it has no lazy member of this name (`none_has`). The full read asks it, and then the entry is made again.
            fb.protos[i].refills += 1;
            return None;
        }
        fb.caches[site] = Cache { state: MEGA, ..Cache::default() };
        None
    }

    /// After a read of `o.name` that the own-property entries did not answer: make a prototype entry when the property comes from the
    /// prototype chain of the receiver, or is an accessor. `set`: the same for a write, that found a setter.
    fn fill_proto(&mut self, fb: &mut Feedback, site: usize, o: Obj, name: Str, set: bool) {
        // `prototype` of a function, `length` of an array and of a wrapper, and the indexes of a wrapper are not in the shape or the chain only.
        if name == self.k_prototype || o.is_kind(K_WRAP)
            || (o.is_kind(crate::object::K_TYPED) && crate::bi_typed::numeric_key(Key::Name(name)).is_some())
        {
            return;
        }
        // The shape after the read: the read may have given a function its own properties.
        let id = o.shape(&self.shapes);
        if !self.shapes.cacheable(id) {
            return;
        }
        if let Some(e) = self.shapes.find(id, name) {
            if e.attrs() & A_ACC != 0 {
                fb.add_proto(site, id.raw(), ProtoHit { holder: o, loc: o.loc(&self.shapes, e.slot() + set as u32), epoch: OWN_ACC, refills: 0 });
            }
            return;
        }
        if name == self.k_length && self.shapes.get(id).layout == Layout::Indexed {
            return;
        }
        if let Some(hit) = self.proto_target(self.proto_of(o), name, set)
            && !(o.has_flag(F_HOST | F_LAZYM) && self.nothing != 0 && hit.holder == self.nothing())
        {
            fb.add_proto(site, id.raw(), hit);
        }
    }

    /// Make the entry of the global site `site` for the value at `slot`: an own data property of the global object, or a global lexical binding
    /// that has its value. The first run only marks the site (as for a property site), the second makes the entry.
    fn fill_global(&mut self, fb: &mut Feedback, site: usize, slot: *mut Value) {
        let c = &mut fb.caches[site];
        if c.state == FRESH {
            c.state = SEEN;
        } else {
            *c = Cache::global_entry(self.shapes.watch_tag(), slot);
        }
    }

    /// `GetGlobal`: the property of the global object, or a `ReferenceError` when it is not there. A global lexical binding comes first; its
    /// entry has the address of its slot in the context (`declare_lex` and a collection that moves cells change the tag). The global is an ordinary object. Its own data properties come before lazy
    /// and inherited host properties. The cache guards the slot address with the global mutation tag, which also covers changes
    /// to a dictionary shape in place. Accessors and inherited properties use the slow lookup.
    pub fn get_global_slow(&mut self, fb: &mut Feedback, site: usize, name: Str) -> R<Got> {
        if let Some(v) = self.lex_get(name) {
            let v = v?;
            self.fill_global(fb, site, self.lex_addr(name));
            return Ok(Got::Val(v));
        }
        let o = self.global;
        let id = o.shape(&self.shapes);
        if let Some(e) = self.shapes.find(id, name)
            && e.attrs() & A_ACC == 0
        {
            self.fill_global(fb, site, o.slot_addr(&self.shapes, e.slot()));
            return Ok(Got::Val(o.slot(&self.shapes, e.slot())));
        }
        if self.is_lazy_regexp(name) {
            self.rx();
            return self.get_global_slow(fb, site, name);
        }
        let g = o.value();
        let got = self.get_prop_g(g, Key::Name(name))?;
        if let Got::Val(v) = got
            && v.is_undefined()
            && !self.has_prop(g, Key::Name(name))?
        {
            let n = self.text(name);
            return Err(self.error(ErrKind::Reference, &format!("{n} is not defined")));
        }
        Ok(got)
    }

    /// The value that `TypeofGlobal` names: `undefined` for a name that is not there. A site caches the same slots as `GetGlobal`.
    pub(crate) fn typeof_global(&mut self, fb: &mut Feedback, site: usize, name: Str) -> R<Value> {
        let g = self.global;
        if self.has_lex(name) || self.shapes.find(g.shape(&self.shapes), name).is_some_and(|e| e.attrs() & A_ACC == 0) {
            let Got::Val(v) = self.get_global_slow(fb, site, name)? else { unreachable!("a data property") };
            return Ok(v);
        }
        if self.is_lazy_regexp(name) {
            self.rx();
        }
        self.get_prop(g.value(), Key::Name(name))
    }

    /// `SetGlobal` (`strict` false) and `SetGlobalS`: a global lexical binding first; then a writable own data property
    /// gets a cache entry as in `get_global_slow`. In strict code a name that is not there is a `ReferenceError`. An add, a setter and
    /// the rest are `set_prop_g`.
    pub fn set_global_slow(&mut self, fb: &mut Feedback, site: usize, name: Str, v: Value, strict: bool) -> R<Put> {
        if let Some(res) = self.lex_put(name, v) {
            res?;
            self.fill_global(fb, site, self.lex_addr(name));
            return Ok(Put::Done);
        }
        let o = self.global;
        let id = o.shape(&self.shapes);
        if let Some(e) = self.shapes.find(id, name)
            && e.attrs() & (A_ACC | A_W) == A_W
        {
            o.set_slot(&self.shapes, e.slot(), v);
            self.fill_global(fb, site, o.slot_addr(&self.shapes, e.slot()));
            return Ok(Put::Done);
        }
        if strict && !self.has_prop(o.value(), Key::Name(name))? {
            let t = self.text(name);
            return Err(self.error(ErrKind::Reference, &format!("{t} is not defined")));
        }
        self.set_prop_g(o.value(), Key::Name(name), v)
    }

    /// A field of a class or of an object literal at a site. The site caches adds only.
    #[inline(never)]
    pub(crate) fn define_field(&mut self, fb: &mut Feedback, site: usize, name: Str, o: Obj, v: Value) -> R<()> {
        let c = &fb.caches[site];
        if c.shape == o.shape(&self.shapes).raw() {
            // SAFETY: as in `set_field`; each entry of this site is an add (`define_field_slow`).
            unsafe {
                o.write_loc(c.loc, v);
                if o.set_shape_id(c.to) {
                    return Ok(());
                }
            }
        }
        self.define_field_slow(fb, site, name, o, v)
    }

    /// `define_field`: an add that the cache of the site did not answer.
    fn define_field_slow(&mut self, fb: &mut Feedback, site: usize, name: Str, o: Obj, v: Value) -> R<()> {
        let id = o.shape(&self.shapes);
        let plain = !o.is_kind(K_PROXY) && !o.has_flag(F_HOST | F_LAZY | F_LAZYM | F_NOEXT) && self.shapes.cacheable(id) && self.shapes.get(id).layout == Layout::Object;
        if !plain || o == self.global || self.shapes.find(id, name).is_some() {
            return self.define(o, Key::Name(name), v);
        }
        if fb.caches[site].state == POLY
            && let Some((loc, to)) = fb.poly_find(site, id.raw())
        {
            // SAFETY: as in `set_field_slow`.
            unsafe {
                o.write_loc(loc, v);
                if o.set_shape_id(to) {
                    return Ok(());
                }
            }
        }
        let slot = self.add_named(o, name, v)?;
        let new = o.shape(&self.shapes);
        if self.shapes.cacheable(new) {
            let loc = o.loc(&self.shapes, slot);
            if loc >> 9 == 0 {
                fb.fill(site, id.raw(), loc, new.raw());
            }
        }
        Ok(())
    }

    /// `recv.name = v` at a site.
    pub fn set_field_slow(&mut self, fb: &mut Feedback, site: usize, name: Str, recv: Value, v: Value) -> R<Put> {
        let Some(o) = Realm::obj(recv) else { return self.set_prop_g(recv, Key::Name(name), v) };
        if o.is_kind(K_PROXY) || o.has_flag(F_HOST) || (name == self.k_length && o.is_kind(K_WRAP))
            || (o.is_kind(crate::object::K_TYPED) && crate::bi_typed::numeric_key(Key::Name(name)).is_some())
        {
            return self.set_prop_g(recv, Key::Name(name), v);
        }
        self.fn_prep(o, name);
        self.fn_props(o);
        let id = o.shape(&self.shapes);
        // The prototype entries of a write site hold setters only.
        if let Some(got) = self.proto_probe(fb, site, id.raw(), name, Some(o), true) {
            return Ok(match got {
                Got::Get(f) => Put::Set(f),
                Got::Val(_) => Put::Fail,
            });
        }
        if fb.caches[site].state == POLY
            && let Some((loc, to)) = fb.poly_find(site, id.raw())
        {
            // SAFETY: as in `get_field_slow`; an add entry was made for an object with room in its inline words. `set_shape_id` refuses
            // an object that a prototype entry depends on; the write of the slot is harmless then (the add below writes it again).
            unsafe {
                o.write_loc(loc, v);
                if to == 0 || o.set_shape_id(to) {
                    return Ok(Put::Done);
                }
            }
        }
        let layout_ok = self.shapes.cacheable(id) && fb.caches[site].state != MEGA && self.shapes.get(id).layout == Layout::Object;
        match self.shapes.find(id, name) {
            Some(e) if e.attrs() & A_ACC != 0 => {
                let put = Self::setter(o.slot(&self.shapes, e.slot() + 1));
                Ok(self.keep_setter(fb, site, o, name, put))
            }
            Some(e) => {
                if e.attrs() & A_W == 0 {
                    return Ok(Put::Fail);
                }
                if layout_ok {
                    let loc = o.loc(&self.shapes, e.slot());
                    fb.fill(site, id.raw(), loc, 0);
                } else if fb.caches[site].state == FRESH {
                    fb.caches[site].state = SEEN;
                }
                o.set_slot(&self.shapes, e.slot(), v);
                Ok(Put::Done)
            }
            None => {
                if o.has_flag(F_LAZYM) || (name == self.k_length && self.shapes.get(id).layout == Layout::Indexed) {
                    let put = self.set_prop_g(recv, Key::Name(name), v)?;
                    return Ok(self.keep_setter(fb, site, o, name, put));
                }
                if let Some(p) = self.proto_setter(o, name, v)? {
                    return Ok(self.keep_setter(fb, site, o, name, p));
                }
                if !o.extensible() {
                    return Ok(Put::Fail);
                }
                let cache_add = layout_ok && o.shape(&self.shapes) == id;
                let slot = self.add_named(o, name, v)?;
                let new = o.shape(&self.shapes);
                // The global object gets no add entry: a hit would change its shape with no change of its tag (`Shapes::watch_tag`).
                if cache_add && self.shapes.cacheable(new) && o != self.global {
                    let loc = o.loc(&self.shapes, slot);
                    // Only an inline slot: the hit then needs no allocation.
                    if loc >> 9 == 0 {
                        fb.fill(site, id.raw(), loc, new.raw());
                    }
                } else if fb.caches[site].state == FRESH {
                    fb.caches[site].state = SEEN;
                }
                Ok(Put::Done)
            }
        }
    }

    /// A write of `o.name` gave `put`: make an entry when it is a setter.
    fn keep_setter(&mut self, fb: &mut Feedback, site: usize, o: Obj, name: Str, put: Put) -> Put {
        if matches!(put, Put::Set(_)) {
            match fb.caches[site].state {
                FRESH => fb.caches[site].state = SEEN,
                MEGA => {}
                _ => self.fill_proto(fb, site, o, name, true),
            }
        }
        put
    }

    /// Define the own data property `key` of `o` (an object literal or a computed key): add it, or overwrite it.
    pub fn define(&mut self, o: Obj, key: Key, v: Value) -> R<()> {
        self.fn_props(o);
        if o.has_flag(F_NOEXT | F_SLOWIDX | F_ELEMS_RO | F_ELEMS_FIXED | F_LEN_RO) || o.is_kind(K_PROXY) {
            let d = crate::bi_object::Desc { value: Some(v), w: Some(true), e: Some(true), c: Some(true), ..Default::default() };
            let done = if o.is_kind(K_PROXY) { self.proxy_define(o, key, &d)? } else { self.define_own(o, key, &d)? };
            return if done { Ok(()) } else { self.type_error("cannot define the property") };
        }
        match key {
            Key::Idx(i) if self.shapes.get(o.shape(&self.shapes)).layout == Layout::Indexed => {
                if o.set_element(&mut self.heap, i, v).is_none() {
                    return Err(self.error(ErrKind::Range, "invalid array length"));
                }
                Ok(())
            }
            Key::Idx(i) => {
                let k = self.idx_atom(i);
                self.define(o, Key::Name(k), v)
            }
            Key::Name(k) => {
                let id = o.shape(&self.shapes);
                match self.shapes.find(id, k) {
                    Some(e) if e.attrs() & A_C == 0 => self.type_error("cannot redefine a property that is not configurable"),
                    Some(e) if e.attrs() & (A_ACC | A_W | A_E) == A_W | A_E => {
                        o.set_slot(&self.shapes, e.slot(), v);
                        Ok(())
                    }
                    Some(_) => {
                        self.reconfigure(o, k, A_W | A_E | A_C, &[v])?;
                        Ok(())
                    }
                    None => self.add_named(o, k, v).map(|_| ()),
                }
            }
        }
    }

    pub fn has_prop(&mut self, recv: Value, key: Key) -> R<bool> {
        let Some(mut o) = Realm::obj(recv) else { return self.type_error("cannot use 'in' on a primitive") };
        // The characters of a `String` object are own properties that no shape holds: the host walk below does not see them.
        if self.has_string_own(o, key) {
            return Ok(true);
        }
        if self.api.hs.active {
            match self.hs_walk(o, key, false)? {
                crate::api_host::Walk::Hit(_) => return Ok(true),
                crate::api_host::Walk::Miss => return Ok(false),
                crate::api_host::Walk::NoHost => {}
            }
        }
        loop {
            if o.is_kind(K_PROXY) {
                return self.proxy_has(o, key);
            }
            if o.is_kind(crate::object::K_TYPED)
                && let Some(i) = crate::bi_typed::numeric_key(key)
            {
                return Ok(i.is_some_and(|i| i < self.typed_len(o)));
            }
            self.fn_props(o);
            let found = match key {
                Key::Idx(i) => {
                    (o.is_indexed() && o.get_element(i).is_some())
                        || self.atoms.find_index(i).is_some_and(|k| self.shapes.find(o.shape(&self.shapes), k).is_some())
                }
                Key::Name(k) => {
                    self.fn_prep(o, k);
                    self.shapes.find(o.shape(&self.shapes), k).is_some() || (k == self.k_length && self.is_array(o))
                }
            };
            if found || self.has_string_own(o, key) {
                return Ok(true);
            }
            match self.proto_of(o) {
                Some(p) => o = p,
                None => return Ok(false),
            }
        }
    }

    pub fn delete_prop(&mut self, recv: Value, key: Key) -> R<bool> {
        let Some(o) = Realm::obj(recv) else { return Ok(true) };
        if o.is_kind(K_PROXY) {
            return self.proxy_delete(o, key);
        }
        self.prepare_own_prototype(o, key)?;
        if self.api.hs.active && o.has_flag(F_HOST) && let Some(ok) = self.hs_write(o, key, crate::api_host::HsWrite::Delete)? {
            return Ok(ok);
        }
        if o.is_kind(crate::object::K_TYPED)
            && let Some(i) = crate::bi_typed::numeric_key(key)
        {
            return Ok(!i.is_some_and(|i| i < self.typed_len(o)));
        }
        if self.has_string_own(o, key) {
            return Ok(false);
        }
        self.fn_props(o);
        match key {
            Key::Idx(i) if self.shapes.get(o.shape(&self.shapes)).layout == Layout::Indexed && !o.has_flag(F_SLOWIDX) => {
                if o.has_flag(F_ELEMS_FIXED) && o.get_element(i).is_some() {
                    return Ok(false);
                }
                o.delete_element(i);
                Ok(true)
            }
            Key::Idx(i) => {
                let k = self.idx_atom(i);
                self.delete_named(o, k)
            }
            Key::Name(k) => {
                if k == self.k_length && self.is_array(o) {
                    return Ok(false);
                }
                self.fn_prep(o, k);
                self.delete_named(o, k)
            }
        }
    }

    fn delete_named(&mut self, o: Obj, k: Str) -> R<bool> {
        if let Some(e) = self.shapes.find(o.shape(&self.shapes), k)
            && e.attrs() & A_C == 0
        {
            return Ok(false);
        }
        o.remove(&mut self.shapes, k);
        Ok(true)
    }

    /// `x instanceof f`: `f[Symbol.hasInstance](x)` if `f` has it, else the prototype chain of `x` holds the `prototype` property of `f`.
    /// `Function.prototype[Symbol.hasInstance]` is the ordinary test, so the common case skips the call.
    pub fn instance_of(&mut self, x: Value, f: Value) -> R<bool> {
        let Some(fo) = Realm::obj(f) else { return self.type_error("the right side of instanceof is not an object") };
        self.fn_props(fo);
        let id = fo.shape(&self.shapes).raw();
        if self.plain_instance == (id, self.shapes.proto_epoch()) && fo.is_callable() {
            return self.ordinary_has_instance(fo, x);
        }
        let key = self.wk[crate::bi_symbol::HAS_INSTANCE];
        match self.lookup_g(fo, key) {
            None => {}
            Some(Slot::Data(h)) if self.native_id(h).is_some_and(|i| self.natives[i].name == crate::bi_symbol::HAS_INSTANCE_NAME) => {
                // The property of `Function.prototype` is read-only, so the answer stays until an object of the chain changes.
                if self.shapes.cacheable(fo.shape(&self.shapes))
                    && !fo.has_flag(F_HOST)
                    && let Some(hit) = self.proto_target(self.proto_of(fo), key, false)
                    && hit.holder == self.function_proto
                {
                    self.plain_instance = (id, self.shapes.proto_epoch());
                }
            }
            Some(s) => {
                let h = match self.got(Some(s), Key::Name(key), f)? {
                    Got::Val(h) => h,
                    Got::Get(g) => self.call_function(g, f, &[])?,
                };
                if h.is_undefined() || h.is_null() {
                    if !fo.is_callable() {
                        return self.type_error("the right side of instanceof is not callable");
                    }
                    return self.ordinary_has_instance(fo, x);
                }
                if !Realm::obj(h).is_some_and(|h| h.is_callable()) {
                    return self.type_error("Symbol.hasInstance is not a function");
                }
                let r = self.call_function(h, f, &[x])?;
                return Ok(Realm::truthy(r));
            }
        }
        if !fo.is_callable() {
            return self.type_error("the right side of instanceof is not callable");
        }
        self.ordinary_has_instance(fo, x)
    }

    /// `OrdinaryHasInstance(fo, x)`.
    pub(crate) fn ordinary_has_instance(&mut self, fo: Obj, x: Value) -> R<bool> {
        if !fo.is_callable() {
            return Ok(false);
        }
        // A bound function asks its target (`BoundTargetFunction`).
        if self.native_id(fo.value()) == Some(self.bound_id as usize) {
            let target = fo.slot(&self.shapes, 1);
            return self.instance_of(x, target);
        }
        let Some(mut o) = Realm::obj(x) else { return Ok(false) };
        let p = self.get_prop(fo.value(), Key::Name(self.k_prototype))?;
        let Some(po) = Realm::obj(p) else { return self.type_error("function has non-object prototype in instanceof check") };
        while let Some(n) = self.get_proto_internal(o)? {
            if n == po {
                return Ok(true);
            }
            o = n;
        }
        Ok(false)
    }

    /// The own enumerable string keys of an object, as an array of strings (the keys of `for-in` and `Object.keys`), in the order of the
    /// specification: array indexes ascending, then the names as they were added.
    pub fn own_keys(&mut self, recv: Value) -> R<Value> {
        let keys: Vec<Value> = if let Some(o) = Realm::obj(recv) {
            self.own_key_list_h(o, true)?
        } else if let Some(s) = Realm::str_of(recv) {
            (0..s.len()).map(|i| self.string(&i.to_string())).collect()
        } else {
            // `for (k in undefined)` has no keys.
            Vec::new()
        };
        Ok(Obj::array(&mut self.heap, &self.shapes, self.state.s_array, &keys).expect("memory").value())
    }

    // ---- function cells ----

    /// A function cell for code `code` in context `ctx` (`undefined` for none). Inline: the loop makes each closure with it.
    #[inline]
    pub fn new_function(&mut self, code: usize, ctx: Value) -> Value {
        let f = Obj::new(&mut self.heap, &self.shapes, self.state.s_func).expect("memory");
        f.set_slot(&self.shapes, 0, Value::int(code as i32));
        f.set_slot(&self.shapes, 1, ctx);
        f.set_callable();
        f.set_flag(F_LAZY);
        self.note_home(f);
        f.value()
    }

    /// Give a function cell its own `length` and `name` now (not writable, not enumerable, configurable). It runs before any look at the
    /// own properties of the cell; a cell that nothing inspects never pays for them.
    #[inline]
    pub(crate) fn fn_props(&mut self, o: Obj) {
        if o.has_flag(F_LAZY) {
            self.fn_props_slow(o);
        }
    }

    #[cold]
    fn fn_props_slow(&mut self, o: Obj) {
        let home = self.home_realm(o.value());
        self.in_realm(home, |rt| rt.materialize_fn_props(o));
    }

    fn materialize_fn_props(&mut self, o: Obj) {
        // The flag also marks `Symbol` and `Symbol.prototype`, which make their members at the first read (`bi_symbol.rs`).
        if o == self.symbol_proto || Some(o) == self.symbol_ctor {
            return self.symbol_members();
        }
        o.clear_flag(F_LAZY);
        let (name, len) = o.slot(&self.shapes, 0).as_int().and_then(|c| self.fn_info.get(c as usize).copied()).unwrap_or((None, 0));
        let name = match name {
            Some(s) => self.atoms.adopt(s),
            None => self.intern(""),
        };
        self.define_attrs(o, Key::Name(self.k_length), A_C, Value::int(len as i32)).expect("memory");
        self.define_attrs(o, Key::Name(self.k_name), A_C, name.value()).expect("memory");
        // A generator function has its own `prototype` (a plain function makes it at the first read of it).
        if o.slot(&self.shapes, 0).as_int().is_some_and(|c| matches!(self.prog[c as usize].gen_kind, crate::bytecode::GK_GEN | crate::bytecode::GK_ASYNCGEN)) {
            self.make_prototype(o).expect("memory");
        }
    }

    /// `SetFunctionName(f, key, prefix)` of a computed key: `prefix` 1 is `get `, 2 is `set `.
    pub fn name_function(&mut self, f: Value, key: Key, prefix: u32) -> R<()> {
        let Some(o) = Realm::obj(f).filter(|o| o.is_callable()) else { return Ok(()) };
        self.fn_props(o);
        let mut t = match key {
            Key::Idx(i) => i.to_string(),
            // The name of a function with a symbol key is the description in brackets, or empty for a symbol with none.
            Key::Name(k) if k.is_symbol() => if k.symbol_has_no_desc() { String::new() } else { format!("[{}]", self.text(k)) },
            Key::Name(k) => self.text(k),
        };
        if prefix != 0 {
            t.insert_str(0, if prefix == 1 { "get " } else { "set " });
        }
        let n = self.intern(&t);
        self.define_attrs(o, Key::Name(self.k_name), A_C, n.value())
    }

    /// The code index and the context of a function cell; `None` when the value is not callable. Each call of a script function asks this, so
    /// the usual shape is always read in the loop of the interpreter and the rest is out of line.
    #[inline(always)]
    pub fn function(&self, v: Value) -> Option<(usize, Value)> {
        // SAFETY: by the invariant of `Realm::obj`.
        if let Some((o, shape)) = unsafe { Obj::from_value_shape(v) }
            && shape == self.func_shape
        {
            // SAFETY: an object of the shape `s_func` has its two slots at these places (found in `new`).
            let (code, ctx) = unsafe { (o.read_inline(self.loc_code), o.read_inline(self.loc_ctx)) };
            return Some((code.as_int()? as usize, ctx));
        }
        if Realm::obj(v).is_some_and(|o| o.has_flag(F_NATIVE)) {
            return None;
        }
        self.function_other(v)
    }

    /// The shape of a plain function and the places of its code and its context, for the calls of machine code.
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    pub(crate) fn func_places(&self) -> (u32, u32, u32) {
        (self.func_shape, self.loc_code, self.loc_ctx)
    }

    /// [`Realm::function`] for a function of another shape (it has own properties), and for a value that is no function.
    #[inline(never)]
    fn function_other(&self, v: Value) -> Option<(usize, Value)> {
        let f = Realm::obj(v).filter(|o| o.is_callable() && !o.has_flag(F_CLASS | F_NATIVE))?;
        Some((f.slot(&self.shapes, 0).as_int()? as usize, f.slot(&self.shapes, 1)))
    }

    /// As [`Realm::function`], for a construct call: a class constructor is allowed.
    pub fn function_new(&self, v: Value) -> Option<(usize, Value)> {
        let f = Realm::obj(v).filter(|o| o.is_callable() && !o.has_flag(F_NATIVE))?;
        Some((f.slot(&self.shapes, 0).as_int()? as usize, f.slot(&self.shapes, 1)))
    }

    /// The fields function of the class constructor `f`: its code index, its context and the function itself. `None` when it has none.
    pub fn fields_of(&self, f: Value) -> Option<(usize, Value, Value)> {
        let o = Realm::obj(f).filter(|o| o.has_flag(F_CLASS))?;
        let ff = o.slot(&self.shapes, 3);
        let (ci, ctx) = self.function_new(ff)?;
        Some((ci, ctx, ff))
    }

    /// The object that `New` makes for constructor `f`: its prototype is `f.prototype` if that is an object.
    pub fn new_this(&mut self, f: Value) -> R<Value> {
        let proto = Realm::obj(f).and_then(|fo| self.lookup(fo, self.k_prototype).ok().flatten()).and_then(Realm::obj);
        let shape = match proto {
            Some(p) => self.shapes.made_root(p.cell()),
            None => {
                let home = self.function_realm(f)?;
                self.in_realm(home, |rt| rt.s_object)
            }
        };
        Ok(Obj::new(&mut self.heap, &self.shapes, shape).expect("memory").value())
    }

    /// Add the own property `name` to `o` from Rust (tests and the host).
    pub fn set_own(&mut self, o: Obj, name: &str, v: Value) {
        let k = self.intern(name);
        self.define(o, Key::Name(k), v).expect("define");
    }
}

#[cfg(test)]
#[path = "interp_rt_index_atom_tests.rs"]
mod index_atom_tests;

#[cfg(test)]
#[path = "interp_rt_realm_bootstrap_tests.rs"]
mod realm_bootstrap_tests;

#[path = "realms.rs"]
mod realms;

#[cfg(test)]
#[path = "interp_rt_rope_length_tests.rs"]
mod rope_length_tests;
