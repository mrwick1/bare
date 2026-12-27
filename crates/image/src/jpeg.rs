//! The JPEG decoder: baseline and progressive, with the numbers of libjpeg-turbo, which Chrome uses. The inverse DCT (`jidctint.c`), the
//! smooth growth of the color planes (`jdsample.c`) and the way from YCC to RGB (`jdcolor.c`) round as they do there, so the pixels are equal.
//!
//! A baseline file with one scan streams: it holds one row of MCUs. A progressive file, or one with a scan for each component, holds its
//! coefficients (2 bytes for each sample) until the last scan. The pixels go into the buffer of the caller.
//!
//! `Decoder::halve` makes the picture smaller by whole halves, as Chrome does: a block gives 4 by 4, 2 by 2 or 1 sample (`jidctred.c`), and the
//! color planes then need less growth or none.
//!
//! A file that ends early gives the rows that are whole. The other rows stay as they were.

use crate::{Error, argb, check};
use std::num::Wrapping as W;

/// The place in the block, by rows, of coefficient `k` of the file.
static ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39,
    46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The most scans of a file: each one can cost a walk over all blocks for a few bytes.
const MAX_SCANS: usize = 500;

/// The bits that `Huff::look` and `Huff::quick` are for.
const LOOK: u32 = 9;

struct Huff {
    /// For the next `LOOK` bits: the length of the code `<< 8`, and its symbol. 0: a longer code.
    look: [u16; 1 << LOOK],
    /// The same for a code and its value when both fit: the value `<< 16`, the run `<< 8`, the length of both. 0: they do not fit.
    quick: [i32; 1 << LOOK],
    /// For each length: the first code that is longer, on 16 bits, and what goes from a code to its symbol.
    end: [u32; 17],
    delta: [i32; 17],
    symbols: [u8; 256],
}

impl Huff {
    fn new(counts: &[u8], list: &[u8]) -> Option<Box<Huff>> {
        let mut h = Box::new(Huff { look: [0; 1 << LOOK], quick: [0; 1 << LOOK], end: [0; 17], delta: [0; 17], symbols: [0; 256] });
        h.symbols[..list.len()].copy_from_slice(list);
        let (mut code, mut k) = (0u32, 0usize);
        for len in 1..=16u32 {
            let n = usize::from(counts[len as usize - 1]);
            h.delta[len as usize] = k as i32 - code as i32;
            if code as usize + n > 1 << len {
                return None;
            }
            for &s in &list[k..k + n] {
                if len <= LOOK {
                    let from = (code << (LOOK - len)) as usize;
                    h.look[from..from + (1 << (LOOK - len))].fill((len as u16) << 8 | u16::from(s));
                }
                code += 1;
            }
            k += n;
            h.end[len as usize] = code << (16 - len);
            code <<= 1;
        }
        for i in 0..1u32 << LOOK {
            let e = u32::from(h.look[i as usize]);
            let (len, size, run) = (e >> 8, e & 15, e >> 4 & 15);
            if len > 0 && size > 0 && len + size <= LOOK {
                let v = extend(i >> (LOOK - len - size) & ((1 << size) - 1), size);
                h.quick[i as usize] = v << 16 | (run << 8 | (len + size)) as i32;
            }
        }
        Some(h)
    }
}

/// The value of the `size` bits `v`: the lower half of the numbers is for the negative ones.
#[inline(always)]
fn extend(v: u32, size: u32) -> i32 {
    if v < 1 << (size - 1) { v as i32 - (1 << size) + 1 } else { v as i32 }
}

/// The bits of a scan. The next one is the top bit of `acc`.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    acc: u64,
    n: u32,
    /// How many of the `n` bits are zeros after the end of the data.
    fake: u32,
}

impl Bits<'_> {
    /// Have 32 bits or more: a code and its value.
    #[inline(always)]
    fn fill(&mut self) {
        if self.n < 32 {
            if let Some(&w) = self.data[self.at..].first_chunk::<8>() {
                let w = u64::from_be_bytes(w);
                // No byte is 0xff: no byte of `!w` is 0.
                if (!w).wrapping_sub(0x0101_0101_0101_0101) & w & 0x8080_8080_8080_8080 == 0 {
                    let bytes = (64 - self.n) / 8;
                    self.acc |= w >> self.n;
                    self.at += bytes as usize;
                    self.n += bytes * 8;
                    return;
                }
            }
            self.fill_slow();
        }
    }

    #[cold]
    fn fill_slow(&mut self) {
        while self.n <= 56 {
            let b = match self.data[self.at..] {
                [0xff, 0, ..] => {
                    self.at += 2;
                    0xff
                }
                [0xff, ..] | [] => {
                    // A marker, or the end of the file.
                    self.acc &= if self.n == 0 { 0 } else { !0 << (64 - self.n) };
                    self.fake += 64 - self.n;
                    self.n = 64;
                    return;
                }
                [b, ..] => {
                    self.at += 1;
                    b
                }
            };
            // `fill` can have put bits past `n` here: the same ones.
            self.acc |= u64::from(b) << (56 - self.n);
            self.n += 8;
        }
    }

    /// Is there no more data for a block?
    fn dry(&self) -> bool {
        self.fake > 0 && self.n < self.fake
    }

    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.acc <<= n;
        self.n -= n;
    }

    #[inline(always)]
    fn take(&mut self, n: u32) -> u32 {
        let v = (self.acc >> 1 >> (63 - n)) as u32;
        self.skip(n);
        v
    }

    #[inline(always)]
    fn bit(&mut self) -> bool {
        self.fill();
        self.take(1) == 1
    }

    #[inline(always)]
    fn symbol(&mut self, h: &Huff) -> u32 {
        let e = u32::from(h.look[(self.acc >> (64 - LOOK)) as usize]);
        if e != 0 {
            self.skip(e >> 8);
            return e & 255;
        }
        let top = (self.acc >> 48) as u32;
        for len in LOOK + 1..=16 {
            if top < h.end[len as usize] {
                self.skip(len);
                return u32::from(h.symbols[((top >> (16 - len)) as i32 + h.delta[len as usize]) as usize & 255]);
            }
        }
        self.skip(16);
        0
    }

    /// Go to the next marker. Past it when it is a restart.
    fn restart(&mut self) {
        (self.acc, self.n, self.fake) = (0, 0, 0);
        self.at = marker(self.data, self.at);
        if matches!(self.data[self.at..], [_, 0xd0..=0xd7, ..]) {
            self.at += 2;
        }
    }
}

/// The place of the first marker from `at` on, or the end.
fn marker(data: &[u8], at: usize) -> usize {
    data[at..].windows(2).position(|w| w[0] == 0xff && !matches!(w[1], 0 | 0xff)).map_or(data.len(), |i| at + i)
}

/// How a row of a component grows to the width and the height of the picture.
#[derive(Clone, Copy, PartialEq)]
enum Grow {
    No,
    /// Twice as wide, twice as tall, or both, with a mix of the neighbors.
    Wide,
    Tall,
    Both,
    /// Each sample that many times.
    Copies(u32),
}

/// How a plane gets `n` times as large. `w`: its width; 0: only with copies.
fn growth(n: (u32, u32), w: u32) -> Grow {
    match n {
        (1, 1) => Grow::No,
        (1, 2) if w > 0 => Grow::Tall,
        (2, 1) if w > 2 => Grow::Wide,
        (2, 2) if w > 2 => Grow::Both,
        (n, _) => Grow::Copies(n),
    }
}

struct Component {
    id: u8,
    h: u32,
    v: u32,
    table: usize,
    /// The table of the first scan with this component.
    quant: Option<[u16; 64]>,
    /// The samples that count.
    size: (u32, u32),
    /// The blocks of a row, with those that fill the last MCU.
    blocks: u32,
    /// The samples of a side of a block: 8, or less in a smaller picture.
    side: u32,
    grow: Grow,
    dc: i32,
    huff: (usize, usize),
    coefs: Vec<i16>,
    /// The last `2 * v` rows of the MCU row before, then the current one.
    strip: Vec<u8>,
}

pub struct Decoder<'a> {
    data: &'a [u8],
    at: usize,
    pub width: u32,
    pub height: u32,
    progressive: bool,
    components: Vec<Component>,
    /// The most samples of a component in an MCU, and the MCUs.
    most: (u32, u32),
    mcus: (u32, u32),
    /// The pixels of a side of a block of the component with the most samples.
    side: u32,
    quants: [Option<[u16; 64]>; 4],
    dc: [Option<Box<Huff>>; 4],
    ac: [Option<Box<Huff>>; 4],
    interval: u32,
    jfif: bool,
    /// The color transform of the Adobe marker.
    adobe: Option<u8>,
}

/// The components of a scan, and the part of the coefficients that it has.
struct Scan {
    parts: Vec<usize>,
    from: usize,
    to: usize,
    high: u32,
    low: u32,
}

impl<'a> Decoder<'a> {
    /// Read the header, up to the size.
    pub fn new(data: &'a [u8]) -> Result<Decoder<'a>, Error> {
        let mut d = Decoder {
            data,
            at: 2,
            width: 0,
            height: 0,
            progressive: false,
            components: Vec::new(),
            most: (1, 1),
            mcus: (0, 0),
            side: 8,
            quants: [None; 4],
            dc: [None, None, None, None],
            ac: [None, None, None, None],
            interval: 0,
            jfif: false,
            adobe: None,
        };
        while d.components.is_empty() {
            if d.segment()?.is_some() {
                return Err(Error::Corrupt);
            }
        }
        Ok(d)
    }

    /// Make the picture 1 to 3 times half as large. False: its size is not a whole number of MCUs. Then Chrome does not do it.
    pub fn halve(&mut self, times: u32) -> bool {
        let (w, h) = (self.width, self.height);
        if !(1..=3).contains(&times) || w % (8 * self.most.0) != 0 || h % (8 * self.most.1) != 0 {
            return false;
        }
        self.side = 8 >> times;
        (self.width, self.height) = (w >> times, h >> times);
        for c in &mut self.components {
            // A plane with fewer samples keeps more of each block.
            c.side = self.side;
            while c.side < 8 && self.most.0 * self.side % (c.h * c.side * 2) == 0 && self.most.1 * self.side % (c.v * c.side * 2) == 0 {
                c.side *= 2;
            }
            c.size = ((w * c.h * c.side).div_ceil(self.most.0 * 8), (h * c.v * c.side).div_ceil(self.most.1 * 8));
            c.grow = growth((self.most.0 * self.side / (c.h * c.side), self.most.1 * self.side / (c.v * c.side)), if self.side > 1 { c.size.0 } else { 0 });
        }
        true
    }

    /// Read one segment. The scan, when it starts one. `Err`: no more segments.
    fn segment(&mut self) -> Result<Option<Scan>, Error> {
        const BAD: Error = Error::Corrupt;
        let at = marker(self.data, self.at);
        let kind = *self.data.get(at + 1).ok_or(BAD)?;
        self.at = at + 2;
        match kind {
            0xd9 => return Err(BAD),
            0x01 | 0xd0..=0xd8 => return Ok(None),
            _ => {}
        }
        let len = usize::from(word(self.data, self.at).ok_or(BAD)?);
        let mut s = self.data.get(self.at + 2..self.at + len).ok_or(BAD)?;
        self.at += len;
        match kind {
            0xdb => {
                while let [head, rest @ ..] = s {
                    let wide = head >> 4 != 0;
                    let size = if wide { 128 } else { 64 };
                    let t = rest.get(..size).ok_or(BAD)?;
                    let mut table = [0; 64];
                    for (k, &z) in ZIGZAG.iter().enumerate() {
                        table[usize::from(z)] = if wide { u16::from_be_bytes([t[k * 2], t[k * 2 + 1]]) } else { u16::from(t[k]) };
                    }
                    *self.quants.get_mut(usize::from(head & 15)).ok_or(BAD)? = Some(table);
                    s = &rest[size..];
                }
            }
            0xc4 => {
                while let [head, rest @ ..] = s {
                    let counts = rest.get(..16).ok_or(BAD)?;
                    let n = counts.iter().map(|&c| usize::from(c)).sum::<usize>();
                    let list = rest.get(16..16 + n).filter(|_| n <= 256).ok_or(BAD)?;
                    let tables = if head >> 4 == 0 { &mut self.dc } else { &mut self.ac };
                    *tables.get_mut(usize::from(head & 15)).ok_or(BAD)? = Some(Huff::new(counts, list).ok_or(BAD)?);
                    s = &rest[16 + n..];
                }
            }
            0xc0..=0xc2 => self.frame(kind == 0xc2, s)?,
            // Lossless, arithmetic and hierarchical files.
            0xc3 | 0xc5..=0xcf => return Err(Error::Unsupported),
            0xdd => self.interval = u32::from(word(s, 0).ok_or(BAD)?),
            0xe0 => self.jfif |= s.starts_with(b"JFIF\0"),
            0xee if s.starts_with(b"Adobe") => self.adobe = s.get(11).copied(),
            0xda => return self.scan_head(s).map(Some),
            _ => {}
        }
        Ok(None)
    }

    /// The size and the components of the picture.
    fn frame(&mut self, progressive: bool, s: &[u8]) -> Result<(), Error> {
        let [8, h0, h1, w0, w1, n @ (1 | 3 | 4), list @ ..] = s else { return Err(Error::Corrupt) };
        if !self.components.is_empty() || list.len() < usize::from(*n) * 3 {
            return Err(Error::Corrupt);
        }
        (self.width, self.height) = check(u32::from(u16::from_be_bytes([*w0, *w1])), u32::from(u16::from_be_bytes([*h0, *h1])))?;
        self.progressive = progressive;
        let sides = |c: &[u8]| if *n == 1 { (1, 1) } else { (u32::from(c[1] >> 4), u32::from(c[1] & 15)) };
        let list = || list.chunks_exact(3).take(usize::from(*n));
        if list().any(|c| !(1..=4).contains(&sides(c).0) || !(1..=4).contains(&sides(c).1) || c[2] > 3) {
            return Err(Error::Corrupt);
        }
        let most = (list().map(|c| sides(c).0).max().unwrap_or(1), list().map(|c| sides(c).1).max().unwrap_or(1));
        self.most = most;
        self.mcus = (self.width.div_ceil(8 * most.0), self.height.div_ceil(8 * most.1));
        for c in list() {
            let (h, v) = sides(c);
            let size = ((self.width * h).div_ceil(most.0), (self.height * v).div_ceil(most.1));
            if most.0 % h != 0 || most.1 % v != 0 {
                return Err(Error::Unsupported);
            }
            let grow = growth((most.0 / h, most.1 / v), size.0);
            self.components.push(Component { id: c[0], h, v, table: usize::from(c[2]), quant: None, size, blocks: self.mcus.0 * h, side: 8, grow, dc: 0, huff: (0, 0), coefs: Vec::new(), strip: Vec::new() });
        }
        Ok(())
    }

    fn scan_head(&mut self, s: &[u8]) -> Result<Scan, Error> {
        const BAD: Error = Error::Corrupt;
        let n = usize::from(*s.first().ok_or(BAD)?);
        let ([from, to, bits], list) = (s.get(1 + n * 2..4 + n * 2).ok_or(BAD)?, &s[1..=n * 2]) else { return Err(BAD) };
        let mut scan = Scan { parts: Vec::new(), from: usize::from(*from), to: usize::from(*to), high: u32::from(bits >> 4), low: u32::from(bits & 15) };
        for c in list.chunks_exact(2) {
            let i = self.components.iter().position(|p| p.id == c[0]).filter(|i| !scan.parts.contains(i)).ok_or(BAD)?;
            let p = &mut self.components[i];
            p.huff = (usize::from(c[1] >> 4 & 3), usize::from(c[1] & 3));
            if p.quant.is_none() {
                p.quant = self.quants[p.table];
            }
            scan.parts.push(i);
        }
        if !self.progressive {
            (scan.from, scan.to, scan.high, scan.low) = (0, 63, 0, 0);
        }
        let good = !scan.parts.is_empty() && scan.from <= scan.to && scan.to < 64 && scan.low < 14 && (!self.progressive || if scan.from == 0 { scan.to == 0 } else { scan.parts.len() == 1 });
        let needs = |i: &usize| {
            let (dc, ac) = self.components[*i].huff;
            (scan.from > 0 || scan.high > 0 || self.dc[dc].is_some()) && (scan.to == 0 || self.ac[ac].is_some())
        };
        if good && scan.parts.iter().all(needs) { Ok(scan) } else { Err(BAD) }
    }

    /// Decode the picture into `out`, one word for each pixel.
    pub fn decode(mut self, out: &mut [u32]) -> Result<(), Error> {
        let mut scans = 0;
        loop {
            match self.segment() {
                Ok(Some(scan)) => {
                    if scans == 0 && !self.progressive && scan.parts.len() == self.components.len() {
                        return self.stream(&scan, out);
                    }
                    scans += 1;
                    if scans > MAX_SCANS {
                        break;
                    }
                    self.keep(&scan);
                }
                Ok(None) => {}
                // The end, or damaged data after a scan: show what is there.
                Err(e) if scans == 0 => return Err(e),
                Err(_) => break,
            }
        }
        self.start_strips()?;
        for row in 0..self.mcus.1 {
            for c in &mut self.components {
                let (side, blocks) = (c.side as usize, c.blocks as usize);
                let (Some(quant), stride) = (&c.quant, blocks * side) else { continue };
                if c.coefs.is_empty() {
                    continue;
                }
                let coefs = c.coefs[(row * c.v) as usize * blocks * 64..].as_chunks::<64>().0;
                for (i, b) in coefs.iter().take((c.v * c.blocks) as usize).enumerate() {
                    let (y, x) = (i / blocks, i % blocks);
                    idct(b, quant, b[1..].iter().all(|v| *v == 0), &mut c.strip[(2 * c.v as usize + y * side) * stride + x * side..], stride, side);
                }
            }
            self.put(row, out);
        }
        Ok(())
    }

    fn start_strips(&mut self) -> Result<(), Error> {
        for c in &mut self.components {
            // A component with no scan stays gray, but one with a scan has its table.
            if c.quant.is_none() {
                return Err(Error::Corrupt);
            }
            c.strip = vec![128; (c.v * (2 + c.side) * c.blocks * c.side) as usize];
        }
        Ok(())
    }

    /// Decode the only scan of a baseline file, a row of MCUs at a time.
    fn stream(mut self, scan: &Scan, out: &mut [u32]) -> Result<(), Error> {
        self.start_strips()?;
        let mut bits = Bits { data: self.data, at: self.at, acc: 0, n: 0, fake: 0 };
        let mut left = self.interval;
        for row in 0..self.mcus.1 {
            for col in 0..self.mcus.0 {
                if self.interval > 0 {
                    if left == 0 {
                        bits.restart();
                        left = self.interval;
                        self.components.iter_mut().for_each(|c| c.dc = 0);
                    }
                    left -= 1;
                }
                for &i in &scan.parts {
                    let c = &mut self.components[i];
                    let (Some(quant), Some(dc), Some(ac)) = (&c.quant, &self.dc[c.huff.0], &self.ac[c.huff.1]) else { return Err(Error::Corrupt) };
                    let stride = (c.blocks * c.side) as usize;
                    for n in 0..c.v * c.h {
                        let mut b = [0; 64];
                        let last = if bits.dry() { 0 } else { block(&mut bits, dc, ac, &mut c.dc, &mut b) };
                        let at = (2 * c.v + n / c.h * c.side) as usize * stride + ((col * c.h + n % c.h) * c.side) as usize;
                        idct(&b, quant, last == 0, &mut c.strip[at..], stride, c.side as usize);
                    }
                }
            }
            if bits.dry() && bits.at >= self.data.len() {
                return Ok(());
            }
            self.put(row, out);
        }
        Ok(())
    }

    /// Read a scan into the coefficients.
    fn keep(&mut self, scan: &Scan) {
        let (mut bits, mut left, mut run) = (Bits { data: self.data, at: self.at, acc: 0, n: 0, fake: 0 }, self.interval, 0);
        for &i in &scan.parts {
            let c = &mut self.components[i];
            c.dc = 0;
            if c.coefs.is_empty() {
                c.coefs = vec![0; (c.blocks * self.mcus.1 * c.v) as usize * 64];
            }
        }
        // One component alone has no MCUs: only the blocks that count.
        let alone = scan.parts.len() == 1;
        let (cols, rows) = if alone {
            let c = &self.components[scan.parts[0]];
            (c.size.0.div_ceil(c.side), c.size.1.div_ceil(c.side))
        } else {
            self.mcus
        };
        for row in 0..rows {
            for col in 0..cols {
                if self.interval > 0 {
                    if left == 0 {
                        bits.restart();
                        (left, run) = (self.interval, 0);
                        scan.parts.iter().for_each(|&i| self.components[i].dc = 0);
                    }
                    left -= 1;
                }
                if bits.dry() {
                    if self.interval == 0 {
                        return;
                    }
                    continue;
                }
                for &i in &scan.parts {
                    let c = &mut self.components[i];
                    let (h, v) = if alone { (1, 1) } else { (c.h, c.v) };
                    let (dc, ac) = (self.dc[c.huff.0].as_deref(), self.ac[c.huff.1].as_deref());
                    for n in 0..h * v {
                        let at = ((row * v + n / h) * c.blocks + col * h + n % h) as usize * 64;
                        let Some(b) = c.coefs[at..].first_chunk_mut::<64>() else { return };
                        match (dc, ac) {
                            (Some(dc), Some(ac)) if !self.progressive => {
                                block(&mut bits, dc, ac, &mut c.dc, b);
                            }
                            (_, _) if scan.from == 0 && scan.high > 0 => b[0] |= i16::from(bits.bit()) << scan.low,
                            (Some(dc), _) if scan.from == 0 => {
                                c.dc = c.dc.wrapping_add(difference(&mut bits, dc));
                                b[0] = (c.dc << scan.low) as i16;
                            }
                            (_, Some(ac)) if scan.high == 0 => first(&mut bits, ac, scan, &mut run, b),
                            (_, Some(ac)) => refine(&mut bits, ac, scan, &mut run, b),
                            _ => return,
                        }
                    }
                }
            }
        }
    }

    /// Put the rows of the picture that the MCU row `row` finishes into `out`.
    fn put(&mut self, row: u32, out: &mut [u32]) {
        let last = row + 1 == self.mcus.1;
        // A row that is mixed with the one below it waits for that one.
        let wait = if self.components.iter().any(|c| matches!(c.grow, Grow::Tall | Grow::Both)) { 2 } else { 0 };
        let tall = self.side * self.most.1;
        let from = if row == 0 { 0 } else { row * tall - wait };
        let to = if last { self.height } else { (row + 1) * tall - wait };
        let w = self.width as usize;
        let color = match (self.components.len(), self.adobe) {
            (1, _) => Color::Gray,
            (3, Some(0)) if !self.jfif => Color::Rgb,
            (3, None) if !self.jfif && self.components.iter().map(|c| c.id).eq(*b"RGB") => Color::Rgb,
            (3, _) => Color::Ycc,
            (_, Some(2)) => Color::Ycck,
            _ => Color::Cmyk,
        };
        let mut buffers: [Vec<u8>; 4] = Default::default();
        let mut sums = Vec::new();
        for (y, out) in (from..to).zip(out[from as usize * w..].chunks_exact_mut(w)) {
            for (c, buffer) in self.components.iter().zip(&mut buffers) {
                let stride = (c.blocks * c.side) as usize;
                let line = |y: u32| {
                    let at = (y.min(c.size.1 - 1) + 2 * c.v - row * c.side * c.v) as usize * stride;
                    &c.strip[at..at + c.size.0 as usize]
                };
                let k = tall / (c.v * c.side);
                let (near, below) = (y / k, y % k != 0);
                let far = if below { near + 1 } else { near.saturating_sub(1) };
                buffer.resize(w + 8, 0);
                grow(c.grow, line(near), || line(far), below, &mut sums, buffer);
            }
            let [a, b, c, d] = buffers.each_ref().map(|b| &b[..w.min(b.len())]);
            finish(color, a, b, c, d, out);
        }
        for c in &mut self.components {
            let stride = (c.blocks * c.side) as usize;
            c.strip.copy_within((c.side * c.v) as usize * stride.., 0);
        }
    }
}

fn word(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(*b.get(at..)?.first_chunk()?))
}

/// The difference between the first coefficient of a block and the one before it.
#[inline(always)]
fn difference(bits: &mut Bits, h: &Huff) -> i32 {
    bits.fill();
    let size = bits.symbol(h).min(16);
    if size == 0 { 0 } else { extend(bits.take(size), size) }
}

/// Read a block of a baseline file. The number of the last coefficient that is not 0.
#[inline(always)]
fn block(bits: &mut Bits, dc: &Huff, ac: &Huff, before: &mut i32, b: &mut [i16; 64]) -> usize {
    *before = before.wrapping_add(difference(bits, dc));
    b[0] = *before as i16;
    let (mut k, mut last) = (1, 0);
    while k < 64 {
        bits.fill();
        let q = ac.quick[(bits.acc >> (64 - LOOK)) as usize];
        let v = if q != 0 {
            k += (q >> 8 & 15) as usize;
            bits.skip(q as u32 & 255);
            q >> 16
        } else {
            let s = bits.symbol(ac);
            let (run, size) = (s >> 4, s & 15);
            if size == 0 {
                if run != 15 {
                    break;
                }
                k += 16;
                continue;
            }
            k += run as usize;
            extend(bits.take(size), size)
        };
        if k > 63 {
            break;
        }
        b[usize::from(ZIGZAG[k])] = v as i16;
        last = k;
        k += 1;
    }
    last
}

/// The first scan of a band of a progressive file. `run`: how many blocks from here on have nothing more in this scan.
fn first(bits: &mut Bits, ac: &Huff, scan: &Scan, run: &mut u32, b: &mut [i16; 64]) {
    if *run > 0 {
        *run -= 1;
        return;
    }
    let mut k = scan.from;
    while k <= scan.to {
        bits.fill();
        let s = bits.symbol(ac);
        let (zeros, size) = (s >> 4, s & 15);
        if size > 0 {
            k += zeros as usize;
            let v = extend(bits.take(size), size);
            if k > 63 {
                return;
            }
            b[usize::from(ZIGZAG[k])] = (v << scan.low) as i16;
            k += 1;
        } else if zeros == 15 {
            k += 16;
        } else {
            *run = (1 << zeros) - 1 + if zeros > 0 { bits.take(zeros) } else { 0 };
            return;
        }
    }
}

/// A later scan of a band: one more bit for each coefficient.
fn refine(bits: &mut Bits, ac: &Huff, scan: &Scan, run: &mut u32, b: &mut [i16; 64]) {
    let bit = 1i16 << scan.low;
    let more = |bits: &mut Bits, v: &mut i16| {
        if bits.bit() && *v & bit == 0 {
            *v = v.wrapping_add(if *v > 0 { bit } else { -bit });
        }
    };
    let mut k = scan.from;
    if *run == 0 {
        while k <= scan.to {
            bits.fill();
            let s = bits.symbol(ac);
            let (mut zeros, size) = (s >> 4, s & 15);
            let mut new = 0;
            if size > 0 {
                new = if bits.take(1) == 1 { bit } else { -bit };
            } else if zeros != 15 {
                *run = (1 << zeros) + if zeros > 0 { bits.take(zeros) } else { 0 };
                break;
            }
            // Over `zeros` coefficients that are still 0. The others get their bit.
            while k <= scan.to {
                let v = &mut b[usize::from(ZIGZAG[k])];
                if *v != 0 {
                    more(bits, v);
                } else if zeros == 0 {
                    *v = new;
                    k += 1;
                    break;
                } else {
                    zeros -= 1;
                }
                k += 1;
            }
        }
    }
    if *run > 0 {
        for &z in &ZIGZAG[k.min(64)..=scan.to] {
            let v = &mut b[usize::from(z)];
            if *v != 0 {
                more(bits, v);
            }
        }
        *run -= 1;
    }
}

/// `name` runs `body` with the instructions of the processor.
macro_rules! wide {
    ($name:ident, $body:ident, ($($a:ident: $t:ty),*)) => {
        fn $name($($a: $t),*) {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                fn with($($a: $t),*) {
                    $body($($a),*);
                }
                if std::arch::is_x86_feature_detected!("avx2") {
                    // SAFETY: the processor has the feature.
                    return unsafe { with($($a),*) };
                }
            }
            $body($($a),*);
        }
    };
}

wide!(idct_all, idct_body, (b: &[i16; 64], quant: &[u16; 64], out: &mut [u8], stride: usize));
wide!(finish, finish_body, (color: Color, a: &[u8], b: &[u8], c: &[u8], d: &[u8], out: &mut [u32]));
wide!(both, both_body, (near: &[u8], far: &[u8], sums: &mut Vec<i16>, out: &mut [u8]));
wide!(across, across_body, (near: &[u8], out: &mut [u8]));

/// The samples of a block, `side` in each direction, at the start of `out`. `flat`: it has the first coefficient only.
#[inline(always)]
fn idct(b: &[i16; 64], quant: &[u16; 64], flat: bool, out: &mut [u8], stride: usize, side: usize) {
    if side < 8 {
        return idct_small(b, quant, flat, out, stride, side);
    }
    if flat {
        let v = ((i32::from(b[0].wrapping_mul(quant[0] as i16)) + 4 >> 3) + 128).clamp(0, 255) as u8;
        return out.chunks_mut(stride).take(8).for_each(|row| row[..8].fill(v));
    }
    idct_all(b, quant, out, stride);
}

/// `idct` for a smaller picture.
fn idct_small(b: &[i16; 64], quant: &[u16; 64], flat: bool, out: &mut [u8], stride: usize, side: usize) {
    if flat || side == 1 {
        let v = ((i32::from(b[0].wrapping_mul(quant[0] as i16)) + 4 >> 3) + 128).clamp(0, 255) as u8;
        return out.chunks_mut(stride).take(side).for_each(|row| row[..side].fill(v));
    }
    if side == 4 { shrink(b, quant, out, stride, four, 1) } else { shrink(b, quant, out, stride, two, 2) }
}

/// The two passes of a smaller block. `line` makes `N` numbers from 8, with `13 + more` bits after the point.
fn shrink<const N: usize>(b: &[i16; 64], quant: &[u16; 64], out: &mut [u8], stride: usize, line: fn([W<i32>; 8]) -> [W<i32>; N], more: usize) {
    let mut rows = [[W(0); 8]; N];
    for x in 0..8 {
        let v = line(std::array::from_fn(|y| W(i32::from(b[y * 8 + x].wrapping_mul(quant[y * 8 + x] as i16)))));
        for (row, v) in rows.iter_mut().zip(v) {
            row[x] = v + W(1 << (10 + more)) >> (11 + more);
        }
    }
    for (row, out) in rows.into_iter().zip(out.chunks_mut(stride)) {
        for (o, v) in out.iter_mut().zip(line(row)) {
            *o = ((v + W(1 << (17 + more)) >> (18 + more)).0 + 128).clamp(0, 255) as u8;
        }
    }
}

fn four(v: [W<i32>; 8]) -> [W<i32>; 4] {
    let (dc, even) = (v[0] << 14, v[2] * W(15137) - v[6] * W(6270));
    let a = v[1] * W(8697) - v[3] * W(17799) + v[5] * W(11893) - v[7] * W(1730);
    let b = v[1] * W(20995) + v[3] * W(7373) - v[5] * W(4926) - v[7] * W(4176);
    [dc + even + b, dc - even + a, dc - even - a, dc + even - b]
}

fn two(v: [W<i32>; 8]) -> [W<i32>; 2] {
    let (dc, odd) = (v[0] << 15, v[1] * W(29692) - v[3] * W(10426) + v[5] * W(6967) - v[7] * W(5906));
    [dc + odd, dc - odd]
}

type Rows = [[W<i32>; 8]; 8];

/// One pass over the 8 columns, down to numbers with `bits` less.
#[inline(always)]
fn pass(r: &Rows, bits: usize) -> Rows {
    let mut o = [[W(0); 8]; 8];
    let half = W(1 << (bits - 1));
    for i in 0..8 {
        let z = (r[2][i] + r[6][i]) * W(4433);
        let (e2, e3) = (z - r[6][i] * W(15137), z + r[2][i] * W(6270));
        let (e0, e1) = ((r[0][i] + r[4][i]) * W(8192) + half, (r[0][i] - r[4][i]) * W(8192) + half);
        let even = [e0 + e3, e1 + e2, e1 - e2, e0 - e3];
        let (a, b, c, d) = (r[7][i], r[5][i], r[3][i], r[1][i]);
        let z5 = (a + c + b + d) * W(9633);
        let (z1, z2) = ((a + d) * W(-7373), (b + c) * W(-20995));
        let (z3, z4) = ((a + c) * W(-16069) + z5, (b + d) * W(-3196) + z5);
        let odd = [d * W(12299) + z1 + z4, c * W(25172) + z2 + z3, b * W(16819) + z2 + z4, a * W(2446) + z1 + z3];
        o[0][i] = even[0] + odd[0] >> bits;
        o[1][i] = even[1] + odd[1] >> bits;
        o[2][i] = even[2] + odd[2] >> bits;
        o[3][i] = even[3] + odd[3] >> bits;
        o[4][i] = even[3] - odd[3] >> bits;
        o[5][i] = even[2] - odd[2] >> bits;
        o[6][i] = even[1] - odd[1] >> bits;
        o[7][i] = even[0] - odd[0] >> bits;
    }
    o
}

#[inline(always)]
fn turned(r: &Rows) -> Rows {
    let mut o = [[W(0); 8]; 8];
    for y in 0..8 {
        for x in 0..8 {
            o[x][y] = r[y][x];
        }
    }
    o
}

#[inline(always)]
fn idct_body(b: &[i16; 64], quant: &[u16; 64], out: &mut [u8], stride: usize) {
    let mut r = [[W(0); 8]; 8];
    for (i, (b, q)) in b.iter().zip(quant).enumerate() {
        r[i / 8][i % 8] = W(i32::from(b.wrapping_mul(*q as i16)));
    }
    let r = turned(&pass(&turned(&pass(&r, 11)), 18));
    for (row, out) in r.iter().zip(out.chunks_mut(stride)) {
        for (v, o) in row.iter().zip(&mut out[..8]) {
            *o = (v.0 + 128).clamp(0, 255) as u8;
        }
    }
}

/// Grow the row `near` of a component to the width of the picture. `far`: the row above it, or the one below it.
fn grow<'a>(how: Grow, near: &[u8], far: impl Fn() -> &'a [u8], below: bool, sums: &mut Vec<i16>, out: &mut Vec<u8>) {
    match how {
        Grow::No => out[..near.len()].copy_from_slice(near),
        Grow::Copies(n) => out.chunks_mut(n as usize).zip(near).for_each(|(o, v)| o.fill(*v)),
        Grow::Tall => {
            let half = if below { 2 } else { 1 };
            for ((o, n), f) in out.iter_mut().zip(near).zip(far()) {
                *o = (u16::from(*n) * 3 + u16::from(*f) + half >> 2) as u8;
            }
        }
        Grow::Wide => across(near, out),
        Grow::Both => both(near, far(), sums, out),
    }
}

#[inline(always)]
fn across_body(near: &[u8], out: &mut [u8]) {
    let (n, v) = (near.len(), |i: usize| u16::from(near[i]));
    for (o, w) in out[2..].as_chunks_mut::<2>().0.iter_mut().zip(near.windows(3)) {
        let mid = u16::from(w[1]) * 3;
        *o = [(mid + u16::from(w[0]) + 1 >> 2) as u8, (mid + u16::from(w[2]) + 2 >> 2) as u8];
    }
    (out[0], out[1]) = (near[0], (v(0) * 3 + v(1) + 2 >> 2) as u8);
    (out[n * 2 - 2], out[n * 2 - 1]) = ((v(n - 1) * 3 + v(n - 2) + 1 >> 2) as u8, near[n - 1]);
}

#[inline(always)]
fn both_body(near: &[u8], far: &[u8], sums: &mut Vec<i16>, out: &mut [u8]) {
    sums.clear();
    sums.extend(near.iter().zip(far).map(|(n, f)| i16::from(*n) * 3 + i16::from(*f)));
    let (n, s) = (sums.len(), &sums[..]);
    for (o, w) in out[2..].as_chunks_mut::<2>().0.iter_mut().zip(s.windows(3)) {
        *o = [(w[1] * 3 + w[0] + 8 >> 4) as u8, (w[1] * 3 + w[2] + 7 >> 4) as u8];
    }
    (out[0], out[1]) = ((s[0] * 4 + 8 >> 4) as u8, (s[0] * 3 + s[1] + 7 >> 4) as u8);
    (out[n * 2 - 2], out[n * 2 - 1]) = ((s[n - 1] * 3 + s[n - 2] + 8 >> 4) as u8, (s[n - 1] * 4 + 7 >> 4) as u8);
}

#[derive(Clone, Copy)]
enum Color {
    Gray,
    Rgb,
    Ycc,
    /// The four colors are the light that is left, as Adobe writes them.
    Cmyk,
    Ycck,
}

#[inline(always)]
fn ycc(y: u8, cb: u8, cr: u8) -> [i32; 3] {
    let (y, cb, cr) = (i32::from(y), i32::from(cb) - 128, i32::from(cr) - 128);
    [y + (91881 * cr + 32768 >> 16), y + (-22554 * cb - 46802 * cr + 32768 >> 16), y + (116130 * cb + 32768 >> 16)].map(|v| v.clamp(0, 255))
}

#[inline(always)]
fn finish_body(color: Color, a: &[u8], b: &[u8], c: &[u8], d: &[u8], out: &mut [u32]) {
    let n = out.len();
    match color {
        Color::Gray => out.iter_mut().zip(a).for_each(|(o, &y)| *o = argb(255, y, y, y)),
        Color::Rgb => out.iter_mut().zip(a).zip(b).zip(c).for_each(|(((o, &r), &g), &b)| *o = argb(255, r, g, b)),
        Color::Ycc => {
            for (((o, &y), &cb), &cr) in out.iter_mut().zip(&a[..n]).zip(&b[..n]).zip(&c[..n]) {
                let [r, g, b] = ycc(y, cb, cr);
                *o = argb(255, r as u8, g as u8, b as u8);
            }
        }
        Color::Cmyk | Color::Ycck => {
            for (i, o) in out.iter_mut().enumerate() {
                let light = if matches!(color, Color::Cmyk) { [a[i], b[i], c[i]].map(i32::from) } else { ycc(a[i], b[i], c[i]).map(|v| 255 - v) };
                let [r, g, b] = light.map(|v| (v * i32::from(d[i]) / 255) as u8);
                *o = argb(255, r, g, b);
            }
        }
    }
}
