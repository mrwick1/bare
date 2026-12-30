//! The pictures of a lossy WebP: one key frame of VP8 (RFC 6386).
//!
//! The frame is made in three full planes. A plane has one more row on top and one more column on the left with the numbers that the prediction reads
//! at the edges of the picture (127 above, 129 on the left), so no block needs a copy of its border. The loop filter runs after the last block, as
//! the prediction reads pixels that are not filtered. It works on the 8 or 16 places of an edge at once, with the saturated 8 bit steps of the
//! RFC: the compiler makes vector code of each loop. The colors are made row by row (`Frame::rows`), so a reader that wants a small picture never
//! holds the large one.

use crate::vp8_tables::{AC_QUANT, DC_QUANT, MODE_PROBS, Probs, START_PROBS, UPDATE_PROBS};

/// The boolean decoder (section 7). `range` is one less than in the RFC.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    value: u64,
    /// The bits of `value` that no one read yet, less 8.
    left: i32,
    range: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Bits { data, at: 0, value: 0, left: -8, range: 254 }
    }

    #[inline(never)]
    fn fill(&mut self) {
        if let Some(b) = self.data.get(self.at..self.at + 8) {
            self.value = self.value << 56 | u64::from_be_bytes(b.try_into().unwrap()) >> 8;
            self.left += 56;
            self.at += 7;
        } else {
            self.value = self.value << 8 | u64::from(self.data.get(self.at).copied().unwrap_or(0));
            self.left += 8;
            self.at += 1;
        }
    }

    /// Did the reader need more bytes than there are? One byte after the end reads as 0, as in libwebp.
    fn ended(&self) -> bool {
        self.at > self.data.len() + 1
    }

    #[inline(always)]
    fn bit(&mut self, prob: u8) -> bool {
        if self.left < 0 {
            self.fill();
        }
        let split = self.range * u32::from(prob) >> 8;
        let one = (self.value >> self.left) as u32 > split;
        let range = if one {
            self.value -= u64::from(split + 1) << self.left;
            self.range - split
        } else {
            split + 1
        };
        // `range` is 1 to 255: move its top bit to bit 7.
        let shift = range.leading_zeros() as i32 - 24;
        self.left -= shift;
        self.range = (range << shift) - 1;
        one
    }

    fn flag(&mut self) -> bool {
        self.bit(128)
    }

    fn number(&mut self, bits: u32) -> i32 {
        (0..bits).fold(0, |v, _| v << 1 | i32::from(self.flag()))
    }

    /// A number with a sign behind it, when a flag says that there is one, else 0.
    fn signed(&mut self, bits: u32) -> i32 {
        if !self.flag() {
            return 0;
        }
        let v = self.number(bits);
        if self.flag() { -v } else { v }
    }
}

/// The steps of the quantizer: DC and AC for the blocks of Y, of the DC values of Y, and of the colors.
#[derive(Clone, Copy, Default)]
struct Steps {
    y: [i16; 2],
    y2: [i16; 2],
    uv: [i16; 2],
}

/// The limits of the loop filter for one block of 16 by 16.
#[derive(Clone, Copy, Default)]
struct Limits {
    /// 0: no filter.
    level: u8,
    inner: u8,
    hev: u8,
    /// Are the edges between its 4 by 4 blocks filtered?
    inside: bool,
}

/// One color plane, with a border on the top and on the left.
struct Plane {
    px: Vec<u8>,
    stride: usize,
}

impl Plane {
    fn new(w: usize, h: usize) -> Plane {
        let stride = w + 1;
        let mut px = vec![0; stride * (h + 1)];
        px[..stride].fill(127);
        px[stride..].iter_mut().step_by(stride).for_each(|p| *p = 129);
        Plane { px, stride }
    }

    /// The index of a pixel.
    #[inline(always)]
    fn at(&self, x: usize, y: usize) -> usize {
        (y + 1) * self.stride + x + 1
    }

    fn row(&self, y: usize, w: usize) -> &[u8] {
        &self.px[self.at(0, y)..][..w]
    }
}

pub struct Frame {
    pub width: usize,
    pub height: usize,
    y: Plane,
    u: Plane,
    v: Plane,
}

/// The mode of a 4 by 4 block that `MODE_PROBS` counts with.
const DC: u8 = 0;
const TM: u8 = 1;
const VE: u8 = 2;
const HE: u8 = 3;
/// A block of 16 by 16 whose 4 by 4 blocks each have a mode.
const EACH: u8 = 10;

/// Section 12: predict a square block of `N` pixels at `at`. `above` and `left`: is there a block?
#[inline(always)]
fn predict<const N: usize>(p: &mut Plane, at: usize, mode: u8, above: bool, left: bool) {
    let s = p.stride;
    let top: [u8; N] = p.px[at - s..][..N].try_into().unwrap();
    if mode == DC {
        let mut sum = 0;
        if above {
            sum += top.iter().map(|&t| u32::from(t)).sum::<u32>();
        }
        if left {
            sum += (0..N).map(|y| u32::from(p.px[at + y * s - 1])).sum::<u32>();
        }
        let n = N as u32 * (u32::from(above) + u32::from(left));
        let v = if n == 0 { 128 } else { ((sum + n / 2) / n) as u8 };
        (0..N).for_each(|y| p.px[at + y * s..][..N].fill(v));
        return;
    }
    let corner = i16::from(p.px[at - s - 1]);
    for y in 0..N {
        let l = p.px[at + y * s - 1];
        let row: &mut [u8; N] = (&mut p.px[at + y * s..][..N]).try_into().unwrap();
        match mode {
            VE => *row = top,
            HE => *row = [l; N],
            _ => row.iter_mut().zip(top).for_each(|(p, t)| *p = (i16::from(t) + i16::from(l) - corner).clamp(0, 255) as u8),
        }
    }
}

/// Section 12.3: predict a 4 by 4 block. `more`: the 4 pixels after the 4 above it.
#[inline(always)]
fn predict_small(p: &mut Plane, at: usize, mode: u8, more: [u8; 4]) {
    let s = p.stride;
    // The pixels around it: the left column from the bottom up, the corner, and the 8 above.
    let mut e = [0u8; 13];
    (0..4).for_each(|i| e[i] = p.px[at + (3 - i) * s - 1]);
    e[4..9].copy_from_slice(&p.px[at - s - 1..][..5]);
    e[9..].copy_from_slice(&more);
    let two = |i: usize| ((u16::from(e[i]) + u16::from(e[i + 1]) + 1) >> 1) as u8;
    // Around `i`.
    let three = |i: usize| ((u16::from(e[i - 1]) + 2 * u16::from(e[i]) + u16::from(e[i + 1]) + 2) >> 2) as u8;
    let last = |a: u8, b: u8| ((u16::from(a) + 3 * u16::from(b) + 2) >> 2) as u8;
    let rows: [[u8; 4]; 4] = match mode {
        DC => {
            let sum: u16 = e[..4].iter().chain(&e[5..9]).map(|&v| u16::from(v)).sum();
            [[((sum + 4) >> 3) as u8; 4]; 4]
        }
        TM => std::array::from_fn(|y| std::array::from_fn(|x| (i16::from(e[3 - y]) + i16::from(e[5 + x]) - i16::from(e[4])).clamp(0, 255) as u8)),
        VE => [std::array::from_fn(|x| three(5 + x)); 4],
        HE => [[three(3); 4], [three(2); 4], [three(1); 4], [last(e[1], e[0]); 4]],
        // Down to the left.
        4 => std::array::from_fn(|y| std::array::from_fn(|x| if x + y == 6 { last(e[11], e[12]) } else { three(6 + x + y) })),
        // Down to the right.
        5 => std::array::from_fn(|y| std::array::from_fn(|x| three(4 + x - y))),
        // More down than right.
        6 => [
            [two(4), two(5), two(6), two(7)],
            [three(4), three(5), three(6), three(7)],
            [three(3), two(4), two(5), two(6)],
            [three(2), three(4), three(5), three(6)],
        ],
        // More down than left.
        7 => [
            [two(5), two(6), two(7), two(8)],
            [three(6), three(7), three(8), three(9)],
            [two(6), two(7), two(8), three(10)],
            [three(7), three(8), three(9), three(11)],
        ],
        // More right than down.
        8 => [
            [two(3), three(4), three(5), three(6)],
            [two(2), three(3), two(3), three(4)],
            [two(1), three(2), two(2), three(3)],
            [two(0), three(1), two(1), three(2)],
        ],
        // More right than up.
        _ => [
            [two(2), three(2), two(1), three(1)],
            [two(1), three(1), two(0), last(e[1], e[0])],
            [two(0), last(e[1], e[0]), e[0], e[0]],
            [e[0]; 4],
        ],
    };
    rows.iter().enumerate().for_each(|(y, r)| p.px[at + y * s..][..4].copy_from_slice(r));
}

/// Section 14.4: add what a 4 by 4 block of coefficients says to the prediction.
#[inline(always)]
fn add(p: &mut Plane, at: usize, c: &[i16; 16], dc_only: bool) {
    let s = p.stride;
    if dc_only {
        let dc = (c[0].wrapping_add(4)) >> 3;
        for y in 0..4 {
            p.px[at + y * s..][..4].iter_mut().for_each(|p| *p = i16::from(*p).saturating_add(dc).clamp(0, 255) as u8);
        }
        return;
    }
    // sqrt(2) * sin(pi / 8), and sqrt(2) * cos(pi / 8) less 1, in 16 bits. The first one is over the range of `i16`: less 1 too.
    let sin = |v: i16| ((i32::from(v) * (35468 - 65536)) >> 16) as i16;
    let sin = |v: i16| sin(v).wrapping_add(v);
    let cos = |v: i16| (((i32::from(v) * 20091) >> 16) as i16).wrapping_add(v);
    let turn = |r: [[i16; 4]; 4], round: i16| {
        let mut o = [[0i16; 4]; 4];
        for i in 0..4 {
            let (a, b) = (r[0][i].wrapping_add(r[2][i]).wrapping_add(round), r[0][i].wrapping_sub(r[2][i]).wrapping_add(round));
            let (c, d) = (sin(r[1][i]).wrapping_sub(cos(r[3][i])), cos(r[1][i]).wrapping_add(sin(r[3][i])));
            o[0][i] = a.wrapping_add(d);
            o[1][i] = b.wrapping_add(c);
            o[2][i] = b.wrapping_sub(c);
            o[3][i] = a.wrapping_sub(d);
        }
        // Rows to columns.
        std::array::from_fn(|y| std::array::from_fn(|x| o[x][y]))
    };
    let rows: [[i16; 4]; 4] = turn(turn(std::array::from_fn(|y| c[4 * y..][..4].try_into().unwrap()), 0), 4);
    for (y, r) in rows.iter().enumerate() {
        p.px[at + y * s..][..4].iter_mut().zip(r).for_each(|(p, d)| *p = i16::from(*p).saturating_add(d >> 3).clamp(0, 255) as u8);
    }
}

/// Section 14.3: the DC values of the 16 blocks of Y.
fn dc_values(c: &[i16; 16]) -> [i16; 16] {
    let turn = |r: [[i32; 4]; 4], round: i32| {
        let mut o = [[0; 4]; 4];
        for i in 0..4 {
            let (a, b) = (r[0][i] + r[3][i] + round, r[1][i] + r[2][i]);
            let (c, d) = (r[1][i] - r[2][i], r[0][i] - r[3][i] + round);
            [o[i][0], o[i][1], o[i][2], o[i][3]] = [a + b, c + d, a - b, d - c];
        }
        o
    };
    let o = turn(turn(std::array::from_fn(|y| std::array::from_fn(|x| i32::from(c[4 * y + x]))), 0), 3);
    std::array::from_fn(|i| (o[i / 4][i % 4] >> 3) as i16)
}

const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
/// The band of each coefficient; the last one is never read.
const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
/// The extra bits of the large tokens.
const EXTRA: [&[u8]; 4] = [&[173, 148, 140], &[176, 155, 140, 135], &[180, 157, 141, 134, 130], &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129]];

/// Section 13: the coefficients of one block, from the one at `n`. Gives the place after the last one.
#[inline(never)]
fn coefficients(b: &mut Bits, probs: &[[[u8; 11]; 3]; 8], mut before: usize, steps: [i16; 2], mut n: usize, out: &mut [i16; 16]) -> usize {
    while n < 16 {
        let mut p = &probs[BANDS[n]][before];
        if !b.bit(p[0]) {
            return n;
        }
        while !b.bit(p[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            p = &probs[BANDS[n]][0];
        }
        let v = if !b.bit(p[2]) {
            before = 1;
            1
        } else {
            before = 2;
            if !b.bit(p[3]) {
                if b.bit(p[4]) { 3 + i32::from(b.bit(p[5])) } else { 2 }
            } else if !b.bit(p[6]) {
                if b.bit(p[7]) { 7 + 2 * i32::from(b.bit(165)) + i32::from(b.bit(145)) } else { 5 + i32::from(b.bit(159)) }
            } else {
                let high = usize::from(b.bit(p[8]));
                let k = 2 * high + usize::from(b.bit(p[9 + high]));
                EXTRA[k].iter().fold(0, |v, &p| v << 1 | i32::from(b.bit(p))) + 3 + (8 << k)
            }
        };
        let v = if b.flag() { -v } else { v };
        out[ZIGZAG[n]] = (v * i32::from(steps[usize::from(n > 0)])) as i16;
        n += 1;
    }
    16
}

/// The mode of a 4 by 4 block (section 11.2).
fn small_mode(b: &mut Bits, p: &[u8; 9]) -> u8 {
    if !b.bit(p[0]) {
        return DC;
    }
    if !b.bit(p[1]) {
        return TM;
    }
    if !b.bit(p[2]) {
        return VE;
    }
    if !b.bit(p[3]) {
        return if !b.bit(p[4]) { HE } else { 5 + u8::from(b.bit(p[5])) };
    }
    if !b.bit(p[6]) {
        return 4;
    }
    if !b.bit(p[7]) { 7 } else { 8 + u8::from(b.bit(p[8])) }
}

/// Section 15: filter an edge between the lines 3 and 4 of `r` (each line runs along the edge). `WHOLE`: an edge of a block of 16 by 16.
/// `false`: nothing changed.
#[inline(always)]
fn filter<const N: usize, const WHOLE: bool>(r: &mut [[u8; N]; 8], edge: u8, inner: u8, hev: u8) -> bool {
    let mut on = [0u8; N];
    for i in 0..N {
        let [p3, p2, p1, p0, q0, q1, q2, q3] = std::array::from_fn(|k| r[k][i]);
        let far = p3.abs_diff(p2).max(p2.abs_diff(p1)).max(p1.abs_diff(p0)).max(q3.abs_diff(q2)).max(q2.abs_diff(q1)).max(q1.abs_diff(q0));
        let step = p0.abs_diff(q0).saturating_mul(2).saturating_add(p1.abs_diff(q1) >> 1);
        on[i] = if (far <= inner) & (step <= edge) { 0xff } else { 0 };
    }
    if on.iter().fold(0, |a, b| a | b) == 0 {
        return false;
    }
    for i in 0..N {
        let [p2, p1, p0, q0, q1, q2]: [i8; 6] = std::array::from_fn(|k| (r[k + 1][i] ^ 0x80) as i8);
        // Is the picture rough here?
        let rough: u8 = if (r[2][i].abs_diff(r[3][i]) > hev) | (r[5][i].abs_diff(r[4][i]) > hev) { 0xff } else { 0 };
        let (on, rough) = (on[i] as i8, rough as i8);
        let outer = p1.saturating_sub(q1) & if WHOLE { -1 } else { rough };
        let d = q0.saturating_sub(p0);
        let a = outer.saturating_add(d).saturating_add(d).saturating_add(d) & on;
        // The step of the two pixels at the edge.
        let near = a & if WHOLE { rough } else { -1 };
        let (down, up) = (near.saturating_add(4) >> 3, near.saturating_add(3) >> 3);
        let (mut q0, mut p0, mut q1, mut p1) = (q0.saturating_sub(down), p0.saturating_add(up), q1, p1);
        if WHOLE {
            let w = i16::from(a & !rough);
            let part = |k: i16| ((k * w + 63) >> 7) as i8;
            q0 = q0.saturating_sub(part(27));
            p0 = p0.saturating_add(part(27));
            q1 = q1.saturating_sub(part(18));
            p1 = p1.saturating_add(part(18));
            r[6][i] = q2.saturating_sub(part(9)) as u8 ^ 0x80;
            r[1][i] = p2.saturating_add(part(9)) as u8 ^ 0x80;
        } else {
            let half = ((down + 1) >> 1) & !rough;
            q1 = q1.saturating_sub(half);
            p1 = p1.saturating_add(half);
        }
        [r[2][i], r[3][i], r[4][i], r[5][i]] = [p1, p0, q0, q1].map(|v| v as u8 ^ 0x80);
    }
    true
}

/// Section 15.2: the simple filter, for the same lines.
#[inline(always)]
fn filter_simple<const N: usize>(r: &mut [[u8; N]; 8], edge: u8) {
    for i in 0..N {
        let step = r[3][i].abs_diff(r[4][i]).saturating_mul(2).saturating_add(r[2][i].abs_diff(r[5][i]) >> 1);
        let on: i8 = if step <= edge { -1 } else { 0 };
        let [p1, p0, q0, q1]: [i8; 4] = std::array::from_fn(|k| (r[k + 2][i] ^ 0x80) as i8);
        let d = q0.saturating_sub(p0);
        let a = p1.saturating_sub(q1).saturating_add(d).saturating_add(d).saturating_add(d) & on;
        r[4][i] = q0.saturating_sub(a.saturating_add(4) >> 3) as u8 ^ 0x80;
        r[3][i] = p0.saturating_add(a.saturating_add(3) >> 3) as u8 ^ 0x80;
    }
}

/// 8 rows of 8 bytes, as columns.
#[inline(always)]
fn turn(mut r: [u64; 8]) -> [u64; 8] {
    for (step, bits, low) in [(4, 32, 0xffff_ffff), (2, 16, 0x0000_ffff_0000_ffff), (1, 8, 0x00ff_00ff_00ff_00ffu64)] {
        for i in (0..8).filter(|i| i & step == 0) {
            let (a, b) = (r[i], r[i + step]);
            r[i] = a & low | (b & low) << bits;
            r[i + step] = a >> bits & low | b & !low;
        }
    }
    r
}

/// How an edge is filtered.
#[derive(Clone, Copy)]
enum How {
    Simple,
    Whole,
    Inside,
}

#[inline(always)]
fn run<const N: usize>(r: &mut [[u8; N]; 8], how: How, l: Limits) -> bool {
    match how {
        How::Simple => {
            filter_simple(r, l.level);
            true
        }
        How::Whole => filter::<N, true>(r, (l.level + 2) * 2 + l.inner, l.inner, l.hev),
        How::Inside => filter::<N, false>(r, l.level * 2 + l.inner, l.inner, l.hev),
    }
}

/// Filter the edge above the `N` pixels at `at`.
#[inline(never)]
fn level_edge<const N: usize>(p: &mut Plane, at: usize, how: How, l: Limits) {
    let (s, first) = (p.stride, at - 4 * p.stride);
    let mut r: [[u8; N]; 8] = std::array::from_fn(|k| p.px[first + k * s..][..N].try_into().unwrap());
    if run(&mut r, how, l) {
        (1..7).for_each(|k| p.px[first + k * s..][..N].copy_from_slice(&r[k]));
    }
}

/// Filter the edge on the left of the `N` (8 or 16) pixels down from `at`.
#[inline(never)]
fn upright_edge<const N: usize>(p: &mut Plane, at: usize, how: How, l: Limits) {
    let (s, first) = (p.stride, at - 4);
    let mut r = [[0u8; N]; 8];
    for half in 0..N / 8 {
        let rows = std::array::from_fn(|k| u64::from_le_bytes(p.px[first + (half * 8 + k) * s..][..8].try_into().unwrap()));
        turn(rows).iter().zip(&mut r).for_each(|(c, r)| r[half * 8..][..8].copy_from_slice(&c.to_le_bytes()));
    }
    if run(&mut r, how, l) {
        for half in 0..N / 8 {
            let rows = turn(std::array::from_fn(|k| u64::from_le_bytes(r[k][half * 8..][..8].try_into().unwrap())));
            rows.iter().enumerate().for_each(|(k, row)| p.px[first + (half * 8 + k) * s..][..8].copy_from_slice(&row.to_le_bytes()));
        }
    }
}

/// What the blocks above and on the left said, for the next ones: the modes of 4 blocks, and which blocks had coefficients (Y, U, V, and the DC values
/// of Y).
#[derive(Clone, Copy, Default)]
struct Near {
    modes: [u8; 4],
    y: [bool; 4],
    uv: [[bool; 2]; 2],
    y2: bool,
}

/// Decode a frame of `size` pixels, as the file around it says. `None`: the file is damaged, it has another size, or it is not a key frame.
pub fn decode(b: &[u8], size: (usize, usize)) -> Option<Frame> {
    let head = b.get(..10)?;
    let tag = u32::from_le_bytes([head[0], head[1], head[2], 0]);
    if tag & 1 != 0 || head[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let side = |i: usize| usize::from(u16::from_le_bytes([head[i], head[i + 1]]) & 0x3fff);
    let (width, height) = (side(6), side(8));
    if width == 0 || height == 0 || (width, height) != size {
        return None;
    }
    let (first, rest) = b[10..].split_at_checked(tag as usize >> 5)?;
    let mut h = Bits::new(first);
    // A color space that no one defined. The next flag says that no color needs a clamp; clamping is right for those too.
    if h.flag() {
        return None;
    }
    h.flag();
    // Section 9.3: up to 4 segments of blocks, with a quantizer and a filter level each.
    let segments = h.flag();
    let (mut map, mut each, mut quant, mut levels, mut tree) = (false, false, [0; 4], [0; 4], [255u8; 3]);
    if segments {
        map = h.flag();
        if h.flag() {
            each = !h.flag();
            quant = std::array::from_fn(|_| h.signed(7));
            levels = std::array::from_fn(|_| h.signed(6));
        }
        if map {
            tree = std::array::from_fn(|_| if h.flag() { h.number(8) as u8 } else { 255 });
        }
    }
    // Section 9.6: the loop filter.
    let (simple, level, sharp) = (h.flag(), h.number(6), h.number(3) as u8);
    let (mut intra, mut small) = (0, 0);
    if h.flag() && h.flag() {
        let by: [i32; 8] = std::array::from_fn(|_| h.signed(6));
        (intra, small) = (by[0], by[4]);
    }
    // Section 9.5: the coefficients are in 1 to 8 parts, a row of blocks in each in turn.
    let parts = 1 << h.number(2);
    if h.ended() {
        return None;
    }
    let (sizes, mut data) = rest.split_at_checked(3 * (parts - 1))?;
    let mut tokens = Vec::with_capacity(parts);
    for s in sizes.chunks_exact(3) {
        let (part, after) = data.split_at_checked(u32::from_le_bytes([s[0], s[1], s[2], 0]) as usize)?;
        tokens.push(Bits::new(part));
        data = after;
    }
    tokens.push(Bits::new(data));
    // Section 9.6: the quantizer.
    let base = h.number(7);
    let by: [i32; 5] = std::array::from_fn(|_| h.signed(4));
    let steps: [Steps; 4] = std::array::from_fn(|i| {
        let q = if !segments { base } else if each { base + quant[i] } else { quant[i] };
        let dc = |by: i32| DC_QUANT[(q + by).clamp(0, 127) as usize];
        let ac = |by: i32| AC_QUANT[(q + by).clamp(0, 127) as usize];
        Steps { y: [dc(by[0]), ac(0)], y2: [dc(by[1]) * 2, (i32::from(ac(by[2])) * 155 / 100).max(8) as i16], uv: [dc(by[3]).min(132), ac(by[4])] }
    });
    let limits: [[Limits; 2]; 4] = std::array::from_fn(|i| {
        [0, small].map(|small| {
            let l = if !segments { level } else if each { level + levels[i] } else { levels[i] };
            let l = (l.clamp(0, 63) + intra + small).clamp(0, 63) as u8;
            let inner = if sharp > 0 { (l >> if sharp > 4 { 2 } else { 1 }).min(9 - sharp) } else { l };
            // A level of 0 for the picture turns the filter off.
            Limits { level: if level == 0 { 0 } else { l }, inner: inner.max(1), hev: u8::from(l >= 15) + u8::from(l >= 40), inside: false }
        })
    });
    // Do the probabilities stay for the next frame? There is none.
    h.flag();
    let mut probs: Box<Probs> = Box::new(START_PROBS);
    for (p, &change) in probs.as_flattened_mut().as_flattened_mut().as_flattened_mut().iter_mut().zip(UPDATE_PROBS.as_flattened().as_flattened().as_flattened()) {
        if h.bit(change) {
            *p = h.number(8) as u8;
        }
    }
    let skip = h.flag().then(|| h.number(8) as u8);
    if h.ended() {
        return None;
    }

    let (cols, rows) = (width.div_ceil(16), height.div_ceil(16));
    let mut f = Frame { width, height, y: Plane::new(cols * 16, rows * 16), u: Plane::new(cols * 8, rows * 8), v: Plane::new(cols * 8, rows * 8) };
    let mut above = vec![Near::default(); cols];
    let mut filters = Vec::with_capacity(cols * rows);
    let mut c = [[0i16; 16]; 24];
    for my in 0..rows {
        let mut left = Near::default();
        let t = &mut tokens[my & (parts - 1)];
        for (mx, top) in above.iter_mut().enumerate() {
            // Section 11: how the block is predicted.
            let segment = if !map {
                0
            } else if h.bit(tree[0]) {
                2 + usize::from(h.bit(tree[2]))
            } else {
                usize::from(h.bit(tree[1]))
            };
            let empty = skip.is_some_and(|p| h.bit(p));
            let mode = if !h.bit(145) {
                EACH
            } else if h.bit(156) {
                if h.bit(128) { TM } else { HE }
            } else if h.bit(163) {
                VE
            } else {
                DC
            };
            let mut modes = [mode; 16];
            if mode == EACH {
                for (i, m) in modes.iter_mut().enumerate() {
                    let (x, y) = (i & 3, i >> 2);
                    *m = small_mode(&mut h, &MODE_PROBS[usize::from(top.modes[x])][usize::from(left.modes[y])]);
                    (top.modes[x], left.modes[y]) = (*m, *m);
                }
            } else {
                (top.modes, left.modes) = ([mode; 4], [mode; 4]);
            }
            let color = if !h.bit(142) {
                DC
            } else if !h.bit(114) {
                VE
            } else if h.bit(183) {
                TM
            } else {
                HE
            };
            if h.ended() {
                return None;
            }

            // Section 13: the coefficients. `ends`: 0 for a block with none, 1 for a DC value only.
            let mut ends = [0usize; 24];
            if empty {
                (top.y, top.uv, left.y, left.uv) = Default::default();
                if mode != EACH {
                    (top.y2, left.y2) = (false, false);
                }
            } else {
                c.as_flattened_mut().fill(0);
                let q = &steps[segment];
                let (mut plane, mut start) = (3, 0);
                if mode != EACH {
                    let mut dc = [0; 16];
                    let end = coefficients(t, &probs[1], usize::from(top.y2) + usize::from(left.y2), q.y2, 0, &mut dc);
                    (top.y2, left.y2) = (end > 0, end > 0);
                    if end > 0 {
                        c.iter_mut().zip(dc_values(&dc)).for_each(|(c, v)| c[0] = v);
                    }
                    (plane, start) = (0, 1);
                }
                for i in 0..16 {
                    let (x, y) = (i & 3, i >> 2);
                    let end = coefficients(t, &probs[plane], usize::from(top.y[x]) + usize::from(left.y[y]), q.y, start, &mut c[i]);
                    (top.y[x], left.y[y]) = (end > start, end > start);
                    ends[i] = if end > start { end } else { usize::from(c[i][0] != 0) };
                }
                for i in 0..8 {
                    let (k, x, y) = (i >> 2, i & 1, i >> 1 & 1);
                    let end = coefficients(t, &probs[2], usize::from(top.uv[k][x]) + usize::from(left.uv[k][y]), q.uv, 0, &mut c[16 + i]);
                    (top.uv[k][x], left.uv[k][y]) = (end > 0, end > 0);
                    ends[16 + i] = end;
                }
                if t.ended() {
                    return None;
                }
            }

            let at = f.y.at(mx * 16, my * 16);
            if mode == EACH {
                // The pixels after the 16 above: all 4 rows of small blocks read the same ones. The last block of a row repeats its last pixel.
                let line = at - f.y.stride;
                let more = if my == 0 {
                    [127; 4]
                } else if mx + 1 == cols {
                    [f.y.px[line + 15]; 4]
                } else {
                    f.y.px[line + 16..][..4].try_into().unwrap()
                };
                for i in 0..16 {
                    let at = at + (i >> 2) * 4 * f.y.stride + (i & 3) * 4;
                    let more = if i & 3 == 3 { more } else { f.y.px[at - f.y.stride + 4..][..4].try_into().unwrap() };
                    predict_small(&mut f.y, at, modes[i], more);
                    if ends[i] > 0 {
                        add(&mut f.y, at, &c[i], ends[i] == 1);
                    }
                }
            } else {
                predict::<16>(&mut f.y, at, mode, my > 0, mx > 0);
                for i in (0..16).filter(|&i| ends[i] > 0) {
                    let at = at + (i >> 2) * 4 * f.y.stride + (i & 3) * 4;
                    add(&mut f.y, at, &c[i], ends[i] == 1);
                }
            }
            for (k, p) in [&mut f.u, &mut f.v].into_iter().enumerate() {
                let at = p.at(mx * 8, my * 8);
                predict::<8>(p, at, color, my > 0, mx > 0);
                for i in (0..4).filter(|&i| ends[16 + 4 * k + i] > 0) {
                    let i4 = 16 + 4 * k + i;
                    add(p, at + (i >> 1) * 4 * p.stride + (i & 1) * 4, &c[i4], ends[i4] == 1);
                }
            }
            let l = limits[segment][usize::from(mode == EACH)];
            filters.push(Limits { inside: mode == EACH || ends.iter().any(|&e| e > 0), ..l });
        }
    }
    f.filter(cols, &filters, simple);
    Some(f)
}

impl Frame {
    /// Section 15: smooth the edges between the blocks.
    fn filter(&mut self, cols: usize, limits: &[Limits], simple: bool) {
        for (i, &l) in limits.iter().enumerate().filter(|(_, l)| l.level > 0) {
            let (mx, my) = (i % cols, i / cols);
            let y = self.y.at(mx * 16, my * 16);
            let s = self.y.stride;
            if simple {
                let whole = Limits { level: (l.level + 2) * 2 + l.inner, ..l };
                let inside = Limits { level: l.level * 2 + l.inner, ..l };
                if mx > 0 {
                    upright_edge::<16>(&mut self.y, y, How::Simple, whole);
                }
                if l.inside {
                    (1..4).for_each(|k| upright_edge::<16>(&mut self.y, y + 4 * k, How::Simple, inside));
                }
                if my > 0 {
                    level_edge::<16>(&mut self.y, y, How::Simple, whole);
                }
                if l.inside {
                    (1..4).for_each(|k| level_edge::<16>(&mut self.y, y + 4 * k * s, How::Simple, inside));
                }
                continue;
            }
            let mut colors = [&mut self.u, &mut self.v];
            let at = colors[0].at(mx * 8, my * 8);
            if mx > 0 {
                upright_edge::<16>(&mut self.y, y, How::Whole, l);
                colors.iter_mut().for_each(|p| upright_edge::<8>(p, at, How::Whole, l));
            }
            if l.inside {
                (1..4).for_each(|k| upright_edge::<16>(&mut self.y, y + 4 * k, How::Inside, l));
                colors.iter_mut().for_each(|p| upright_edge::<8>(p, at + 4, How::Inside, l));
            }
            if my > 0 {
                level_edge::<16>(&mut self.y, y, How::Whole, l);
                colors.iter_mut().for_each(|p| level_edge::<8>(p, at, How::Whole, l));
            }
            if l.inside {
                (1..4).for_each(|k| level_edge::<16>(&mut self.y, y + 4 * k * s, How::Inside, l));
                colors.iter_mut().for_each(|p| level_edge::<8>(p, at + 4 * p.stride, How::Inside, l));
            }
        }
    }

    /// Give each row of the picture, from the top, as `0xffRRGGBB`. The colors have half the size: each pixel takes 9, 3, 3 and 1 parts of the four around
    /// it, as in libwebp.
    pub fn rows(&self, mut each: impl FnMut(&[u32])) {
        let (w, cw, ch) = (self.width, self.width.div_ceil(2), self.height.div_ceil(2));
        let mut mixed = vec![0u16; cw];
        // One more than `w` for an even width.
        let (mut u, mut v, mut out) = (vec![0u8; w + 1], vec![0u8; w + 1], vec![0u32; w]);
        for y in 0..self.height {
            let near = y / 2;
            let far = if y % 2 == 1 { (near + 1).min(ch - 1) } else { near.saturating_sub(1) };
            for (p, line) in [(&self.u, &mut u), (&self.v, &mut v)] {
                let (a, b) = (p.row(near, cw), p.row(far, cw));
                mixed.iter_mut().zip(a.iter().zip(b)).for_each(|(m, (&a, &b))| *m = 3 * u16::from(a) + u16::from(b));
                line[0] = ((4 * mixed[0] + 8) >> 4) as u8;
                for ((l, &a), &b) in line[1..].as_chunks_mut::<2>().0.iter_mut().zip(&mixed).zip(&mixed[1..]) {
                    *l = [((3 * a + b + 8) >> 4) as u8, ((3 * b + a + 8) >> 4) as u8];
                }
                if w % 2 == 0 {
                    line[w - 1] = ((4 * mixed[cw - 1] + 8) >> 4) as u8;
                }
            }
            for ((o, &y), (&u, &v)) in out.iter_mut().zip(self.y.row(y, w)).zip(u.iter().zip(&v)) {
                // The high half of `v * 256 * by`.
                let part = |v: u8, by: u16| ((u32::from(u16::from(v) << 8) * u32::from(by)) >> 16) as u16;
                let y = part(y, 19077);
                let r = (y + part(v, 26149)).saturating_sub(14234) >> 6;
                let g = (y + 8708).saturating_sub(part(u, 6419) + part(v, 13320)) >> 6;
                let b = (y + part(u, 33050)).saturating_sub(17685) >> 6;
                *o = 0xff00_0000 | u32::from(r.min(255)) << 16 | u32::from(g.min(255)) << 8 | u32::from(b.min(255));
            }
            each(&out);
        }
    }
}
