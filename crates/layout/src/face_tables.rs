//! The width of a word in a web font: a table path for plain Latin words, and the shaper for the rest.
//!
//! Design: `docs/internal/design-web-fonts.md`, "Shaping: S2". Numbers: `docs/internal/progress/2026-12-26-web-fonts-shaper.md`.
//!
//! A `FaceTables` is made once for each font instance (the font bytes and the variation coordinates) and is read-only after that. It
//! holds the letters that the table path may do (`face_analysis.rs`), their advances, and the pair kerning rows, which are read from
//! the shaper when a pair first appears. The width of a word of such letters is the sum of the advances and the pair values. It is
//! the same number that `harfrust` gives for the word. A word with another letter, or with a glyph sequence that a ligature rule
//! can join, goes to `harfrust`, and the width goes into a cache for each thread (only these words: the table path is nearly as
//! cheap as a cache hit). Widths are whole numbers in shaper units. `unit_width` converts to 1/1000 em once for a word.
//!
//! The API takes font bytes and coordinates. It knows nothing about documents or loading. A broken font gives a `FontError`.

use crate::face_wide::{is_wide, Wide};
use crate::font::{Units, FINE};
use crate::shape::with_buffer;
use harfrust::{Direction, Script, ShapePlan, ShaperFont};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Variation coordinates: an axis tag (`*b"wght"`) and a value in the units of the axis.
pub type Coords<'a> = &'a [([u8; 4], f32)];

/// OpenType features that the style sets: a tag (`*b"tnum"`) and its value. A later one wins over an earlier one.
pub type Features<'a> = &'a [([u8; 4], u32)];

/// The font is not usable. The text says why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontError(pub &'static str);

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unusable font: {}", self.0)
    }
}

impl std::error::Error for FontError {}

/// The word cache starts again from empty past this many entries for each thread.
const MAX_CACHED: usize = 4096;
/// A word with more characters than this is not cached.
const MAX_WORD: usize = 32;
/// A face that loses more ASCII letters than this to the analysis shapes every word (Fira Code loses 5, Inter 1).
const MAX_DROPPED_LETTERS: usize = 2;

/// One glyph of a shaped run, in shaper units: `x` from the start of the run (the pen plus the offset of the glyph), `y` up from the
/// baseline. `cluster` is the byte offset in the text of the first character of the glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedGlyph {
    pub id: u16,
    pub x: i32,
    pub y: i32,
    pub cluster: u32,
}

/// From shaper units to 1/65536 px (`FaceTables::scale`).
pub struct Scale {
    /// From font units to 1/64 px, in 1/65536.
    pub by: i64,
    fine: i64,
}

impl Scale {
    /// An advance, as FreeType rounds it.
    pub fn advance(&self, units: i32) -> i64 {
        let sum = self.by * i64::from(units) + 32 * self.fine;
        if self.fine == 1 { sum >> 6 } else { sum.div_euclid(64 * self.fine) }
    }
}

pub struct FaceTables {
    id: u32,
    font: harfrust::Font,
    /// The shaper units in one em: `fine` for each font unit.
    upem: u32,
    /// The parts of a font unit that the shaper counts in. Chrome rounds the advance of a letter to a whole unit, but keeps the fraction
    /// of the kerning of a variable font. 1 when the font is at its default place, as it then has no fraction.
    fine: i32,
    /// The advance of the space, in shaper units.
    space_adv: i32,
    space_kern: bool,
    /// The advance of a color picture (`CBLC`): Chrome takes the one of the pictures and not the one of `hmtx`.
    picture_adv: Option<i32>,
    /// The glyph of each letter of the set, by index; `ascii[c]` is the index plus one for a letter below 128, else 0.
    ascii: [u16; 128],
    /// The other letters of the set, sorted: the code point and the index plus one.
    others: Box<[(u32, u16)]>,
    adv: Box<[u16]>,
    gid: Box<[u16]>,
    ch: Box<[char]>,
    /// The letters that start a forbidden sequence.
    starts: Box<[bool]>,
    /// The forbidden glyph sequences, sorted.
    forb: Box<[Box<[u16]>]>,
    /// The pair rows, one for each left letter, made when the letter first appears. `i16::MIN` marks a pair not read yet.
    rows: Mutex<Rows>,
    /// One plan for each script and direction, made on the first word of the script.
    plans: Mutex<Vec<(Script, Direction, Arc<ShapePlan>)>>,
    /// The features that the style sets. With one of them, every word is shaped.
    features: Box<[harfrust::Feature]>,
    /// The letters of Chinese, Japanese and Korean text, when the default rules decide.
    wide: Option<Wide>,
}

/// The whole advances of a font, for a shaper that counts in `.1` parts of a font unit.
struct Whole<'a>(ShaperFont<'a, 'static>, i32);

impl harfrust::FontFuncs for Whole<'_> {
    fn glyph_h_advance(&self, _: &ShaperFont, glyph: harfrust::GlyphId) -> i32 {
        self.0.glyph_h_advance(glyph) * self.1
    }
}

#[derive(Default)]
pub(crate) struct Fx(u64);

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for c in &mut chunks {
            self.write_u64(u64::from_le_bytes(c.try_into().unwrap()));
        }
        for &b in chunks.remainder() {
            self.write_u8(b);
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(n as u64);
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

/// The pair rows of one instance.
type Rows = Box<[Option<Box<[i16]>>]>;
type Words = HashMap<Box<str>, i32, BuildHasherDefault<Fx>>;

/// The widths of the words that the table path cannot do: the instances that have an entry, and the number of entries in all.
#[derive(Default)]
struct WordCache {
    entries: usize,
    by_instance: Vec<(u32, Words)>,
}

thread_local! {
    static WORDS: RefCell<WordCache> = RefCell::new(WordCache::default());
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FaceTables {
    /// Reads a font at the given coordinates. The table path is off (every word is shaped) for a face that loses too many letters
    /// to the analysis, and for a face with `FeatureVariations`.
    pub fn new(bytes: Arc<[u8]>, coords: Coords) -> Result<FaceTables, FontError> {
        FaceTables::new_with(bytes, coords, &[])
    }

    /// `new`, with features on or off. Every word of such an instance is shaped, as the table path knows only the default rules.
    pub fn new_with(bytes: Arc<[u8]>, coords: Coords, features: Features) -> Result<FaceTables, FontError> {
        FaceTables::read(&bytes, Arc::new(bytes.clone()), 0, coords, features)
    }

    /// `new_with` for the file of an installed font. `index` is the place of the face in a collection.
    pub fn installed(bytes: &'static [u8], index: u32, coords: Coords, features: Features) -> Result<FaceTables, FontError> {
        FaceTables::read(bytes, Arc::new(bytes), index, coords, features)
    }

    fn read(bytes: &[u8], blob: Arc<dyn AsRef<[u8]> + Send + Sync>, index: u32, coords: Coords, features: Features) -> Result<FaceTables, FontError> {
        static NEXT_ID: AtomicU32 = AtomicU32::new(0);
        let tables = ttf_parser::Face::parse(bytes, index).map_err(|_| FontError("not a TrueType or OpenType file"))?;
        if tables.tables().cmap.is_none() || tables.tables().hmtx.is_none() {
            return Err(FontError("no cmap or hmtx table"));
        }
        let mut font = harfrust::Font::new(harfrust::font::Blob::from(blob), index).ok_or(FontError("the shaper cannot read the font"))?;
        if !coords.is_empty() {
            font = font.instance_builder().variations(coords.iter().map(|&(t, v)| (harfrust::Tag::new(&t), v))).build();
        }
        let upem = font.units_per_em() as u32;
        if upem == 0 {
            return Err(FontError("units per em is 0"));
        }
        let variable = tables.is_variable();
        let analysis = crate::face_analysis::analyse(&tables, MAX_DROPPED_LETTERS, crate::face_analysis::MAX_WORK);
        let shaper = ShaperFont::new(&font);
        // The first size of the pictures: the widest advance, and the pixels of an em. All glyphs of the known fonts have the same advance.
        let picture_adv = tables.raw_face().table(ttf_parser::Tag::from_bytes(b"CBLC")).and_then(|t| Some((*t.get(26)? as u32, *t.get(52)? as u32))).filter(|a| a.1 > 0);
        let advance = |g: ttf_parser::GlyphId| shaper.glyph_h_advance(harfrust::GlyphId::new(g.0 as u32)).clamp(0, u16::MAX as i32);
        let space_adv = tables.glyph_index(' ').map_or(0, advance);
        let table = picture_adv.is_none() && features.is_empty() && analysis.dropped_letters <= MAX_DROPPED_LETTERS && !analysis.varies;
        let all: Vec<char> = analysis.set.iter().map(|e| e.0).collect();
        let set = if table { analysis.set } else { Vec::new() };
        let mut ascii = [0u16; 128];
        let mut others = vec![];
        for (i, &(c, _)) in set.iter().enumerate() {
            match c as usize {
                n if n < 128 => ascii[n] = i as u16 + 1,
                n => others.push((n as u32, i as u16 + 1)),
            }
        }
        others.sort_unstable();
        let mut forb: Vec<Box<[u16]>> = if table { analysis.forbidden.into_iter().map(Vec::into_boxed_slice).collect() } else { vec![] };
        forb.sort_unstable();
        forb.dedup();
        let starts = set.iter().map(|&(_, g)| forb.binary_search_by(|f| f[0].cmp(&g.0)).is_ok()).collect();
        // An em has 2^16 parts at most, so the kerning of a pair (half an em) fits an `i16`.
        let moved = variable && picture_adv.is_none() && font.normalized_coords().iter().any(|c| c.to_bits() != 0);
        // A font of pictures counts in 1/16 of a pixel of them, so that their advance is whole.
        let (upem, space_adv, fine) = match picture_adv {
            Some((w, em)) => (em, w as i32, 16),
            None => (upem, space_adv, if moved { (65536 / upem as i32).clamp(1, 64) } else { 1 }),
        };
        let mut t = FaceTables {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            upem: upem * fine as u32,
            fine,
            space_adv: space_adv * fine,
            space_kern: analysis.space_kern,
            picture_adv: picture_adv.map(|a| a.0 as i32 * fine),
            ascii,
            others: others.into(),
            adv: set.iter().map(|&(_, g)| advance(g) as u16).collect(),
            gid: set.iter().map(|&(_, g)| g.0).collect(),
            ch: set.iter().map(|&(c, _)| c).collect(),
            starts,
            forb: forb.into(),
            rows: Mutex::new(vec![None; set.len()].into()),
            plans: Mutex::new(Vec::new()),
            wide: (picture_adv.is_none() && features.is_empty()).then(|| Wide::read(&tables)).flatten(),
            features: features.iter().map(|(t, v)| harfrust::Feature::new(harfrust::Tag::new(t), *v, ..)).collect(),
            font,
        };
        // `ttf-parser` does not read the variable values of a kerning pair (their `Device` tables), so a variable font can kern the
        // space at an instance that is not the default one, and not show it in the analysis. Shaping each letter with a space finds
        // it. The default instance has no variable values, and the analysis is right for it.
        if moved && !t.space_kern {
            t.space_kern = all.iter().any(|&c| {
                let adv = t.shaper_advance(c);
                [format!("{c} "), format!(" {c}")].iter().any(|s| t.shaped_width(s) != adv + t.space_adv)
            });
        }
        Ok(t)
    }

    /// The advance of a shaped glyph.
    fn step(&self, p: &harfrust::GlyphPosition) -> i32 {
        self.picture_adv.filter(|_| p.x_advance != 0).unwrap_or(p.x_advance)
    }

    fn shaper_advance(&self, c: char) -> i32 {
        let shaper = ShaperFont::new(&self.font);
        shaper.nominal_glyph(c as u32).map_or(0, |g| shaper.glyph_h_advance(g)) * self.fine
    }

    /// The units of the widths and places in one em: the units of the font, or parts of them for a moved variable font.
    pub fn upem(&self) -> u32 {
        self.upem
    }

    /// `outline::draw` at the axes of the instance.
    pub fn draw(&self, id: u16, size: f32, sink: &mut dyn crate::outline::PathSink) -> bool {
        crate::outline::draw(&self.font, id, size, sink)
    }

    /// The scale of FreeType for letters of `size` pixels.
    pub fn scale(&self, size: f32) -> Scale {
        let (fine, upem) = (i64::from(self.fine), i64::from(self.upem) / i64::from(self.fine));
        Scale { by: ((size * 64.0) as i64 * 65536 + upem / 2) / upem, fine }
    }

    /// How much wider than its size the letters are, because the scale is a whole number. And: is each advance a whole number of 1/64 of a
    /// grid step at least, so that a run that ends within 1/100 of a step of a line ends on it?
    pub fn stretch(&self, size: f32) -> (f64, bool) {
        let by = self.scale(size).by;
        let wider = (by * i64::from(self.upem)) as f64 / (f64::from(size) * 64.0 * 65536.0 * f64::from(self.fine));
        (wider, wider == 1.0 && self.fine == 1 && by % 1024 == 0)
    }

    /// Does the font have a glyph for `c`?
    pub fn has(&self, c: char) -> bool {
        self.index(c).is_some() || ShaperFont::new(&self.font).nominal_glyph(c as u32).is_some()
    }

    /// The advance of the space in 1/1000 em, or `None` when the font has no space.
    pub fn space_units(&self) -> Option<Units> {
        self.has(' ').then(|| self.units(self.space_adv))
    }

    /// The number of the instance in the word cache. Each `FaceTables` has its own.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The font kerns or ligates the space, so a word is measured with its single neighbour spaces (`unit_width`).
    pub fn space_kern(&self) -> bool {
        self.space_kern
    }

    /// The number of letters of the table path. 0 when the gate turned the table path off.
    pub fn table_letters(&self) -> usize {
        self.adv.len()
    }

    /// The bytes that this instance holds on the heap, apart from the font file and the structures inside the shaper: the tables, the
    /// pair rows made so far, and the shape plans.
    pub fn heap_bytes(&self) -> usize {
        let rows: usize = lock(&self.rows).iter().flatten().map(|r| r.len() * 2).sum();
        let plans = lock(&self.plans).len() * std::mem::size_of::<(Script, Direction, Arc<ShapePlan>)>();
        std::mem::size_of::<FaceTables>()
            + self.others.len() * 8
            + self.adv.len() * 2
            + self.gid.len() * 2
            + self.ch.len() * 4
            + self.starts.len()
            + self.forb.iter().map(|f| 16 + f.len() * 2).sum::<usize>()
            + self.adv.len() * std::mem::size_of::<Option<Box<[i16]>>>()
            + rows
            + plans
    }

    /// The index of a letter of the set.
    #[inline]
    fn index(&self, c: char) -> Option<usize> {
        let n = c as u32;
        if n < 128 {
            let i = self.ascii[n as usize];
            (i != 0).then(|| i as usize - 1)
        } else {
            let i = self.others.binary_search_by_key(&n, |e| e.0).ok()?;
            Some(self.others[i].1 as usize - 1)
        }
    }

    /// The advance of a letter of Chinese, Japanese or Korean text that no rule starts at (`face_wide.rs`), in shaper units.
    pub(crate) fn wide_adv(&self, c: char) -> Option<i32> {
        let wide = self.wide.as_ref().filter(|_| is_wide(c))?;
        *lock(&wide.known).entry(c).or_insert_with(|| {
            let shaper = ShaperFont::new(&self.font);
            let g = shaper.nominal_glyph(c as u32).filter(|g| !wide.touched(g.to_u32()))?;
            Some(shaper.glyph_h_advance(g) * self.fine)
        })
    }

    /// The kerning between letter `a` and letter `b`, in shaper units: what the shaper gives for the pair, less the two advances.
    fn pair(&self, rows: &mut [Option<Box<[i16]>>], a: usize, b: usize) -> i32 {
        let n = self.adv.len();
        let row = rows[a].get_or_insert_with(|| vec![i16::MIN; n].into());
        if row[b] != i16::MIN {
            return row[b] as i32;
        }
        let mut pair = [0u8; 8];
        let text: &str = {
            let (x, y) = (self.ch[a], self.ch[b]);
            let n = x.encode_utf8(&mut pair).len();
            let m = y.len_utf8();
            y.encode_utf8(&mut pair[n..]);
            std::str::from_utf8(&pair[..n + m]).unwrap_or_default()
        };
        let kern = (self.shaped_width(text) - (self.adv[a] as i32 + self.adv[b] as i32) * self.fine).clamp(i16::MIN as i32 + 1, i16::MAX as i32);
        rows[a].as_mut().unwrap()[b] = kern as i16;
        kern
    }

    /// How much closer (below 0) or wider a space and the letter `c` after it are, in 1/1000 em.
    pub fn after_space(&self, c: char) -> i32 {
        if !self.space_kern {
            return 0;
        }
        let kern = match (self.index(' '), self.index(c)) {
            (Some(a), Some(b)) => self.pair(&mut lock(&self.rows), a, b),
            _ => self.word_width(&String::from_iter([' ', c])) - self.space_adv - self.word_width(c.encode_utf8(&mut [0; 4])),
        };
        if kern == 0 {
            return 0;
        }
        (kern as f32 * (1000 * FINE) as f32 / self.upem as f32).round() as i32
    }

    /// The width of a word on the table path, in shaper units. `None` when the word has a letter outside the set, a forbidden glyph
    /// sequence, or the gate is off. It equals `shaped_width` (a test checks it on real text).
    pub fn table_width(&self, word: &str) -> Option<i32> {
        let mut width = 0;
        let mut prev = None;
        let mut check = false;
        // One lock for the word; a word of one letter has no pair.
        let mut rows = (word.len() > 1).then(|| lock(&self.rows));
        for c in word.chars() {
            let i = self.index(c)?;
            width += self.adv[i] as i32 * self.fine;
            if let (Some(p), Some(rows)) = (prev, rows.as_mut()) {
                width += self.pair(rows, p, i);
            }
            check |= self.starts[i];
            prev = Some(i);
        }
        drop(rows);
        if check && self.has_forbidden(word) {
            return None;
        }
        Some(width)
    }

    /// The width of `text` in 1/65536 px, each advance rounded (`Scale::advance`), from the tables as in `table_width`. `None`: shape it.
    pub fn table_run(&self, text: &str, scale: &Scale) -> Option<i64> {
        if text.starts_with(is_wide) {
            return text.chars().map(|c| Some(scale.advance(self.wide_adv(c)?))).sum();
        }
        let mut rows = lock(&self.rows);
        let (mut sum, mut last, mut check) = (0, None::<usize>, false);
        // The kerning of a pair is in the advance of its first letter.
        let step = |i: usize, kern: i32| scale.advance(self.adv[i] as i32 * self.fine + kern);
        for c in text.chars() {
            if c == ' ' && !self.space_kern {
                sum += last.take().map_or(0, |p| step(p, 0)) + scale.advance(self.space_adv);
                continue;
            }
            let i = self.index(c)?;
            if let Some(p) = last {
                sum += step(p, self.pair(&mut rows, p, i));
            }
            check |= self.starts[i];
            last = Some(i);
        }
        drop(rows);
        if check && text.split(' ').any(|w| self.table_width(w).is_none()) {
            return None;
        }
        Some(sum + last.map_or(0, |p| step(p, 0)))
    }

    /// Does the word, all of letters of the set, hold a glyph sequence that a ligature rule can join?
    fn has_forbidden(&self, word: &str) -> bool {
        let mut stack = [0u16; 32];
        let heap: Vec<u16>;
        let n = word.chars().count();
        let idx: &[u16] = if n <= stack.len() {
            for (k, c) in word.chars().enumerate() {
                stack[k] = self.index(c).unwrap_or(0) as u16;
            }
            &stack[..n]
        } else {
            heap = word.chars().map(|c| self.index(c).unwrap_or(0) as u16).collect();
            &heap
        };
        let gid = |k: usize| self.gid[idx[k] as usize];
        (0..n).filter(|&j| self.starts[idx[j] as usize]).any(|j| {
            let from = self.forb.partition_point(|f| f[0] < gid(j));
            self.forb[from..].iter().take_while(|f| f[0] == gid(j)).any(|f| j + f.len() <= n && f.iter().enumerate().all(|(k, g)| gid(j + k) == *g))
        })
    }

    /// The plan for a script and a direction: one for each pair and each face, made when first needed.
    fn plan(&self, script: Script, direction: Direction) -> Arc<ShapePlan> {
        let mut plans = lock(&self.plans);
        if let Some((_, _, p)) = plans.iter().find(|(s, d, _)| *s == script && *d == direction) {
            return p.clone();
        }
        let plan = Arc::new(ShapePlan::new(&self.font, direction, Some(script), None, &self.features));
        plans.push((script, direction, plan.clone()));
        plan
    }

    /// Shapes `text` and gives the buffer to `f`; `None` when the shaper fails. The script is the first one that the text has (Latin when
    /// it has none), and the direction is the one of that script.
    pub(crate) fn shape<R>(&self, text: &str, f: impl FnOnce(&harfrust::Buffer) -> R) -> Option<R> {
        with_buffer(|buffer| {
            buffer.push_str(text);
            buffer.guess_segment_properties();
            // Text of punctuation and digits has no script of its own: it takes the one of the text around it, and Latin is that script
            // for the table path.
            let script = *buffer.script().get_or_insert(Script::LATIN);
            buffer.set_script(Some(script));
            let direction = buffer.direction();
            let plan = self.plan(script, direction);
            let shaper = ShaperFont::new(&self.font);
            let options = harfrust::ShapeOptions::new().plan(Some(&plan));
            if self.fine == 1 {
                harfrust::shape(&shaper, buffer, options).ok()?;
            } else {
                let whole = Whole(ShaperFont::new(&self.font), self.fine);
                harfrust::shape(&shaper.with_scale(self.upem as i32).with_font_funcs(Some(&whole)), buffer, options).ok()?;
            }
            Some(f(buffer))
        })
    }

    /// The width of `text` from the shaper, in shaper units, with no table path and no cache.
    pub fn shaped_width(&self, text: &str) -> i32 {
        self.shape(text, |b| b.glyph_positions().iter().map(|p| self.step(p)).sum()).unwrap_or_else(|| {
            // The shaper failed: the sum of the advances of the letters, with no kerning.
            text.chars().map(|c| self.shaper_advance(c)).sum()
        })
    }

    /// The width of `text` in shaper units: the table path, else the cache, else the shaper.
    pub fn word_width(&self, text: &str) -> i32 {
        if let Some(w) = self.table_width(text) {
            return w;
        }
        if let Some(w) = text.chars().map(|c| self.wide_adv(c)).sum() {
            return w;
        }
        let cacheable = text.len() <= MAX_WORD || text.chars().count() <= MAX_WORD;
        if cacheable {
            let hit = WORDS.with_borrow(|c| c.by_instance.iter().find(|(id, _)| *id == self.id).and_then(|(_, m)| m.get(text).copied()));
            if let Some(w) = hit {
                return w;
            }
        }
        let w = self.shaped_width(text);
        if cacheable {
            WORDS.with_borrow_mut(|c| {
                if c.entries >= MAX_CACHED {
                    *c = WordCache::default();
                }
                c.entries += 1;
                let at = c.by_instance.iter().position(|(id, _)| *id == self.id).unwrap_or_else(|| {
                    c.by_instance.push((self.id, Words::default()));
                    c.by_instance.len() - 1
                });
                c.by_instance[at].1.insert(text.into(), w);
            });
        }
        w
    }

    /// The width of the word `text[word]` in 1/1000 em. The sum is in shaper units and the conversion rounds once, so the error is at most
    /// half a unit for the word. When the font kerns the space (`space_kern`), the word is measured with the single spaces next to it
    /// in `text`, and their advances are taken off, so the sum of the words equals the width of the whole paragraph.
    pub fn unit_width(&self, text: &str, word: std::ops::Range<usize>) -> Units {
        let w = if self.space_kern {
            let bytes = text.as_bytes();
            let before = word.start > 0 && bytes[word.start - 1] == b' ';
            let after = bytes.get(word.end) == Some(&b' ');
            let unit = &text[word.start - before as usize..word.end + after as usize];
            self.word_width(unit) - (before as i32 + after as i32) * self.space_adv
        } else {
            self.word_width(&text[word])
        };
        self.units(w)
    }

    /// `unit_width` of the word at the start of `text`, `len` bytes long, when it is printable ASCII and the tables answer. `None`: ask
    /// `unit_width`.
    pub fn ascii_width(&self, text: &str, len: usize) -> Option<Units> {
        let after = usize::from(self.space_kern && text.as_bytes().get(len) == Some(&b' '));
        let unit = &text[..len + after];
        let (mut width, mut prev, mut check) = (0, None, false);
        let mut rows = lock(&self.rows);
        for b in unit.bytes() {
            let i = matches!(b, b' '..=b'~').then(|| self.ascii[b as usize]).filter(|&i| i != 0)? as usize - 1;
            width += self.adv[i] as i32 * self.fine;
            if let Some(p) = prev {
                width += self.pair(&mut rows, p, i);
            }
            check |= self.starts[i];
            prev = Some(i);
        }
        drop(rows);
        if check && self.has_forbidden(unit) {
            return None;
        }
        Some(self.units(width - after as i32 * self.space_adv))
    }

    /// Shaper units to 1/1000 em, rounded, never below 0.
    pub fn units(&self, w: i32) -> Units {
        ((w as i64 * i64::from(1000 * FINE) + self.upem as i64 / 2) / self.upem as i64).max(0) as Units
    }

    /// The cluster (byte offset of its first character) and the advance, in shaper units, of each glyph of `text`, in the order of the
    /// shaper. The advances add up to `shaped_width`. `false` when the shaper fails.
    pub fn clusters(&self, text: &str, out: &mut Vec<(u32, i32)>) -> bool {
        self.shape(text, |b| out.extend(b.glyph_infos().iter().zip(b.glyph_positions()).map(|(i, p)| (i.cluster, self.step(p))))).is_some()
    }

    /// The glyphs of a run for paint, from the same shaper and plans as the widths. They go to the end of `out`, and the function gives
    /// the advance of the run in shaper units. Nothing is cached: layout keeps widths only, and paint shapes the visible runs again.
    /// The text is one run of one direction; a run of right-to-left text gives its glyphs in visual order.
    pub fn glyphs(&self, text: &str, out: &mut Vec<PlacedGlyph>) -> Result<i32, FontError> {
        self.shape(text, |b| {
            let mut pen = 0;
            out.extend(b.glyph_infos().iter().zip(b.glyph_positions()).map(|(info, pos)| {
                let g = PlacedGlyph { id: info.glyph_id as u16, x: pen + pos.x_offset, y: pos.y_offset, cluster: info.cluster };
                pen += self.step(pos);
                g
            }));
            pen
        })
        .ok_or(FontError("the shaper failed"))
    }
}
