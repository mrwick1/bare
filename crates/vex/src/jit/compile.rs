//! The templates: one pass over the words of a code, a fixed piece of machine code for each op (`docs/internal/design-jit.md` 6.1).
//!
//! Each template tests its inputs. An input that it does not take goes to a slow path at the end of the code: a helper of `helpers.rs`,
//! or the exit to the interpreter at this op. An op with no template is an exit.
use super::asm::{Asm, Cond, Label};
use super::helpers::{self as h, BAIL};
use super::{Ctx, Entry};
use crate::blob;
use crate::bytecode::{CF_ARGS, CF_REST, Code, Ins, Op, decode};
use crate::cell::{CellHeader, Layout};
use crate::interp::REC;
use crate::interp_rt::{Cache, Feedback};
use crate::object::{ELEMS_AT, F_HOST, F_KIND, F_SPARSE, K_TYPED, KIND_SHIFT, SLOTS_AT};
use crate::value::Value;
use std::mem::offset_of;

// The registers that live across ops. All are callee-saved.
/// The [`Ctx`] of this run.
const CX: u32 = 19;
/// Register 0 of the current frame.
const REGS: u32 = 20;
/// `Feedback::caches` of the current code.
const CACHES: u32 = 21;
/// The number 0xFFF9, the tag of an int.
const TINT: u32 = 22;
/// The tag of an int in place: 0xFFF9 << 48.
const INT: u32 = 23;
/// The address of the budget (`Realm::fuel`).
const FUEL: u32 = 24;
/// The table of the feedback vectors of this machine.
const FBS: u32 = 25;
/// The first byte of the region.
const BASE: u32 = 26;
/// The address of `Shapes::watch_tag`.
const WATCH: u32 = 27;
/// The value `undefined`.
const UNDEF: u32 = 28;

const T_INT: u32 = 0xFFF9;
const T_SPECIAL: u32 = 0xFFFA;
const T_OBJECT: u32 = 0xFFFE;
const _: () = {
    assert!(Value::int(0).bits() >> 48 == T_INT as u64);
    assert!(Value::UNDEFINED.bits() == (T_SPECIAL as u64) << 48);
    assert!(Value::TRUE.bits() == (T_SPECIAL as u64) << 48 | 3);
    // `GetGlobal` reads the two halves of an address as one word.
    assert!(offset_of!(Cache, to) == offset_of!(Cache, loc) + 4);
    // The loops over sites and shapes below use these places.
    assert!(offset_of!(Cache, shape) == 0 && size_of::<Cache>() == 16);
};

const HEAD: u32 = CellHeader::SIZE as u32;
/// The second word of a cell header: the layout in the low byte, the flags above it.
const HEAD_BITS: u32 = 4;
const RECORD: u32 = REC as u32 * 8;
/// The byte offset of word `k` of the frame record from register 0.
const fn rec(k: i32) -> i32 {
    8 * k - RECORD as i32
}
/// The most registers of a function: a register is at an offset of at most 4095 words.
const MAX_REGS: u32 = 2000;
/// The most arguments of a call that a template copies.
const MAX_ARGS: u32 = 8;
/// The most slots of a context that a load reaches.
const MAX_SLOT: u32 = 4000;
/// The most contexts that a template walks.
const MAX_HOPS: u32 = 8;

/// The offsets of the shared pieces at the start of a region.
#[derive(Clone, Copy, Default)]
pub(super) struct Stubs {
    pub(super) exit: usize,
    typed: usize,
}

/// A slow path, written after the body.
enum Slow {
    Exit { pc: u32 },
    Field { dst: u32, site: u32, pc: u32, back: Label },
    Elem { dst: u32, pc: u32, typed: Label, back: Label },
    ToInt { r: u32, pc: u32, back: Label },
    Truthy { back: Label },
    Same { back: Label },
    Less { pc: u32, back: Label },
    Step { dst: u32, up: bool, pc: u32, back: Label },
}

/// The buffers of a compile, kept for the next one.
#[derive(Default)]
pub(super) struct Buffers {
    pub(super) a: Asm,
    slow: Vec<(Label, Slow)>,
    /// The return points of the calls: the word of the constant that gets its offset, and the place.
    returns: Vec<(usize, Label)>,
    entries: Vec<(u32, Label)>,
    /// Does a jump go to this word?
    target: Vec<bool>,
    /// The label of each word.
    at: Vec<Label>,
    last_exit: Option<(u32, Label)>,
    /// Tests: leave at the ops whose number is `k` modulo `n`, as if they had no template.
    pub(super) skip: Option<(u32, u32)>,
}

/// What a compile gives.
pub(super) struct Made {
    /// The places where the interpreter can enter, by pc: 0 and the targets of the back edges.
    pub(super) entries: Box<[Entry]>,
    /// May machine code jump here for a call? Not when the frame needs an array of the arguments.
    pub(super) direct: bool,
}

/// The entry `fn(cx, regs, caches, target) -> pc`, the exit and the shared pieces. They are at offset 0 of the region.
pub(super) fn prologue(a: &mut Asm) -> Stubs {
    a.clear();
    a.push_sp(29, 30, 12);
    for (slot, r) in [(2, 19), (4, 21), (6, 23), (8, 25), (10, 27)] {
        a.stp_sp(r, r + 1, slot);
    }
    a.mov(CX, 0);
    a.mov(REGS, 1);
    a.mov(CACHES, 2);
    a.imm(TINT, u64::from(T_INT));
    a.imm(INT, u64::from(T_INT) << 48);
    a.imm(UNDEF, Value::UNDEFINED.bits());
    a.ldr(FUEL, CX, offset_of!(Ctx, fuel) as u32);
    a.ldr(WATCH, CX, offset_of!(Ctx, watch_tag) as u32);
    a.ldr(FBS, CX, offset_of!(Ctx, fbs) as u32);
    a.ldr(BASE, CX, offset_of!(Ctx, base) as u32);
    a.br(3);
    // x0: the pc, x1: the code.
    let exit = a.here();
    a.str(1, CX, offset_of!(Ctx, ci) as u32);
    a.str(REGS, CX, offset_of!(Ctx, regs) as u32);
    for (slot, r) in [(2, 19), (4, 21), (6, 23), (8, 25), (10, 27)] {
        a.ldp_sp(r, r + 1, slot);
    }
    a.pop_sp(29, 30, 12);
    a.ret();
    let typed = a.here();
    typed_read(a);
    assert!(a.link());
    Stubs { exit, typed }
}

/// `x0` = the element `w2` of the object `x1`, when that is a `Uint8Array` or a `Uint8ClampedArray` with a fixed length and a plain
/// buffer; else [`BAIL`]. The test of the length is that of `View::len_in`. A leaf.
fn typed_read(a: &mut Asm) {
    let slot = |i: u32| SLOTS_AT as u32 + 8 * i;
    let no = a.label();
    a.ubfx(3, 1, 0, 48);
    a.ldrw(9, 3, HEAD_BITS);
    a.imm(10, u64::from((F_KIND | F_HOST) << 8));
    a.andw(9, 9, 10);
    a.imm(10, u64::from(K_TYPED << KIND_SHIFT << 8));
    a.cmpw(9, 10);
    a.bc(Cond::Ne, no);
    a.ldr(4, 3, slot(2)); // the length
    a.lsri(9, 4, 48);
    a.cmpw(9, TINT);
    a.bc(Cond::Ne, no);
    a.cmpw(2, 4);
    a.bc(Cond::Hs, no);
    a.ldrw(9, 3, slot(3)); // the element type
    a.subiw(9, 9, crate::bi_typed::Element::U8 as u32);
    a.cmpiw(9, 1);
    a.bc(Cond::Hi, no);
    a.ldr(5, 3, slot(0)); // the buffer
    a.ubfx(5, 5, 0, 48);
    a.ldr(6, 5, slot(0)); // its bytes
    a.lsri(9, 6, 48);
    a.imm(10, u64::from(T_OBJECT));
    a.cmpw(9, 10);
    a.bc(Cond::Ne, no);
    a.ubfx(6, 6, 0, 48);
    a.ldrw(9, 6, HEAD_BITS);
    a.ubfx(9, 9, 0, 8);
    a.cmpiw(9, Layout::Blob as u32);
    a.bc(Cond::Ne, no);
    a.ldrw(7, 5, slot(1)); // the length of the buffer
    a.ldrw(8, 3, slot(1)); // the offset of the view
    a.addw(9, 8, 4); // both are below 2^31
    a.cmpw(9, 7);
    a.bc(Cond::Hi, no);
    a.addw(8, 8, 2);
    a.addi(6, 6, blob::WORDS_AT as u32);
    a.ldrb(0, 6, 8);
    a.orr(0, 0, INT);
    a.ret();
    a.bind(no);
    a.imm(0, BAIL);
    a.ret();
}

struct Compiler<'a> {
    a: &'a mut Asm,
    b: Rest<'a>,
    code: &'a Code,
    ci: usize,
    /// The offset of the first word in the region.
    start: usize,
    stubs: Stubs,
    /// Where the exits of this code meet: `x0` holds the pc.
    leave: Label,
}

struct Rest<'a> {
    slow: &'a mut Vec<(Label, Slow)>,
    returns: &'a mut Vec<(usize, Label)>,
    at: &'a [Label],
    last_exit: &'a mut Option<(u32, Label)>,
}

/// Can this code run as machine code? Generators and `async` functions keep their frame in the heap, and a stub is replaced at its first run.
pub(super) fn can(code: &Code) -> bool {
    code.gen_kind == 0 && u32::from(code.nregs) <= MAX_REGS && !matches!(decode(&code.words, 0), Ok((Ins { op: Op::Lazy, .. }, _)) | Err(_))
}

/// Compile `code`, number `ci`, for the offset `start` of the region. The words are in `b.a`. `None`: the code is too long for the branches.
pub(super) fn compile(b: &mut Buffers, stubs: Stubs, start: usize, ci: usize, code: &Code) -> Option<Made> {
    let n = code.words.len();
    let Buffers { a, slow, returns, entries, target, at, last_exit, skip } = b;
    a.clear();
    slow.clear();
    returns.clear();
    entries.clear();
    at.clear();
    *last_exit = None;
    target.clear();
    target.resize(n + 1, false);
    target[0] = true;
    // The verifier accepted the code, so each decode gives an instruction.
    let ins = |pc: usize| decode(&code.words, pc).expect("verified code");
    let mut pc = 0;
    while pc < n {
        let (i, len) = ins(pc);
        if i.op == Op::JmpBack {
            target[i.target(pc, len).expect("a jump") as usize] = true;
        }
        pc += len;
    }
    at.extend((0..=n).map(|_| a.label()));
    let leave = a.label();
    let mut c = Compiler { a, b: Rest { slow, returns, at, last_exit }, code, ci, start, stubs, leave };
    let (mut pc, mut count) = (0, 0);
    while pc < n {
        let (i, len) = ins(pc);
        let l = c.b.at[pc];
        c.a.bind(l);
        if target[pc] {
            entries.push((pc as u32, l));
        }
        let skipped = skip.is_some_and(|(k, n)| count % n == k);
        if skipped || !c.op(i, pc, pc + len) {
            let l = c.exit(pc as u32);
            c.a.b(l);
        }
        (pc, count) = (pc + len, count + 1);
    }
    let end = c.b.at[n];
    c.a.bind(end);
    c.slow_paths();
    let leave = c.leave;
    c.a.bind(leave);
    c.a.imm(1, ci as u64);
    let to_exit = stubs.exit as isize - (start + c.a.here()) as isize;
    c.a.b_by(to_exit, false);
    if !c.a.link() {
        return None;
    }
    let offset = |a: &Asm, l: Label| (start + 4 * a.place(l)) as u32;
    let entries = b.entries.iter().map(|&(pc, l)| Entry { pc, at: offset(&b.a, l) }).collect();
    for &(w, l) in &b.returns {
        let to = offset(&b.a, l);
        b.a.patch_high(w, to);
    }
    Some(Made { entries, direct: code.flags & (CF_ARGS | CF_REST) == 0 })
}

impl Compiler<'_> {
    fn get(&mut self, t: u32, r: u32) {
        self.a.ldr(t, REGS, r * 8);
    }

    fn set(&mut self, t: u32, r: u32) {
        self.a.str(t, REGS, r * 8);
    }

    /// The label of the exit at `pc`: the interpreter runs this op again from its start, so nothing of it may be done yet.
    fn exit(&mut self, pc: u32) -> Label {
        if let Some((at, l)) = *self.b.last_exit && at == pc {
            return l;
        }
        let l = self.a.label();
        *self.b.last_exit = Some((pc, l));
        self.b.slow.push((l, Slow::Exit { pc }));
        l
    }

    /// The labels of a slow path and of the place where it comes back (the caller binds that one).
    fn slow(&mut self, f: impl FnOnce(Label) -> Slow) -> (Label, Label) {
        let (l, back) = (self.a.label(), self.a.label());
        self.b.slow.push((l, f(back)));
        (l, back)
    }

    /// Go to `no` when `r` holds no object. Uses w9 and w17.
    fn object(&mut self, r: u32, no: Label) {
        self.a.lsri(9, r, 48);
        self.cmp_tag(9, T_OBJECT);
        self.a.bc(Cond::Ne, no);
    }

    /// Compare the tag in `t` with the int tag. A double is below it.
    fn cmp_tag(&mut self, t: u32, tag: u32) {
        self.a.subw(17, t, TINT);
        self.a.cmpiw(17, tag - T_INT);
    }

    /// `w9` = the tag of `r`, and the flags of its compare with the int tag: `Eq` for an int, `Lo` for a double.
    fn int_flags(&mut self, r: u32) {
        self.a.lsri(9, r, 48);
        self.a.cmpw(9, TINT);
    }

    /// Make the number in `r` an int of 32 bits (`ToInt32`). Leaves for a value that is no number.
    fn to_int(&mut self, r: u32, pc: u32) {
        let (slow, back) = self.slow(|back| Slow::ToInt { r, pc, back });
        self.int_flags(r);
        self.a.bc(Cond::Ne, slow);
        self.a.bind(back);
    }

    /// The low word of `r` as an int value.
    fn box_int(&mut self, r: u32) {
        self.a.movw(r, r);
        self.a.orr(r, r, INT);
    }

    /// Go to `yes` when x0 === x1, else to `no`.
    fn same(&mut self, yes: Label, no: Label) {
        let (slow, back) = self.slow(|back| Slow::Same { back });
        let (differ, int) = (self.a.label(), self.a.label());
        self.a.lsri(9, 0, 48);
        self.a.cmp(0, 1);
        self.a.bc(Cond::Ne, differ);
        self.a.cmpw(9, TINT); // the same bits are the same value, except for a NaN
        self.a.bc(Cond::Hs, yes);
        self.a.b(slow);
        self.a.bind(differ);
        self.cmp_tag(9, T_OBJECT);
        self.a.bc(Cond::Eq, no);
        self.a.cmpiw(17, T_SPECIAL - T_INT);
        self.a.bc(Cond::Eq, no);
        self.a.bc(Cond::Lo, int);
        self.a.b(slow);
        self.a.bind(int);
        self.int_flags(1);
        self.a.bc(Cond::Eq, no);
        self.a.b(slow);
        self.a.bind(back);
        self.a.cbnzw(0, yes);
        self.a.b(no);
    }

    /// Write the template of `i`. `false`: the op has none, and nothing was written.
    fn op(&mut self, i: Ins, pc: usize, next: usize) -> bool {
        let p = pc as u32;
        let to = i.target(pc, next - pc).map(|t| self.b.at[t as usize]);
        match i.op {
            Op::LoadI => self.constant(i.a, Value::int(i.b as i32)),
            Op::LoadTrue => self.constant(i.a, Value::TRUE),
            Op::LoadFalse => self.constant(i.a, Value::FALSE),
            Op::LoadNull => self.constant(i.a, Value::NULL),
            Op::LoadUndef => self.set(UNDEF, i.a),
            Op::Mov => {
                self.get(0, i.b);
                self.set(0, i.a);
            }
            Op::GetCtx if i.b <= MAX_HOPS && i.c < MAX_SLOT => {
                self.a.ldur(1, REGS, rec(2));
                self.a.ubfx(1, 1, 0, 48);
                for _ in 0..i.b {
                    self.a.ldr(1, 1, HEAD);
                    self.a.ubfx(1, 1, 0, 48);
                }
                self.a.ldr(0, 1, HEAD + 8 * (1 + i.c));
                self.set(0, i.a);
            }
            Op::GetGlobal => {
                let out = self.exit(p);
                self.a.addi(10, CACHES, i.b * 16);
                self.a.ldrw(9, 10, offset_of!(Cache, shape) as u32);
                self.a.ldrw(11, WATCH, 0);
                self.a.cmpw(9, 11);
                self.a.bc(Cond::Ne, out);
                self.a.ldur(10, 10, offset_of!(Cache, loc) as i32);
                self.a.ldr(0, 10, 0);
                self.set(0, i.a);
            }
            Op::GetField => self.field(i, p),
            Op::GetElem | Op::GetElemI => self.elem(i, p),
            Op::BitXor | Op::BitAnd | Op::BitOr | Op::BitAndI | Op::BitOrI | Op::UShrI | Op::ShrI | Op::ShlI => self.bits(i, p),
            Op::Inc | Op::Dec => {
                let up = i.op == Op::Inc;
                let (slow, back) = self.slow(|back| Slow::Step { dst: i.a, up, pc: p, back });
                self.get(0, i.b);
                self.int_flags(0);
                self.a.bc(Cond::Ne, slow);
                self.a.step_flags(1, 0, up);
                self.a.bc(Cond::Vs, slow);
                self.a.orr(0, 1, INT);
                self.set(0, i.a);
                self.a.bind(back);
            }
            Op::ToNumeric => {
                let out = self.exit(p);
                self.get(0, i.b);
                self.int_flags(0);
                self.a.bc(Cond::Hi, out);
                self.set(0, i.a);
            }
            Op::JmpIf | Op::JmpIfNot => {
                let (slow, back) = self.slow(|back| Slow::Truthy { back });
                self.get(0, i.a);
                self.int_flags(0);
                self.a.bc(Cond::Eq, back); // the low word of an int decides
                self.cmp_tag(9, T_SPECIAL);
                self.a.bc(Cond::Ne, slow);
                self.a.cmpiw(0, Value::TRUE.bits() as u32);
                self.a.cset_eq(0);
                self.a.bind(back);
                let to = to.expect("a jump");
                if i.op == Op::JmpIf { self.a.cbnzw(0, to) } else { self.a.cbzw(0, to) }
            }
            Op::JnLt => {
                let (slow, back) = self.slow(|back| Slow::Less { pc: p, back });
                let (to, over) = (to.expect("a jump"), self.a.label());
                self.get(0, i.a);
                self.get(1, i.b);
                self.int_flags(0);
                self.a.bc(Cond::Ne, slow);
                self.int_flags(1);
                self.a.bc(Cond::Ne, slow);
                self.a.cmpw(0, 1);
                self.a.bc(Cond::Ge, to);
                self.a.b(over);
                self.a.bind(back); // w0 = a < b
                self.a.cbzw(0, to);
                self.a.bind(over);
            }
            Op::JSEq | Op::JSNe => {
                let (to, next) = (to.expect("a jump"), self.b.at[next]);
                self.get(0, i.a);
                self.get(1, i.b);
                if i.op == Op::JSEq { self.same(to, next) } else { self.same(next, to) }
            }
            Op::StrictEq | Op::StrictNe => {
                let (yes, no, done) = (self.a.label(), self.a.label(), self.a.label());
                let eq = i.op == Op::StrictEq;
                self.get(0, i.b);
                self.get(1, i.c);
                self.same(yes, no);
                self.a.bind(yes);
                self.a.imm(0, Value::bool(eq).bits());
                self.a.b(done);
                self.a.bind(no);
                self.a.imm(0, Value::bool(!eq).bits());
                self.a.bind(done);
                self.set(0, i.a);
            }
            Op::Jmp => self.a.b(to.expect("a jump")),
            Op::JmpBack => {
                let out = self.exit(p);
                self.a.ldr(9, FUEL, 0);
                self.a.cbz(9, out);
                self.a.subi(9, 9, 1);
                self.a.str(9, FUEL, 0);
                self.a.b(to.expect("a jump"));
            }
            Op::Ret | Op::RetUndef => {
                let out = self.exit(p);
                if i.op == Op::Ret { self.get(0, i.a) } else { self.a.mov(0, UNDEF) }
                // A frame that machine code made has the return offset in the high half of the word; one of the interpreter has the int tag.
                self.a.ldur(9, REGS, rec(4));
                self.a.lsri(9, 9, 32);
                self.a.imm(10, u64::from(T_INT) << 16);
                self.a.cmpw(9, 10);
                self.a.bc(Cond::Hs, out);
                self.a.add(9, BASE, 9, 0);
                self.a.br(9);
            }
            Op::Call | Op::CallU if i.c <= MAX_ARGS => self.call(i, p, next as u32),
            _ => return false,
        }
        true
    }

    fn constant(&mut self, dst: u32, v: Value) {
        self.a.imm(0, v.bits());
        self.set(0, dst);
    }

    /// The own-property entry of the site, as `get_field!` reads it.
    fn field(&mut self, i: Ins, pc: u32) {
        let (slow, back) = self.slow(|back| Slow::Field { dst: i.a, site: i.c, pc, back });
        self.get(1, i.b);
        self.object(1, slow);
        self.a.ubfx(2, 1, 0, 48);
        self.a.addi(10, CACHES, i.c * 16);
        self.a.ldrw(9, 2, 0); // the shape
        self.a.ldrw(11, 10, offset_of!(Cache, shape) as u32);
        self.a.cmpw(9, 11);
        self.a.bc(Cond::Ne, slow);
        self.a.ldrw(11, 10, offset_of!(Cache, loc) as u32);
        self.a.lsriw(12, 11, 9);
        self.a.cbnzw(12, slow); // the slot is in the overflow record
        self.a.ldrx(0, 2, 11, false);
        self.set(0, i.a);
        self.a.bind(back);
    }

    /// The element of a dense array (`Obj::get_element`).
    fn elem(&mut self, i: Ins, pc: u32) {
        let typed = self.a.label();
        let (slow, back) = self.slow(|back| Slow::Elem { dst: i.a, pc, typed, back });
        self.get(1, i.b);
        if i.op == Op::GetElem { self.get(2, i.c) } else { self.a.imm(2, Value::int(i.c as i32).bits()) }
        self.object(1, slow);
        if i.op == Op::GetElem {
            self.int_flags(2);
            self.a.bc(Cond::Ne, slow);
        }
        self.a.ubfx(3, 1, 0, 48);
        self.a.ldrw(9, 3, HEAD_BITS);
        self.a.ubfx(9, 9, 0, 8);
        self.a.cmpiw(9, Layout::Indexed as u32);
        self.a.bc(Cond::Ne, typed);
        self.a.ldr(3, 3, SLOTS_AT as u32);
        self.object(3, slow);
        self.a.ubfx(3, 3, 0, 48);
        self.a.ldr(9, 3, 0); // the capacity, and above it the bits of the header
        self.a.ubfx(10, 9, 32 + 8 + F_SPARSE.trailing_zeros(), 1);
        self.a.cbnzw(10, slow);
        self.a.cmpw(2, 9); // a negative index is above each capacity
        self.a.bc(Cond::Hs, slow);
        self.a.movw(10, 2);
        self.a.add(3, 3, 10, 3);
        self.a.ldr(0, 3, ELEMS_AT as u32);
        self.a.imm(10, Value::HOLE.bits());
        self.a.cmp(0, 10);
        self.a.bc(Cond::Eq, slow);
        self.set(0, i.a);
        self.a.bind(back);
    }

    fn bits(&mut self, i: Ins, pc: u32) {
        self.get(0, i.b);
        self.to_int(0, pc);
        match i.op {
            Op::BitXor | Op::BitAnd | Op::BitOr => {
                self.get(1, i.c);
                self.to_int(1, pc);
            }
            Op::BitAndI | Op::BitOrI => self.a.imm(1, u64::from(i.c)),
            _ => {}
        }
        let by = i.c & 31;
        match i.op {
            Op::BitXor => self.a.eorw(0, 0, 1),
            Op::BitAnd | Op::BitAndI => self.a.andw(0, 0, 1),
            Op::BitOr | Op::BitOrI => self.a.orrw(0, 0, 1),
            Op::UShrI => self.a.lsriw(0, 0, by),
            Op::ShrI => self.a.asriw(0, 0, by),
            _ => self.a.lsliw(0, 0, by),
        }
        if i.op == Op::UShrI && by == 0 {
            // The result can be above the largest int.
            let (big, done) = (self.a.label(), self.a.label());
            self.a.cmpiw(0, 0);
            self.a.bc(Cond::Lt, big);
            self.box_int(0);
            self.a.b(done);
            self.a.bind(big);
            self.a.ucvtf(0, 0);
            self.a.fmov_from_d(0, 0);
            self.a.bind(done);
        } else {
            self.box_int(0);
        }
        self.set(0, i.a);
    }

    /// A call of a script function that has machine code: the frame of `enter!`, and a jump. The arguments are copied to `argc` registers of the
    /// callee; those past its parameters are dead there (the stack has [`MAX_ARGS`] words to spare, as `ensure!` keeps).
    fn call(&mut self, i: Ins, pc: u32, next: u32) {
        let out = self.exit(pc);
        let (argc, args) = (i.c, if i.op == Op::Call { i.b + 2 } else { i.b + 1 });
        let frame = u32::from(self.code.nregs) * 8;
        self.get(0, i.b);
        self.object(0, out);
        self.a.ubfx(1, 0, 0, 48);
        self.a.ldrw(9, 1, 0);
        self.a.ldrw(10, CX, offset_of!(Ctx, func_shape) as u32);
        self.a.cmpw(9, 10);
        self.a.bc(Cond::Ne, out);
        self.a.ldrw(10, CX, offset_of!(Ctx, loc_code) as u32);
        self.a.ldrx(2, 1, 10, false);
        self.a.movw(2, 2); // the number of the code
        self.a.ldrw(10, CX, offset_of!(Ctx, loc_ctx) as u32);
        self.a.ldrx(3, 1, 10, false); // the context
        self.a.ldr(9, CX, offset_of!(Ctx, fbs_len) as u32);
        self.a.cmp(2, 9);
        self.a.bc(Cond::Hs, out);
        self.a.ldrx(4, FBS, 2, true);
        self.a.cbz(4, out);
        self.a.ldr(4, 4, offset_of!(Feedback, jit) as u32);
        self.a.cbz(4, out);
        self.a.ldr(5, 4, offset_of!(super::Attached, call) as u32);
        self.a.cbz(5, out);
        self.a.ldrw(6, 4, offset_of!(super::Attached, nregs) as u32);
        self.a.addi(7, REGS, frame); // the record
        self.a.add(8, 7, 6, 3);
        self.a.addi(8, 8, RECORD + 8 * MAX_ARGS);
        self.a.ldr(9, CX, offset_of!(Ctx, stack_end) as u32);
        self.a.cmp(8, 9);
        self.a.bc(Cond::Hi, out);
        // Nothing can leave from here on.
        self.a.str(0, 7, 0);
        if i.op == Op::Call { self.get(9, i.b + 1) } else { self.a.mov(9, UNDEF) }
        self.a.str(9, 7, 8);
        self.a.str(3, 7, 16);
        self.a.imm(9, Value::int(pc as i32).bits());
        self.a.str(9, 7, 24);
        let ret = self.a.label();
        self.a.movz(9, next as u16, 0);
        self.a.movk(9, (next >> 16) as u16, 1);
        self.b.returns.push((self.a.words.len(), ret));
        self.a.movk(9, 0, 2);
        self.a.movk(9, 0, 3);
        self.a.str(9, 7, 32);
        self.a.imm(9, Value::int(self.ci as i32).bits());
        self.a.str(9, 7, 40);
        self.a.str(INT, 7, 48);
        self.a.imm(9, Value::int(i.a as i32).bits());
        self.a.str(9, 7, 56);
        self.a.str(UNDEF, 7, 64);
        self.a.str(UNDEF, 7, 72);
        for k in 0..argc {
            self.get(9, args + k);
            self.a.str(9, 7, RECORD + 8 * k);
        }
        self.a.addi(REGS, 7, RECORD);
        // The parameters with no argument are `undefined`.
        self.a.ldrw(6, 4, offset_of!(super::Attached, nparams) as u32);
        let (more, full) = (self.a.label(), self.a.label());
        self.a.imm(9, u64::from(argc));
        self.a.bind(more);
        self.a.cmpw(9, 6);
        self.a.bc(Cond::Hs, full);
        self.a.add(10, REGS, 9, 3);
        self.a.str(UNDEF, 10, 0);
        self.a.addi(9, 9, 1);
        self.a.b(more);
        self.a.bind(full);
        self.a.ldr(CACHES, 4, offset_of!(super::Attached, caches) as u32);
        self.a.br(5);
        // The callee comes back here with the value in x0 and its own frame in REGS.
        self.a.bind(ret);
        self.a.subi(REGS, REGS, RECORD + frame);
        self.a.imm(4, self.ci as u64);
        self.a.ldrx(4, FBS, 4, true);
        self.a.ldr(4, 4, offset_of!(Feedback, jit) as u32);
        self.a.ldr(CACHES, 4, offset_of!(super::Attached, caches) as u32);
        self.set(0, i.a);
    }

    /// Call the helper at `f` with the context in x0 and `(code, pc)` in x3. Go out when it gives [`BAIL`].
    fn helper(&mut self, f: usize, pc: u32) {
        self.a.str(REGS, CX, offset_of!(Ctx, regs) as u32);
        self.a.mov(0, CX);
        self.a.imm(3, (self.ci as u64) << 32 | u64::from(pc));
        self.plain(f);
        let ok = self.a.label();
        self.a.imm(9, BAIL);
        self.a.cmp(0, 9);
        self.a.bc(Cond::Ne, ok);
        self.leave(pc);
        self.a.bind(ok);
    }

    fn plain(&mut self, f: usize) {
        self.a.imm(16, f as u64);
        self.a.blr(16);
    }

    fn leave(&mut self, pc: u32) {
        self.a.imm(0, u64::from(pc));
        let l = self.leave;
        self.a.b(l);
    }

    fn slow_paths(&mut self) {
        for k in 0..self.b.slow.len() {
            let (l, s) = std::mem::replace(&mut self.b.slow[k], (self.leave, Slow::Exit { pc: 0 }));
            self.a.bind(l);
            match s {
                Slow::Exit { pc } => self.leave(pc),
                Slow::Field { dst, site, pc, back } => {
                    self.a.imm(2, u64::from(site));
                    self.helper(h::get_field as *const () as usize, pc);
                    self.set(0, dst);
                    self.a.b(back);
                }
                Slow::Elem { dst, pc, typed, back } => {
                    let (other, done) = (self.a.label(), self.a.label());
                    self.a.b(other);
                    self.a.bind(typed);
                    let by = self.stubs.typed as isize - (self.start + self.a.here()) as isize;
                    self.a.b_by(by, true);
                    self.a.imm(9, BAIL);
                    self.a.cmp(0, 9);
                    self.a.bc(Cond::Ne, done);
                    self.a.bind(other);
                    self.helper(h::get_elem as *const () as usize, pc);
                    self.a.bind(done);
                    self.set(0, dst);
                    self.a.b(back);
                }
                Slow::ToInt { r, pc, back } => {
                    let other = self.a.label();
                    self.a.bc(Cond::Hi, other);
                    self.a.fmov_to_d(0, r);
                    self.a.fjcvtzs(r, 0);
                    self.a.b(back);
                    self.a.bind(other);
                    self.leave(pc);
                }
                Slow::Truthy { back } => {
                    self.plain(h::truthy as *const () as usize);
                    self.a.b(back);
                }
                Slow::Same { back } => {
                    self.a.mov(2, 1);
                    self.a.mov(1, 0);
                    self.a.mov(0, CX);
                    self.plain(h::same as *const () as usize);
                    self.a.b(back);
                }
                Slow::Less { pc, back } => {
                    self.plain(h::less as *const () as usize);
                    self.a.cmpiw(0, h::NOT_NUMBERS as u32);
                    self.a.bc(Cond::Ne, back);
                    self.leave(pc);
                }
                Slow::Step { dst, up, pc, back } => {
                    let ok = self.a.label();
                    self.a.imm(1, u64::from(up));
                    self.plain(h::step as *const () as usize);
                    self.a.imm(9, BAIL);
                    self.a.cmp(0, 9);
                    self.a.bc(Cond::Ne, ok);
                    self.leave(pc);
                    self.a.bind(ok);
                    self.set(0, dst);
                    self.a.b(back);
                }
            }
        }
    }
}
