//! Glyphs: the font file, and a cache of rasterised glyphs.
//!
//! Layout measures with the advance widths of the face (`bare_layout::font`: 0.6 em for Noto Sans Mono, the numbers of `hmtx`
//! for Noto Sans). Paint draws the outlines of the same face, and it puts each letter where layout says.
//!
//! The faces are subsets of Noto Sans Mono, Noto Sans and Noto Serif, each Regular and Bold (Basic Latin, Latin-1, the punctuation
//! block, currency signs with the rupee, and for Mono also arrows, a few math signs and the geometric shapes; 26 to 32 KB each),
//! built into the program with `include_bytes!`. Both Mono files have the same advance, so bold Mono text keeps its width. Noto Sans
//! lacks the arrows, the math signs and the shapes: they are drawn with the Noto Sans Mono glyph (layout gives them 0.6 em).
//! A fifth face, a subset of Noto Sans Symbols2
//! (4 KB: check marks, crosses, stars, the menu and warning signs), draws the characters that the other faces lack: it is
//! the last fallback. A fourth face, a subset of Noto Sans Arabic (86 KB, the Arabic blocks), draws Arabic letters; it is
//! read on the first Arabic letter. Two more faces, Noto Sans Malayalam Regular and Bold (`bare_layout::shape`), draw
//! Malayalam for every face, read on the first Malayalam letter. `crate::text` draws a Malayalam cluster with the glyphs that it is shaped to. No system font is read. The licenses are `data/fonts/OFL*.txt`.
//! A letter that none of the faces has (Chinese, Japanese, Korean, emoji) is not drawn (a gap in `docs/internal/resources.md`).
//!
//! Why a cache: filling an outline is the costly part of text. A page repeats the same letters at the same size, so
//! each (glyph, size, quarter pixel) is filled once into a coverage mask, and every use is a blit of the mask.
//! Chrome (Skia) keeps a glyph cache with subpixel positions in the same way.
//!
//! A mask holds the numbers that Chrome gets with no hinting and gray smoothing: `Glyphs::fill` rounds the points as FreeType does,
//! `analytic` fills them as Skia does, and `contrast` is the last step of Skia.

use crate::analytic::{self, Seg};
use crate::glyf::Part;
use ab_glyph::{Font as _, FontRef, GlyphId, OutlineCurve};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

static REGULAR: &[u8] = include_bytes!("../../../data/fonts/NotoSansMono-Regular-subset.ttf");
static BOLD: &[u8] = include_bytes!("../../../data/fonts/NotoSansMono-Bold-subset.ttf");
static SANS_REGULAR: &[u8] = include_bytes!("../../../data/fonts/NotoSans-Regular-subset.ttf");
static SANS_BOLD: &[u8] = include_bytes!("../../../data/fonts/NotoSans-Bold-subset.ttf");
static SYMBOLS: &[u8] = include_bytes!("../../../data/fonts/NotoSansSymbols2-subset.ttf");
static SERIF_REGULAR: &[u8] = include_bytes!("../../../data/fonts/NotoSerif-Regular-subset.ttf");
static SERIF_BOLD: &[u8] = include_bytes!("../../../data/fonts/NotoSerif-Bold-subset.ttf");
static ARABIC: &[u8] = include_bytes!("../../../data/fonts/NotoSansArabic-subset.ttf");

/// The face of a glyph: 0 Mono regular, 1 Mono bold, 2 symbols, 3 Arabic, 4 Sans regular, 5 Sans bold, 6 Serif regular, 7 Serif bold, 8 Malayalam regular, 9 Malayalam bold.
///
/// A web face is `WEB + n` for the instance number `n` of the page (`bare_layout::web`). The cache key has 9 bits for it (4 bits at 4 and
/// 5 bits at 27), so `web::MAX_INSTANCES` fit.
pub type FaceId = u16;

/// The first face id of a web instance.
pub const WEB: FaceId = 16;

/// How many places a glyph can take between two pixels. Skia uses 4 as well.
pub const SUBPIXELS: f32 = 4.0;

/// The cache stops here and starts again from empty. A page with many sizes (a zoom) cannot make it grow without limit.
const MAX_BYTES: usize = 8 << 20;

/// A hash for a key that is a number: one multiply. The standard hash (SipHash) costs more than the lookup is worth.
#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// Where the mask of one glyph is: `w * h` bytes at `at` in `Glyphs::masks`. `left` and `top` are from the pen
/// (the baseline, at the whole pixel left of the glyph) to the first pixel of the mask.
#[derive(Clone, Copy)]
pub struct Entry {
    pub at: u32,
    pub w: u16,
    pub h: u16,
    pub left: i16,
    pub top: i16,
}

/// One font file.
struct Face {
    data: &'static [u8],
    font: FontRef<'static>,
    /// The glyph of each ASCII letter, so the common case needs no search in the font's character table.
    ascii: [u16; 128],
}

impl Face {
    fn new(data: &'static [u8]) -> Face {
        let font = FontRef::try_from_slice(data).expect("the built-in font is a valid TrueType file");
        let mut ascii = [0u16; 128];
        for (c, id) in ascii.iter_mut().enumerate() {
            *id = font.glyph_id(c as u8 as char).0;
        }
        Face { data, font, ascii }
    }
}

/// The Arabic face, made on the first Arabic letter: a page with no Arabic never pays for it.
fn arabic_face() -> &'static Face {
    static FACE: std::sync::OnceLock<Face> = std::sync::OnceLock::new();
    FACE.get_or_init(|| Face::new(ARABIC))
}

/// The Malayalam faces, Regular and Bold, made on the first Malayalam letter: a page with no Malayalam never pays for them.
fn malayalam_faces() -> &'static [Face; 2] {
    static FACES: std::sync::OnceLock<[Face; 2]> = std::sync::OnceLock::new();
    FACES.get_or_init(|| [Face::new(bare_layout::shape::REGULAR), Face::new(bare_layout::shape::BOLD)])
}

/// The Noto Serif faces, Regular and Bold, made on the first serif letter: a page with no serif text never pays for them.
fn serif_faces() -> &'static [Face; 2] {
    static FACES: std::sync::OnceLock<[Face; 2]> = std::sync::OnceLock::new();
    FACES.get_or_init(|| [Face::new(SERIF_REGULAR), Face::new(SERIF_BOLD)])
}

pub struct Glyphs {
    /// Noto Sans Mono Regular and Bold, and Symbols2.
    faces: [Face; 3],
    /// Noto Sans Regular and Bold.
    sans: [Face; 2],
    entries: HashMap<u64, Entry, BuildHasherDefault<Fx>>,
    /// All masks, one after the other: no allocation for each glyph.
    masks: Vec<u8>,
    /// The color glyphs. The entry of one has the width 0, the height 1, and its number at `at`.
    pictures: Vec<crate::emoji::Picture>,
    /// `SLANT` while text with `font-style: italic` is drawn, else 0. It is a part of the key of a mask.
    slant: u64,
    /// `HEAVY` while a face with no bold is drawn heavier. It is a part of the key of a mask.
    bold: u64,
    /// How bright the text is, 0 to 7, at `INK`. It is a part of the key of a mask.
    ink: u64,
    /// The set of web instances that the masks are of (`bare_layout::web::generation`).
    web: u32,
}

/// The bit of the key of a mask that is slanted.
const SLANT: u64 = 1 << 2;
/// The bit of the key of a mask that is emboldened.
const HEAVY: u64 = 1 << 3;
/// Where the brightness of the text is in the key of a mask: three bits.
const INK: u32 = 24;
/// How far a slanted letter leans: a quarter of its height, as Chrome does for a face with no italic.
pub const LEAN: f32 = 0.25;

impl Glyphs {
    /// Are the next letters slanted?
    pub fn leaning(&self) -> bool {
        self.slant != 0
    }

    /// Before text of a web face: the masks of another set of faces go, as the numbers of the instances start again with each set.
    pub fn web_faces(&mut self) {
        let now = bare_layout::web::generation();
        if self.web != now {
            self.web = now;
            self.entries.clear();
            self.masks.clear();
            self.pictures.clear();
        }
    }

    /// Draw the next letters with a heavier outline, or not (`synthetic_bold`).
    pub fn embolden(&mut self, on: bool) {
        self.bold = if on { HEAVY } else { 0 };
    }

    /// Draw the next letters slanted, or not. The faces have no italic.
    pub fn lean(&mut self, on: bool) {
        self.slant = if on { SLANT } else { 0 };
    }

    /// The next letters have this color. The mask depends on how bright it is, as in Chrome (`contrast`).
    pub fn color(&mut self, color: u32) {
        // Three bits of each channel, spread over 0 to 255 again: Skia does this first (`SkMaskGamma::CanonicalColor`).
        let [b, g, r, _] = color.to_le_bytes().map(|c| {
            let c = c as u32 >> 5;
            c << 5 | c << 2 | c >> 1
        });
        self.ink = (((r * 54 + g * 183 + b * 19) >> 8 >> 5) as u64) << INK;
    }

    pub fn new() -> Glyphs {
        Glyphs {
            faces: [Face::new(REGULAR), Face::new(BOLD), Face::new(SYMBOLS)],
            sans: [Face::new(SANS_REGULAR), Face::new(SANS_BOLD)],
            slant: 0,
            bold: 0,
            ink: 0,
            web: 0,
            entries: HashMap::default(), masks: Vec::new(), pictures: Vec::new() }
    }

    /// The font of a face id.
    fn font(&self, id: FaceId) -> &Face {
        match id {
            3 => arabic_face(),
            8 | 9 => &malayalam_faces()[id as usize - 8],
            4 | 5 => &self.sans[id as usize - 4],
            6 | 7 => &serif_faces()[id as usize - 6],
            _ => &self.faces[id as usize],
        }
    }

    /// The face and the glyph of a character, in the face that layout measured with (`face`), or in a fallback when that face lacks it.
    /// The glyph 0 is the "missing" glyph: no face has an outline for it.
    pub fn glyph(&self, face: bare_layout::font::Face, c: char) -> (FaceId, u16) {
        use bare_layout::font::Face as F;
        let face = face.built_in();
        let main: FaceId = match face {
            F::Mono => 0,
            F::MonoBold => 1,
            F::Sans | F::Upright => 4,
            F::SansBold => 5,
            F::Serif => 6,
            F::SerifBold => 7,
            _ => 4,
        };
        let font = self.font(main);
        let id = match c as usize {
            i if i < 128 => font.ascii[i],
            _ => font.font.glyph_id(c).0,
        };
        if id == 0 { return self.fallback(face, c); }
        (main, id)
    }

    /// Arabic letters come from the Arabic face, Malayalam letters from the Malayalam face. Noto Sans lacks the arrows, the math signs and the shapes that Noto Sans Mono has: they
    /// come from Noto Sans Mono. Then the symbols face, and no glyph.
    #[cold]
    #[inline(never)]
    fn fallback(&self, face: bare_layout::font::Face, c: char) -> (FaceId, u16) {
        use bare_layout::font::Face as F;
        if matches!(c as u32, 0x0600..=0x06ff | 0x0750..=0x077f | 0x08a0..=0x08ff | 0xfb50..=0xfdff | 0xfe70..=0xfeff) {
            return (3, arabic_face().font.glyph_id(c).0);
        }
        if bare_layout::shape::is_malayalam(c) {
            let bold = face.is_bold() as usize;
            return (8 + bold as FaceId, malayalam_faces()[bold].font.glyph_id(c).0);
        }
        let bold = matches!(face, F::MonoBold | F::SansBold | F::SerifBold) as FaceId;
        if !face.is_mono() {
            let id = self.faces[bold as usize].font.glyph_id(c).0;
            if id != 0 { return (bold, id); }
        }
        if c as u32 >= 0x2000 { return (2, self.faces[2].font.glyph_id(c).0); }
        (bold, 0)
    }

    /// The mask of a glyph at `size` pixels and a place `sub` quarters of a pixel right of a whole pixel. Made on the first call.
    pub fn get(&mut self, face: FaceId, id: u16, size: f32, sub: u8) -> Entry {
        let key = (size.to_bits() as u64) << 32 | (face as u64 >> 4) << 27 | (id as u64) << 8 | (face as u64 & 15) << 4 | sub as u64 | self.slant | self.bold | self.ink;
        if let Some(&e) = self.entries.get(&key) {
            return e;
        }
        if self.masks.len() > MAX_BYTES {
            self.entries.clear();
            self.masks.clear();
            self.pictures.clear();
        }
        let e = self.fill(face, id, size, sub);
        self.entries.insert(key, e);
        e
    }

    fn fill(&mut self, face: FaceId, id: u16, size: f32, sub: u8) -> Entry {
        if face >= WEB {
            return self.fill_web(face - WEB, id, size, sub);
        }
        // Not `self.font(face)`: that would borrow all of `self`, and `masks` changes below.
        let face = match face {
            3 => arabic_face(),
            8 | 9 => &malayalam_faces()[face as usize - 8],
            4 | 5 => &self.sans[face as usize - 4],
            6 | 7 => &serif_faces()[face as usize - 6],
            _ => &self.faces[face as usize],
        };
        let at = self.masks.len() as u32;
        let none = Entry { at, w: 0, h: 0, left: 0, top: 0 };
        // A space has no outline.
        let Some(outline) = face.font.outline(GlyphId(id)) else { return none };
        let k = bare_layout::font::cut(size) / face.font.units_per_em().unwrap_or(1000.0);
        let lean = if self.slant == 0 { 0.0 } else { LEAN };
        let dx = sub as f32 / SUBPIXELS;
        let mut segs = rounded(&outline.curves, (face.data, 0), id, k, false);
        // A slanted letter leans after the points are rounded: its points are not on the 1/64 grid.
        segs.iter_mut().for_each(|s| s.each(|p| p.0 += dx - p.1 * lean));
        let Some([x0, y0, x1, y1]) = analytic::bounds(&segs) else { return none };
        // A glyph of 10,000 px (the biggest font size) would make a mask of 100 MB: draw nothing at that size.
        let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
        if w > analytic::MAX_SIDE || h > analytic::MAX_SIDE || w * h > 1 << 20 {
            return none;
        }
        for s in &mut segs {
            s.each(|p| *p = (p.0 - x0, p.1 - y0));
        }
        self.masks.resize(self.masks.len() + w * h, 0);
        let mask = &mut self.masks[at as usize..];
        analytic::fill(&segs, mask, w, h);
        let table = contrast((self.ink >> INK) as usize);
        for c in mask {
            *c = table[*c as usize];
        }
        Entry { at, w: w as u16, h: h as u16, left: x0 as i16, top: y0 as i16 }
    }

    /// The mask of a glyph of the web instance `n`, filled as a built-in glyph is (`analytic::fill`). The file is read from the set of the
    /// page on each miss: `FontRef` borrows it, and the parse reads only the table directory, so no copy of a file of up to 16 MiB is kept here.
    fn fill_web(&mut self, n: FaceId, id: u16, size: f32, sub: u8) -> Entry {
        let at = self.masks.len() as u32;
        let empty = Entry { at, w: 0, h: 0, left: 0, top: 0 };
        let (slant, bold) = (self.slant != 0, self.bold != 0);
        let table = contrast((self.ink >> INK) as usize);
        let masks = &mut self.masks;
        let pictures = &mut self.pictures;
        bare_layout::web::instance_of(n, |inst, bytes| {
            use ab_glyph::VariableFont;
            let Ok(mut font) = FontRef::try_from_slice_and_index(bytes, inst.index) else { return empty };
            for (tag, v) in &inst.coords {
                font.set_variation(tag, *v);
            }
            let Some(upem) = font.units_per_em() else { return empty };
            let Some(outline) = font.outline(GlyphId(id)) else {
                let Some(p) = crate::emoji::picture(&font, id, size * inst.adjust, sub as f32 / SUBPIXELS) else { return empty };
                // Its bytes count for the limit of the cache.
                masks.resize(masks.len() + p.px.len() * 4, 0);
                pictures.push(p);
                return Entry { at: pictures.len() as u32 - 1, w: 0, h: 1, left: 0, top: 0 };
            };
            let k = bare_layout::font::cut(size) * inst.adjust / upem;
            let mut segs = rounded(&outline.curves, (bytes, inst.index), id, k, !inst.coords.is_empty());
            let lean = if slant { LEAN } else { 0.0 };
            let dx = sub as f32 / SUBPIXELS;
            segs.iter_mut().for_each(|s| s.each(|p| *p = (p.0 + dx - p.1 * lean, p.1)));
            if bold {
                heavier(&mut segs, size);
            }
            let Some([x0, y0, x1, y1]) = analytic::bounds(&segs) else { return empty };
            let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
            if w > analytic::MAX_SIDE || h > analytic::MAX_SIDE || w * h > 1 << 20 {
                return empty;
            }
            masks.resize(masks.len() + w * h, 0);
            let mask = &mut masks[at as usize..];
            segs.iter_mut().for_each(|s| s.each(|p| *p = (p.0 - x0, p.1 - y0)));
            analytic::fill(&segs, mask, w, h);
            for c in mask.iter_mut() {
                *c = table[*c as usize];
            }
            Entry { at, w: w as u16, h: h as u16, left: x0 as i16, top: y0 as i16 }
        })
        .unwrap_or(empty)
    }

    pub(crate) fn picture(&self, e: Entry) -> &crate::emoji::Picture {
        &self.pictures[e.at as usize]
    }

    pub fn mask(&self, e: Entry) -> &[u8] {
        &self.masks[e.at as usize..e.at as usize + e.w as usize * e.h as usize]
    }

    /// How many glyphs are cached, and how many bytes their masks take.
    pub fn stats(&self) -> (usize, usize) {
        (self.entries.len(), self.masks.len())
    }
}

/// Is the outline one convex shape of straight lines, for example an `l` or a dash?
fn is_plain(segs: &[Seg]) -> bool {
    let n = segs.len();
    let mut turns = (0..n).map(|i| {
        let (Seg::Line(a, b), Seg::Line(c, d)) = (segs[i], segs[(i + 1) % n]) else { return f32::NAN };
        if b != c { f32::NAN } else { (b.0 - a.0) * (d.1 - c.1) - (b.1 - a.1) * (d.0 - c.0) }
    }).filter(|t| *t != 0.0).peekable();
    turns.peek().copied().is_some_and(|t| turns.all(|u| u * t > 0.0))
}

/// The outline of a letter with a line drawn along it, as Skia makes a letter bold: the line is 1/24 of the size wide up to 9 px, and 1/32 of it from
/// 36 px.
fn heavier(segs: &mut Vec<Seg>, size: f32) {
    let wide = size * (1.0 / 24.0 + (size.clamp(9.0, 36.0) - 9.0) / 27.0 * (1.0 / 32.0 - 1.0 / 24.0));
    let line = crate::stroke::along(segs, wide / 2.0);
    if is_plain(segs) {
        // The outer side of the line holds the rest. Skia leaves the rest out, and that changes the pixels at the edges.
        let tall = |s: &[Seg]| s.iter().fold(f32::MIN, |m, s| m.max(s.start().1)) - s.iter().fold(f32::MAX, |m, s| m.min(s.start().1));
        *segs = line.chunk_by(|a, b| a.end() == b.start()).max_by(|a, b| tall(a).total_cmp(&tall(b))).unwrap_or_default().to_vec();
        return;
    }
    // The line turns clockwise. The letter must turn the same way, or one takes the other away.
    let turn: f32 = segs.iter().map(|s| (s.start(), s.end())).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    if turn < 0.0 {
        segs.iter_mut().for_each(|s| {
            *s = match *s {
                Seg::Line(a, b) => Seg::Line(b, a),
                Seg::Quad(a, b, c) => Seg::Quad(c, b, a),
                Seg::Cubic(a, b, c, d) => Seg::Cubic(d, c, b, a),
                Seg::Conic(a, b, c, w) => Seg::Conic(c, b, a, w),
            }
        });
    }
    segs.extend(line);
}

/// The curves of a glyph at `k` pixels for a font unit, with y down. Chrome gets a point from FreeType in 1/64 pixel. The end of a curve that is
/// halfway between two control points is not in the font file: it is halfway between the rounded ones. The file comes with the number of the
/// face in it. `varied`: the axes of the font moved the points. FreeType then keeps them in 1/64 font unit, and rounds twice more when it scales them
/// (`TT_Process_Simple_Glyph`).
fn rounded(curves: &[OutlineCurve], (file, face): (&[u8], u32), id: u16, k: f32, varied: bool) -> Vec<Seg> {
    // `ab_glyph` ends each contour with a line, also when it is closed already. It would hide that the last curve meets the first one.
    let curves: Vec<OutlineCurve> = curves.iter().filter(|c| !matches!(c, OutlineCurve::Line(a, b) if a == b)).cloned().collect();
    let mut real = Vec::new();
    crate::glyf::real_points(file, face, id, k * 64.0, Part::default(), 0, &mut real);
    let is = |p: ab_glyph::Point| real.iter().find(|r| r.0 == (p.x as i32, p.y as i32));
    // The part that each contour is in, from its first point that is in the file.
    let mut parts = vec![Part::default(); curves.len()];
    if real.iter().any(|r| r.1 != Part::default()) {
        let mut from = 0;
        for i in 0..curves.len() {
            if curves.get(i + 1).is_none_or(|next| next.start() != curves[i].end()) {
                let part = curves[from..=i].iter().find_map(|c| is(c.start())).map_or(Part::default(), |r| r.1);
                parts[from..=i].fill(part);
                from = i + 1;
            }
        }
    }
    let scale = |v: f32| if varied { ((((v * 64.0).round() * k * 64.0).round() + 32.0) / 64.0).floor() } else { (v * k * 64.0).round() };
    // The numbers of a point that was moved are not whole, so the middle of two is not exact.
    let near = if varied { 1.0 / 64.0 } else { 0.0 };
    let to = |p: ab_glyph::Point, Part { at, moved }: Part| {
        let (x, y) = (scale(p.x - at.0 as f32) + moved.0, scale(p.y - at.1 as f32) + moved.1);
        (x / 64.0, -y / 64.0)
    };
    let mut segs: Vec<Seg> = curves.iter().zip(&parts).map(|(c, &part)| {
        let to = |p| to(p, part);
        match *c {
            OutlineCurve::Line(a, b) => Seg::Line(to(a), to(b)),
            OutlineCurve::Quad(a, b, c) => Seg::Quad(to(a), to(b), to(c)),
            OutlineCurve::Cubic(a, b, c, d) => Seg::Cubic(to(a), to(b), to(c), to(d)),
        }
    }).collect();
    // `first`: the first curve of the contour. The last curve of the contour meets it.
    let mut first = 0;
    for i in 0..segs.len() {
        let mut next = i + 1;
        if next == segs.len() || curves[i].end() != curves[next].start() {
            next = std::mem::replace(&mut first, next);
        }
        let (OutlineCurve::Quad(_, b, c), OutlineCurve::Quad(d, e, _)) = (&curves[i], &curves[next]) else { continue };
        if c == d && (b.x + e.x - 2.0 * c.x).abs() <= near && (b.y + e.y - 2.0 * c.y).abs() <= near && is(*c).is_none() {
            let (p, q) = (to(*b, parts[i]), to(*e, parts[next]));
            let mid = (((p.0 + q.0) * 32.0).trunc() / 64.0, ((p.1 + q.1) * 32.0).trunc() / 64.0);
            if let Seg::Quad(.., end) = &mut segs[i] { *end = mid; }
            if let Seg::Quad(start, ..) = &mut segs[next] { *start = mid; }
        }
    }
    segs
}

/// The two ends of a curve.
trait Ends {
    fn start(&self) -> ab_glyph::Point;
    fn end(&self) -> ab_glyph::Point;
}

impl Ends for OutlineCurve {
    fn start(&self) -> ab_glyph::Point {
        match *self { OutlineCurve::Line(a, _) | OutlineCurve::Quad(a, ..) | OutlineCurve::Cubic(a, ..) => a }
    }
    fn end(&self) -> ab_glyph::Point {
        match *self { OutlineCurve::Line(_, b) | OutlineCurve::Quad(_, _, b) | OutlineCurve::Cubic(_, _, _, b) => b }
    }
}

/// The coverage that Chrome draws for each coverage of a letter, for text of brightness `ink` (0 black, 7 white). Skia
/// (`SkMaskGamma.cpp`) guesses that the background is the opposite of the text. It adds contrast to dark text, then blends
/// with a gamma. The numbers are those of Chrome on Linux: a contrast of 0.2, and a gamma of 1.2 kept in 1/64.
fn contrast(ink: usize) -> &'static [u8; 256] {
    static TABLES: [std::sync::OnceLock<[u8; 256]>; 8] = [const { std::sync::OnceLock::new() }; 8];
    TABLES[ink].get_or_init(|| {
        const GAMMA: f32 = 76.0 / 64.0;
        let src = (ink << 5 | ink << 2 | ink >> 1) as f32 / 255.0;
        let dst = 1.0 - src;
        let (lin_src, lin_dst) = (src.powf(GAMMA), dst.powf(GAMMA));
        std::array::from_fn(|i| {
            let a = i as f32 / 255.0;
            let a = a + (1.0 - a) * 0.2 * lin_dst * a;
            let out = (lin_src * a + (1.0 - a) * lin_dst).powf(1.0 / GAMMA);
            (255.0 * (out - dst) / (src - dst)).round() as u8
        })
    })
}

/// The first and the last x, from the pen, where the letter `c` meets the rows `band` (y down from the baseline): an underline leaves a gap there.
pub fn gap(face: bare_layout::font::Face, c: char, size: f32, slant: bool, band: (f32, f32)) -> Option<(f32, f32)> {
    let g = shared();
    let (id, glyph) = g.glyph(face, c);
    kept((0, id, glyph, size.to_bits(), slant, band.0.to_bits(), band.1.to_bits()), || {
        crossed(&built_curves(id, glyph, size, slant)?, band)
    })
}

/// The outline of the letter `c` in pixels from its pen, with y down.
pub fn outline(face: bare_layout::font::Face, c: char, size: f32, slant: bool) -> Option<Vec<Seg>> {
    let (id, glyph) = shared().glyph(face, c);
    built_curves(id, glyph, size, slant)
}

fn built_curves(id: FaceId, glyph: u16, size: f32, slant: bool) -> Option<Vec<Seg>> {
    let font = &shared().font(id).font;
    let k = bare_layout::font::cut(size) / font.units_per_em().unwrap_or(1000.0);
    Some(leaned(&font.outline(GlyphId(glyph))?.curves, k, slant))
}

/// `gap` for the glyph `id` of the web instance `n`.
pub fn gap_web(n: u16, id: u16, size: f32, slant: bool, band: (f32, f32)) -> Option<(f32, f32)> {
    kept((bare_layout::web::generation(), WEB + n, id, size.to_bits(), slant, band.0.to_bits(), band.1.to_bits()), || {
        crossed(&outline_web(n, id, size, slant)?, band)
    })
}

/// `outline` for the glyph `id` of the web instance `n`.
pub fn outline_web(n: u16, id: u16, size: f32, slant: bool) -> Option<Vec<Seg>> {
    bare_layout::web::instance_of(n, |inst, bytes| {
        use ab_glyph::VariableFont;
        let mut font = FontRef::try_from_slice_and_index(bytes, inst.index).ok()?;
        for (tag, v) in &inst.coords {
            font.set_variation(tag, *v);
        }
        let k = bare_layout::font::cut(size) * inst.adjust / font.units_per_em()?;
        let mut segs = leaned(&font.outline(GlyphId(id))?.curves, k, slant && inst.synthetic_italic);
        if inst.synthetic_bold {
            heavier(&mut segs, size);
        }
        Some(segs)
    })?
}

/// The instance set (0 for a built-in face), the face, the glyph, the size, the slant and the band.
type GapKey = (u32, FaceId, u16, u32, bool, u32, u32);

/// The answers are kept: a page asks for the same few letters.
fn kept(key: GapKey, make: impl FnOnce() -> Option<(f32, f32)>) -> Option<(f32, f32)> {
    thread_local!(static GAPS: std::cell::RefCell<HashMap<GapKey, Option<(f32, f32)>>> = Default::default());
    GAPS.with_borrow_mut(|gaps| {
        if gaps.len() > 4096 {
            gaps.clear();
        }
        *gaps.entry(key).or_insert_with(make)
    })
}

/// The curves at `k` pixels for a font unit, with y down.
fn leaned(curves: &[OutlineCurve], k: f32, slant: bool) -> Vec<Seg> {
    let lean = if slant { LEAN } else { 0.0 };
    let to = |p: ab_glyph::Point| ((p.x + p.y * lean) * k, -p.y * k);
    curves.iter().map(|c| match *c {
        OutlineCurve::Line(a, b) => Seg::Line(to(a), to(b)),
        OutlineCurve::Quad(a, b, c) => Seg::Quad(to(a), to(b), to(c)),
        OutlineCurve::Cubic(a, b, c, d) => Seg::Cubic(to(a), to(b), to(c), to(d)),
    }).collect()
}

/// The points of the outline in the band count, and the places where the outline crosses its two edges, as in Skia (`calculate_path_gap`).
fn crossed(segs: &[Seg], band: (f32, f32)) -> Option<(f32, f32)> {
    let (mut x0, mut x1) = (f32::MAX, f32::MIN);
    let mut add = |x: f32| (x0, x1) = (x0.min(x), x1.max(x));
    for seg in segs {
        let (points, n) = match *seg {
            Seg::Line(a, b) => ([a, b, (0.0, 0.0), (0.0, 0.0)], 2),
            Seg::Quad(a, b, c) | Seg::Conic(a, b, c, _) => ([a, b, c, (0.0, 0.0)], 3),
            Seg::Cubic(a, b, c, d) => ([a, b, c, d], 4),
        };
        let points = &points[..n];
        points.iter().filter(|p| band.0 < p.1 && p.1 < band.1).for_each(|p| add(p.0));
        let at = |t: f32| {
            let mut p = [(0.0, 0.0); 4];
            p[..n].copy_from_slice(points);
            for end in (1..n).rev() {
                for i in 0..end {
                    p[i] = (p[i].0 + (p[i + 1].0 - p[i].0) * t, p[i].1 + (p[i + 1].1 - p[i].1) * t);
                }
            }
            p[0]
        };
        // A line crosses in one place. A curve is cut in short lines.
        let steps = if n == 2 { 1 } else { 16 };
        let mut from = points[0];
        for i in 1..=steps {
            let end = at(i as f32 / steps as f32);
            for y in [band.0, band.1] {
                let t = (y - from.1) / (end.1 - from.1);
                if (0.0..1.0).contains(&t) {
                    add(from.0 + t * (end.0 - from.0));
                }
            }
            from = end;
        }
    }
    (x0 < x1).then_some((x0, x1))
}

/// The faces for a letter that is drawn from its outline. They are read on the first call: a page with no such text never pays for them.
fn shared() -> &'static Glyphs {
    static SHARED: std::sync::OnceLock<Glyphs> = std::sync::OnceLock::new();
    SHARED.get_or_init(Glyphs::new)
}

impl Default for Glyphs {
    fn default() -> Glyphs {
        Glyphs::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bare_layout::font::{self, Face as F};

    #[test]
    fn built_in_arabic_face_supplies_missing_letters() {
        let mut g = Glyphs::new();
        for c in ['ع', 'ب', 'ﻋ', 'ﷲ'] {
            let (face, id) = g.glyph(F::Sans, c);
            assert_eq!(face, 3, "{c}");
            assert_ne!(id, 0, "{c}");
            let entry = g.get(face, id, 20.0, 0);
            assert!(g.mask(entry).iter().any(|&v| v != 0), "{c}");
        }
    }

    #[test]
    fn letters_have_masks_and_spaces_do_not() {
        let mut g = Glyphs::new();
        let (face, a) = g.glyph(F::Mono, 'A');
        assert_ne!(a, 0);
        let e = g.get(face, a, 16.0, 0);
        assert!(e.w > 0 && e.h > 0);
        // The capital A of a 16 px font is about 11 px tall and sits on the baseline: its mask is above it.
        assert!(e.top < 0 && e.top > -16, "{}", e.top);
        assert!(g.mask(e).contains(&255));
        let (face, space) = g.glyph(F::Mono, ' ');
        let s = g.get(face, space, 16.0, 0);
        assert_eq!((s.w, s.h), (0, 0));
        // The same request is a hit: no new mask.
        let before = g.stats();
        g.get(face, a, 16.0, 0);
        assert_eq!(g.stats(), before);
        g.get(face, a, 16.0, 1);
        assert_eq!(g.stats().0, before.0 + 1);
        // The bold face has its own mask, with more ink.
        let (bface, bid) = g.glyph(F::MonoBold, 'A');
        let bold = g.get(bface, bid, 16.0, 0);
        let ink = |e| g.mask(e).iter().map(|&c| c as u32).sum::<u32>();
        assert!(ink(bold) > ink(e));
    }

    /// Noto Sans Mono: every letter is `LETTER` (0.6 em) wide, as layout measures it.
    #[test]
    fn the_mono_advance_is_the_layout_letter_width() {
        for data in [REGULAR, BOLD] {
            let font = FontRef::try_from_slice(data).unwrap();
            let units = font.units_per_em().unwrap();
            assert_eq!(font.h_advance_unscaled(font.glyph_id('m')) / units * 1000.0, font::LETTER as f32);
        }
    }

    /// The tables of `bare_layout::advances` (made by `tools/gen_font_advances.py`) hold the advance of each letter of the Noto Sans files, and
    /// `font::width_of` reads them. The font has 1000 units to the em, so the advance in `hmtx` is the layout unit.
    #[test]
    fn the_advance_tables_match_the_font_files() {
        use bare_layout::advances;
        for (data, face, ascii, rest) in [
            (SANS_REGULAR, F::Sans, &advances::REGULAR_ASCII[..], &advances::REGULAR[..]),
            (SANS_BOLD, F::SansBold, &advances::BOLD_ASCII[..], &advances::BOLD[..]),
            (SERIF_REGULAR, F::Serif, &advances::SERIF_ASCII[..], &advances::SERIF[..]),
            (SERIF_BOLD, F::SerifBold, &advances::SERIF_BOLD_ASCII[..], &advances::SERIF_BOLD[..]),
        ] {
            let font = FontRef::try_from_slice(data).unwrap();
            assert_eq!(font.units_per_em().unwrap(), 1000.0);
            // The invisible marks have no width, whatever the font says.
            let advance = |c: char| if matches!(c, '\u{2060}'..='\u{2064}') { 0.0 } else { font.h_advance_unscaled(font.glyph_id(c)) };
            // Each letter of the font is in the tables with its advance.
            let mut found = 0;
            for (id, c) in font.codepoint_ids() {
                assert_ne!(id.0, 0);
                if (c as usize) < 128 {
                    assert_eq!(ascii[c as usize] as f32, advance(c), "{c:?}");
                } else {
                    let at = rest.binary_search_by_key(&(c as u32), |&(cp, _)| cp).unwrap_or_else(|_| panic!("{c:?} is not in the table"));
                    assert_eq!(rest[at].1 as f32, advance(c), "{c:?}");
                    found += 1;
                }
                assert_eq!(font::width_of(face, c) as f32, advance(c), "{c:?}");
            }
            // And the tables have no other letter.
            assert_eq!(found, rest.len());
            assert!(rest.windows(2).all(|w| w[0].0 < w[1].0), "sorted");
            for (c, &a) in ascii.iter().enumerate() {
                let c = c as u8 as char;
                if font.glyph_id(c).0 == 0 {
                    assert_eq!(a as u32, font::LETTER, "{c:?}: a letter that the font lacks has the width of Mono");
                }
            }
            assert_eq!(face.space() as f32, advance(' '));
        }
    }

    /// A glyph is drawn with the face that layout measured with. Noto Sans lacks the arrows, math signs and shapes: they come from Noto Sans Mono.
    #[test]
    fn sans_text_draws_the_mono_glyph_for_what_noto_sans_lacks() {
        let g = Glyphs::new();
        assert_eq!(g.glyph(F::Sans, 'a').0, 4);
        assert_eq!(g.glyph(F::SansBold, 'a').0, 5);
        assert_eq!(g.glyph(F::Mono, 'a').0, 0);
        assert_eq!(g.glyph(F::MonoBold, 'a').0, 1);
        for (face, mono) in [(F::Sans, 0), (F::SansBold, 1)] {
            for c in ['\u{2190}', '\u{2195}', '\u{21d0}', '\u{21d4}', '\u{221a}', '\u{221e}', '\u{2248}', '\u{2260}', '\u{2264}', '\u{2265}', '\u{25a0}', '\u{25cb}', '\u{25ff}'] {
                let (id, glyph) = g.glyph(face, c);
                assert_eq!(id, mono, "{c:?}");
                assert_ne!(glyph, 0, "{c:?}");
            }
        }
        assert_eq!(g.glyph(F::Sans, '\u{2713}').0, 2, "the check mark: Symbols2");
    }

    #[test]
    fn missing_characters_are_glyph_zero() {
        let g = Glyphs::new();
        assert_eq!(g.glyph(F::Mono, '\u{4e2d}').1, 0);
        // The rupee sign is in the main face, the check mark only in the fallback.
        assert_eq!(g.glyph(F::Mono, '\u{20b9}').0, 0);
        assert_ne!(g.glyph(F::Mono, '\u{20b9}').1, 0);
        assert_eq!(g.glyph(F::MonoBold, '\u{2713}').0, 2);
        assert_ne!(g.glyph(F::MonoBold, '\u{2713}').1, 0);
    }
}

#[cfg(test)]
#[path = "glyphs_varied_tests.rs"]
mod varied_tests;
