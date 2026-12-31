//! The arm64 instructions that the templates use (`docs/internal/design-jit.md` 6.8). A register is a number from 0 to 30; 31 is the zero register,
//! or the stack pointer in an address. The forms that end in `w` work on 32 bits and clear the high half of the result.
//! `jit/asm_tests.rs` compares the words with those of the system assembler.

/// A place in the code, bound with [`Asm::bind`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Label(usize);

/// The condition codes that the templates use.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(super) enum Cond {
    Eq = 0,
    Ne = 1,
    /// Unsigned `>=`.
    Hs = 2,
    /// Unsigned `<`.
    Lo = 3,
    /// Signed overflow.
    Vs = 6,
    /// Unsigned `>`.
    Hi = 8,
    /// Signed `>=`.
    Ge = 10,
    /// Signed `<`.
    Lt = 11,
}

const OPEN: u32 = u32::MAX;
/// The zero register and, in an address, the stack pointer.
pub(super) const ZR: u32 = 31;

#[derive(Default)]
pub(super) struct Asm {
    pub(super) words: Vec<u32>,
    at: Vec<u32>,
    /// The branches to patch: the word, the label, and is the offset the 26-bit form (else 19 bits at bit 5)?
    jumps: Vec<(u32, Label, bool)>,
}

impl Asm {
    /// Empty, with the buffers kept.
    pub(super) fn clear(&mut self) {
        self.words.clear();
        self.at.clear();
        self.jumps.clear();
    }

    pub(super) fn label(&mut self) -> Label {
        self.at.push(OPEN);
        Label(self.at.len() - 1)
    }

    pub(super) fn bind(&mut self, l: Label) {
        debug_assert_eq!(self.at[l.0], OPEN, "a label is bound once");
        self.at[l.0] = self.words.len() as u32;
    }

    /// The word where `l` is bound.
    pub(super) fn place(&self, l: Label) -> usize {
        let at = self.at[l.0];
        assert!(at != OPEN, "a label is not bound");
        at as usize
    }

    /// The byte offset of the next instruction.
    pub(super) fn here(&self) -> usize {
        self.words.len() * 4
    }

    fn put(&mut self, w: u32) {
        self.words.push(w);
    }

    // Branches.
    pub(super) fn b(&mut self, l: Label) {
        self.jumps.push((self.words.len() as u32, l, true));
        self.put(0x1400_0000);
    }
    pub(super) fn bc(&mut self, c: Cond, l: Label) {
        self.jumps.push((self.words.len() as u32, l, false));
        self.put(0x5400_0000 | c as u32);
    }
    pub(super) fn cbz(&mut self, t: u32, l: Label) {
        self.jumps.push((self.words.len() as u32, l, false));
        self.put(0xB400_0000 | t);
    }
    pub(super) fn cbzw(&mut self, t: u32, l: Label) {
        self.jumps.push((self.words.len() as u32, l, false));
        self.put(0x3400_0000 | t);
    }
    pub(super) fn cbnzw(&mut self, t: u32, l: Label) {
        self.jumps.push((self.words.len() as u32, l, false));
        self.put(0x3500_0000 | t);
    }
    /// `b` or `bl` to code `delta` bytes from this instruction.
    pub(super) fn b_by(&mut self, delta: isize, link: bool) {
        assert!(delta % 4 == 0 && (-(1 << 27)..1 << 27).contains(&delta));
        self.put(0x1400_0000 | u32::from(link) << 31 | (delta / 4) as u32 & 0x3FF_FFFF);
    }
    pub(super) fn br(&mut self, n: u32) {
        self.put(0xD61F_0000 | n << 5);
    }
    pub(super) fn blr(&mut self, n: u32) {
        self.put(0xD63F_0000 | n << 5);
    }
    pub(super) fn ret(&mut self) {
        self.put(0xD65F_03C0);
    }

    /// Write the offsets of the branches to labels. `false`: a branch does not reach its label (1 MiB for a conditional one).
    #[must_use]
    pub(super) fn link(&mut self) -> bool {
        for i in 0..self.jumps.len() {
            let (at, l, long) = self.jumps[i];
            let d = self.place(l) as i64 - i64::from(at);
            let bits = if long { 26 } else { 19 };
            if !(-(1i64 << (bits - 1))..1 << (bits - 1)).contains(&d) {
                return false;
            }
            let field = d as u32 & ((1 << bits) - 1);
            self.words[at as usize] |= if long { field } else { field << 5 };
        }
        true
    }

    // Moves and constants.
    pub(super) fn mov(&mut self, d: u32, m: u32) {
        self.put(0xAA00_03E0 | m << 16 | d);
    }
    pub(super) fn movw(&mut self, d: u32, m: u32) {
        self.put(0x2A00_03E0 | m << 16 | d);
    }
    /// The 16 bits `v` at half word `h`; the other bits are 0 (`movz`) or stay (`movk`).
    pub(super) fn movz(&mut self, d: u32, v: u16, h: u32) {
        self.put(0xD280_0000 | h << 21 | u32::from(v) << 5 | d);
    }
    pub(super) fn movk(&mut self, d: u32, v: u16, h: u32) {
        self.put(0xF280_0000 | h << 21 | u32::from(v) << 5 | d);
    }
    pub(super) fn imm(&mut self, d: u32, v: u64) {
        let mut first = true;
        for h in 0..4 {
            let part = (v >> (16 * h)) as u16;
            if part != 0 {
                if first { self.movz(d, part, h) } else { self.movk(d, part, h) }
                first = false;
            }
        }
        if first {
            self.movz(d, 0, 0);
        }
    }
    /// Fill the zero half words `h` and `h + 1` of the four-word constant at `at` with `v`.
    pub(super) fn patch_high(&mut self, at: usize, v: u32) {
        self.words[at] |= (v & 0xFFFF) << 5;
        self.words[at + 1] |= (v >> 16) << 5;
    }

    // Memory. An offset is in bytes.
    fn scaled(off: u32, size: u32) -> u32 {
        assert!(off.is_multiple_of(size) && off / size < 4096, "an offset does not fit");
        off / size << 10
    }
    pub(super) fn ldr(&mut self, t: u32, n: u32, off: u32) {
        self.put(0xF940_0000 | Self::scaled(off, 8) | n << 5 | t);
    }
    pub(super) fn str(&mut self, t: u32, n: u32, off: u32) {
        self.put(0xF900_0000 | Self::scaled(off, 8) | n << 5 | t);
    }
    pub(super) fn ldrw(&mut self, t: u32, n: u32, off: u32) {
        self.put(0xB940_0000 | Self::scaled(off, 4) | n << 5 | t);
    }
    pub(super) fn strw(&mut self, t: u32, n: u32, off: u32) {
        self.put(0xB900_0000 | Self::scaled(off, 4) | n << 5 | t);
    }
    /// `ldr xt, [xn, #off]` with no scale: -256 to 255.
    pub(super) fn ldur(&mut self, t: u32, n: u32, off: i32) {
        assert!((-256..256).contains(&off));
        self.put(0xF840_0000 | (off as u32 & 511) << 12 | n << 5 | t);
    }
    /// `ldr xt, [xn, xm]`, or with `lsl #3` on `xm`.
    pub(super) fn ldrx(&mut self, t: u32, n: u32, m: u32, times8: bool) {
        self.put(0xF860_6800 | u32::from(times8) << 12 | m << 16 | n << 5 | t);
    }
    /// `ldrb wt, [xn, xm]`.
    pub(super) fn ldrb(&mut self, t: u32, n: u32, m: u32) {
        self.put(0x3860_6800 | m << 16 | n << 5 | t);
    }
    /// Store the pair at `[sp, #8 * slot]`.
    pub(super) fn stp_sp(&mut self, t: u32, t2: u32, slot: u32) {
        self.put(0xA900_0000 | slot << 15 | t2 << 10 | ZR << 5 | t);
    }
    pub(super) fn ldp_sp(&mut self, t: u32, t2: u32, slot: u32) {
        self.put(0xA940_0000 | slot << 15 | t2 << 10 | ZR << 5 | t);
    }
    /// Move the stack pointer down by `8 * slots` and store the pair there; the reverse.
    pub(super) fn push_sp(&mut self, t: u32, t2: u32, slots: u32) {
        self.put(0xA980_0000 | (slots.wrapping_neg() & 127) << 15 | t2 << 10 | ZR << 5 | t);
    }
    pub(super) fn pop_sp(&mut self, t: u32, t2: u32, slots: u32) {
        self.put(0xA8C0_0000 | slots << 15 | t2 << 10 | ZR << 5 | t);
    }

    // Integer math.
    pub(super) fn add(&mut self, d: u32, n: u32, m: u32, lsl: u32) {
        self.put(0x8B00_0000 | m << 16 | lsl << 10 | n << 5 | d);
    }
    pub(super) fn addw(&mut self, d: u32, n: u32, m: u32) {
        self.put(0x0B00_0000 | m << 16 | n << 5 | d);
    }
    pub(super) fn subw(&mut self, d: u32, n: u32, m: u32) {
        self.put(0x4B00_0000 | m << 16 | n << 5 | d);
    }
    fn math_i(&mut self, op: u32, d: u32, n: u32, i: u32) {
        assert!(i < 1 << 24);
        let mut n = n;
        if i > 4095 {
            self.put(op | 1 << 22 | (i >> 12) << 10 | n << 5 | d);
            n = d;
        }
        if i < 4096 || i & 4095 != 0 {
            self.put(op | (i & 4095) << 10 | n << 5 | d);
        }
    }
    pub(super) fn addi(&mut self, d: u32, n: u32, i: u32) {
        self.math_i(0x9100_0000, d, n, i);
    }
    pub(super) fn subi(&mut self, d: u32, n: u32, i: u32) {
        self.math_i(0xD100_0000, d, n, i);
    }
    pub(super) fn subiw(&mut self, d: u32, n: u32, i: u32) {
        assert!(i < 4096);
        self.put(0x5100_0000 | i << 10 | n << 5 | d);
    }
    /// `d = n + 1` or `n - 1` on 32 bits, with the flags.
    pub(super) fn step_flags(&mut self, d: u32, n: u32, up: bool) {
        self.put(if up { 0x3100_0400 } else { 0x7100_0400 } | n << 5 | d);
    }
    pub(super) fn cmp(&mut self, n: u32, m: u32) {
        self.put(0xEB00_001F | m << 16 | n << 5);
    }
    pub(super) fn cmpw(&mut self, n: u32, m: u32) {
        self.put(0x6B00_001F | m << 16 | n << 5);
    }
    pub(super) fn cmpiw(&mut self, n: u32, i: u32) {
        assert!(i < 4096);
        self.put(0x7100_001F | i << 10 | n << 5);
    }
    pub(super) fn cset_eq(&mut self, d: u32) {
        self.put(0x1A9F_17E0 | d);
    }

    // Bits.
    pub(super) fn orr(&mut self, d: u32, n: u32, m: u32) {
        self.put(0xAA00_0000 | m << 16 | n << 5 | d);
    }
    pub(super) fn andw(&mut self, d: u32, n: u32, m: u32) {
        self.put(0x0A00_0000 | m << 16 | n << 5 | d);
    }
    pub(super) fn orrw(&mut self, d: u32, n: u32, m: u32) {
        self.put(0x2A00_0000 | m << 16 | n << 5 | d);
    }
    pub(super) fn eorw(&mut self, d: u32, n: u32, m: u32) {
        self.put(0x4A00_0000 | m << 16 | n << 5 | d);
    }
    pub(super) fn lsri(&mut self, d: u32, n: u32, by: u32) {
        assert!(by < 64);
        self.put(0xD340_FC00 | by << 16 | n << 5 | d);
    }
    pub(super) fn lsriw(&mut self, d: u32, n: u32, by: u32) {
        assert!(by < 32);
        self.put(0x5300_7C00 | by << 16 | n << 5 | d);
    }
    pub(super) fn asriw(&mut self, d: u32, n: u32, by: u32) {
        assert!(by < 32);
        self.put(0x1300_7C00 | by << 16 | n << 5 | d);
    }
    pub(super) fn lsliw(&mut self, d: u32, n: u32, by: u32) {
        assert!(by < 32);
        self.put(0x5300_0000 | (32 - by & 31) << 16 | (31 - by) << 10 | n << 5 | d);
    }
    /// `d = (n >> lsb) & ((1 << width) - 1)`.
    pub(super) fn ubfx(&mut self, d: u32, n: u32, lsb: u32, width: u32) {
        assert!(width > 0 && lsb + width <= 64);
        self.put(0xD340_0000 | lsb << 16 | (lsb + width - 1) << 10 | n << 5 | d);
    }

    // Doubles.
    pub(super) fn fmov_to_d(&mut self, d: u32, n: u32) {
        self.put(0x9E67_0000 | n << 5 | d);
    }
    pub(super) fn fmov_from_d(&mut self, d: u32, n: u32) {
        self.put(0x9E66_0000 | n << 5 | d);
    }
    /// The 32-bit unsigned integer `wn` as a double.
    pub(super) fn ucvtf(&mut self, d: u32, n: u32) {
        self.put(0x1E63_0000 | n << 5 | d);
    }
    /// `ToInt32` of a double, as JavaScript defines it.
    pub(super) fn fjcvtzs(&mut self, d: u32, n: u32) {
        self.put(0x1E7E_0000 | n << 5 | d);
    }
}
