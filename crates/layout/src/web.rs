//! Web fonts in layout: which face draws a letter, how wide it is, and how tall the line is.
//!
//! Design: `docs/internal/design-web-fonts.md`, section 4. The page owns the loaded faces (`bare_css::font_set::FontSet`, filled by the
//! loader in `bare`). A `Registry` turns them into what layout reads: for each style that names a family of the set, a chain of faces,
//! and for each loaded file at the variation coordinates that the style needs, an instance with its `FaceTables`.
//!
//! `Face::Web(n)` is the number of a chain. A chain is made for each (family list, weight, slope, size, letter-spacing on or off, settings) that
//! a style of the page has, so one number says everything that the face of a letter depends on. The settings (`Look`) are the width, the
//! OpenType features and the variation axes that the style asks for. The size is in it because `opsz` follows
//! the font size. A letter goes to the first family of the list that has a loaded face with the letter in its `unicode-range` and a glyph
//! for it, else to the built-in face of the generic family. A word that has letters of two faces is measured in runs, one for each face
//! (Chrome cuts the run where the font changes). A face that is not loaded yet draws nothing here: the letter goes on to the next family,
//! and the face goes on the list of requests (`take_requests`) for the loader.
//!
//! The registry is read through a thread-local (`install`), so `Face::of(style)` keeps its signature: about 130 callers in layout, paint
//! and the host read a face from a style, and most have no `Cx`. A page with no `@font-face` installs nothing, and `Face::of` pays no
//! lookup for it. A style whose `font-family` is a keyword (`serif`, `monospace`, `sans-serif`) never reads the registry.

use crate::face_tables::FaceTables;
use crate::font::{self, Face, Units};
use bare_css::cascade::ComputedStyle;
use bare_css::families;
use bare_css::font_face::Style as Slope;
use bare_css::font_set::{covers, FontSet, Request, State};
use bare_css::rare::font_list;
use bare_css::values::{Keyword, Property, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

/// The most instances (a face with its variation coordinates) that a page has: paint has 9 bits for a face in the key of a mask, 16 of them for the built-in ones.
pub const MAX_INSTANCES: usize = 512 - 16;

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static CURRENT: RefCell<Option<Rc<Registry>>> = const { RefCell::new(None) };
}

/// How many threads have a registry with faces. A page with no web font reads only this, one load of a word, and never its thread-local.
static THREADS: AtomicUsize = AtomicUsize::new(0);

/// Is a registry with faces installed on any thread? One load of a word.
#[inline(always)]
pub fn any() -> bool {
    THREADS.load(Ordering::Relaxed) != 0
}

/// Is a registry with faces installed on this thread?
#[inline(always)]
pub fn active() -> bool {
    any() && ACTIVE.with(Cell::get)
}

fn set_active(on: bool) {
    ACTIVE.with(|a| {
        if a.replace(on) != on {
            if on { THREADS.fetch_add(1, Ordering::Relaxed) } else { THREADS.fetch_sub(1, Ordering::Relaxed) };
        }
    });
}

/// Make `registry` the one that layout, paint and the host read on this thread. `None` takes the last one away.
pub fn install(registry: Option<Rc<Registry>>) {
    set_active(registry.as_ref().is_some_and(|r| !r.set.borrow().is_empty()));
    CURRENT.with_borrow_mut(|c| *c = registry);
}

/// `install`, for a caller that asks often: nothing happens when `registry` is the installed one.
pub fn install_once(registry: Option<&Rc<Registry>>) {
    if !CURRENT.with_borrow(|c| c.as_ref().map(Rc::as_ptr) == registry.map(Rc::as_ptr)) {
        install(registry.cloned());
    }
}

fn with<R>(f: impl FnOnce(&Registry) -> R) -> Option<R> {
    CURRENT.with_borrow(|c| c.as_deref().map(f))
}

/// The version of the installed face set: it goes up when a face loads or fails. 0 when no registry is installed. A kept layout is not used
/// again across a change of it.
pub fn version() -> u32 {
    if !active() { 0 } else { with(|r| r.set.borrow().version).unwrap_or(0) }
}

/// The number of the installed set of instances: `Registry::set_faces` with `reset` takes a new one, and no two registries share one. 0 when no
/// registry is installed. A mask of a glyph is good for one of them, as the numbers of the instances start again.
pub fn generation() -> u32 {
    if !active() { 0 } else { with(|r| r.generation.get()).unwrap_or(0) }
}

/// Faces that text needs and that are not loaded yet, in the order that text asked: the numbers of the face set. Layout calls this at its end.
pub fn take_requests() -> Vec<u16> {
    with(|r| std::mem::take(&mut *r.wanted.borrow_mut())).unwrap_or_default()
}

/// What a letter is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The instance with this number (`Registry::instance`).
    Web(u16),
    /// The built-in face of the chain.
    Built,
}

/// A loaded file at the coordinates of one request.
pub struct Instance {
    pub tables: Arc<FaceTables>,
    /// The number of the face in the set.
    pub face: u16,
    /// Ascent, descent and line gap in em, with the overrides and `size-adjust` applied.
    pub ascent: f32,
    pub descent: f32,
    pub gap: f32,
    /// `size-adjust` as a factor: it scales the advances.
    pub adjust: f32,
    /// The variation coordinates, for paint.
    pub coords: Vec<([u8; 4], f32)>,
    /// The style asks for italic and the face has none (no `ital` or `slnt` axis was set, and the rule says `normal`): paint leans the glyphs,
    /// as it does for the built-in faces.
    pub synthetic_italic: bool,
    /// Chrome draws a heavier outline for a request of weight 600 or more that only a lighter face without a `wght` axis can serve. Advances stay.
    pub synthetic_bold: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Todo,
    Is(u16),
    No,
}

struct Fam {
    /// The faces of the segmented face, the last rule first (the later rule wins for a letter).
    faces: Vec<u16>,
    slots: Vec<Cell<Slot>>,
}

/// What the rare font properties of a style ask for: `font-stretch`, `font-feature-settings`, `font-variation-settings`, `font-kerning`,
/// `font-optical-sizing`, `font-variant-ligatures` and `font-variant-numeric`.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    stretch: f32,
    /// `font-optical-sizing: auto`: the `opsz` axis follows the font size.
    optical: bool,
    /// The features of the `font-variant-*` properties and `font-kerning`, then the ones of `font-feature-settings`, which win.
    features: Vec<([u8; 4], u32)>,
    axes: Vec<([u8; 4], f32)>,
}

/// The tags and the numbers of `font-feature-settings` or `font-variation-settings`: `"tnum"`, `"ss01" 2`, `"liga" off`. An item with a
/// tag that does not have 4 characters is left out.
fn settings(list: &str) -> impl Iterator<Item = ([u8; 4], f32)> + '_ {
    list.split(',').filter_map(|item| {
        let (tag, n) = item.trim().strip_prefix('"')?.split_once('"')?;
        let n = match n.trim() {
            "" => 1.0,
            w if w.eq_ignore_ascii_case("on") => 1.0,
            w if w.eq_ignore_ascii_case("off") => 0.0,
            n => n.parse().ok()?,
        };
        Some((tag.as_bytes().try_into().ok()?, n))
    })
}

impl Look {
    fn of(style: &ComputedStyle) -> Look {
        let set = style.pictures();
        let find = |p| set.find(p);
        let list = |p| find(p).and_then(|v| match v {
            Value::Keyword(k) => Some(k.name().into()),
            v => font_list(p, v),
        });
        let (joined, numeric) = (list(Property::FontVariantLigatures), list(Property::FontVariantNumeric));
        let (set_features, axes) = (list(Property::FontFeatureSettings), list(Property::FontVariationSettings));
        let mut features = Vec::new();
        if matches!(find(Property::FontKerning), Some(Value::Keyword(Keyword::None))) {
            features.push((*b"kern", 0));
        }
        for w in joined.iter().flat_map(|l| l.split(' ')) {
            let on: &[([u8; 4], u32)] = match w {
                "none" => &[(*b"liga", 0), (*b"clig", 0), (*b"dlig", 0), (*b"hlig", 0), (*b"calt", 0)],
                "no-common-ligatures" => &[(*b"liga", 0), (*b"clig", 0)],
                "discretionary-ligatures" => &[(*b"dlig", 1)],
                "historical-ligatures" => &[(*b"hlig", 1)],
                "no-contextual" => &[(*b"calt", 0)],
                _ => &[],
            };
            features.extend(on);
        }
        for w in numeric.iter().flat_map(|l| l.split(' ')) {
            let tag = match w {
                "lining-nums" => b"lnum",
                "oldstyle-nums" => b"onum",
                "proportional-nums" => b"pnum",
                "tabular-nums" => b"tnum",
                "diagonal-fractions" => b"frac",
                "stacked-fractions" => b"afrc",
                "ordinal" => b"ordn",
                "slashed-zero" => b"zero",
                _ => continue,
            };
            features.push((*tag, 1));
        }
        features.extend(set_features.iter().flat_map(|l| settings(l)).map(|(t, n)| (t, n.max(0.0) as u32)));
        Look {
            stretch: match find(Property::FontStretch) {
                Some(Value::Length(bare_css::values::Length::Percent(p))) => p,
                _ => 100.0,
            },
            optical: !matches!(find(Property::FontOpticalSizing), Some(Value::Keyword(Keyword::None))),
            features,
            axes: axes.iter().flat_map(|l| settings(l)).collect(),
        }
    }

    /// The features for a font, with the ones that change nothing left out, so that the font keeps its fast tables: a feature that the font does
    /// not have, and a common one that is only turned on. `spaced`: the text has `letter-spacing`, and then Chrome joins no
    /// letters, also with `font-variant-ligatures: common-ligatures`. Only `font-feature-settings` turns them on.
    fn features_in(&self, tt: &ttf_parser::Face, spaced: bool) -> Vec<([u8; 4], u32)> {
        let has = |tag: &[u8; 4]| tag == b"kern" || [tt.tables().gsub, tt.tables().gpos].into_iter().flatten().any(|t| t.features.into_iter().any(|f| &f.tag.to_bytes() == tag));
        let off: &[([u8; 4], u32)] = if spaced { &[(*b"liga", 0), (*b"clig", 0)] } else { &[] };
        let all: Vec<_> = off.iter().chain(&self.features).copied().filter(|(t, _)| has(t)).collect();
        const ON: [&[u8; 4]; 8] = [b"kern", b"liga", b"clig", b"calt", b"rlig", b"ccmp", b"locl", b"mark"];
        if all.iter().all(|(t, v)| *v == 1 && ON.contains(&t)) { Vec::new() } else { all }
    }
}

struct Chain {
    builtin: Face,
    fams: Vec<Fam>,
    weight: f32,
    slope: Slope,
    look: Rc<Look>,
    size: f32,
    plain: bool,
    /// The instance of the first loaded face, for the metrics of the line: `Some(None)` when there is none.
    primary: Cell<Option<Option<u16>>>,
}

/// The face, the coordinates, the features, and the outlines that paint changes.
type InstKey = (u16, Vec<([u8; 4], u32)>, Vec<([u8; 4], u32)>, u8);
type Key = (u32, u32, u8, u32, bool, u16);

/// The loaded faces of a page, as layout reads them.
#[derive(Default)]
pub struct Registry {
    set: RefCell<Rc<FontSet>>,
    /// The tables of a face at its default instance, made by the loader.
    base: RefCell<HashMap<u16, Arc<FaceTables>>>,
    insts: RefCell<Vec<Instance>>,
    inst_ix: RefCell<HashMap<InstKey, Option<u16>>>,
    chains: RefCell<Vec<Chain>>,
    chain_ix: RefCell<HashMap<Key, Option<u16>>>,
    /// The different settings of the styles, and the number of each by the picture set of a style.
    looks: RefCell<Vec<Rc<Look>>>,
    look_ix: RefCell<HashMap<u32, u16>>,
    wanted: RefCell<Vec<u16>>,
    generation: Cell<u32>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// Give the registry the face set. `reset`: the faces are not the ones of before (new rules), so what was made for them goes. Else a face
    /// loaded or failed: the chains are made again, and the instances stay.
    pub fn set_faces(&self, set: Rc<FontSet>, reset: bool) {
        let empty = set.is_empty();
        *self.set.borrow_mut() = set;
        self.chains.borrow_mut().clear();
        self.chain_ix.borrow_mut().clear();
        if reset {
            static NEXT: AtomicU32 = AtomicU32::new(1);
            self.generation.set(NEXT.fetch_add(1, Ordering::Relaxed));
            self.base.borrow_mut().clear();
            self.insts.borrow_mut().clear();
            self.inst_ix.borrow_mut().clear();
            self.wanted.borrow_mut().clear();
        }
        let me = self as *const Registry;
        CURRENT.with_borrow(|c| {
            if c.as_deref().is_some_and(|c| std::ptr::eq(c, me)) {
                set_active(!empty);
            }
        });
    }

    /// The tables that the loader made for the default instance of face `face`.
    pub fn set_base(&self, face: u16, tables: Arc<FaceTables>) {
        self.base.borrow_mut().insert(face, tables);
    }

    pub fn instance<R>(&self, n: u16, f: impl FnOnce(&Instance) -> R) -> R {
        f(&self.insts.borrow()[n as usize])
    }

    /// The chain for a style, or `None` when no family of the list has a face in the set: the built-in face draws it.
    fn chain_of(&self, style: &ComputedStyle, builtin: Face) -> Option<u16> {
        let weight = match style.get(Property::FontWeight) {
            Value::Number(w) => w,
            _ => 400.0,
        };
        let slope = match style.get(Property::FontStyle) {
            Value::Keyword(Keyword::Italic) => 2u8,
            Value::Keyword(Keyword::Oblique) => 1,
            _ => 0,
        };
        let size = style.px(Property::FontSize);
        let look = self.look_of(style);
        let plain = style.px(Property::LetterSpacing) != 0.0;
        let list = match style.get(Property::FontFamily) {
            Value::Number(n) => n.to_bits(),
            _ => return None,
        };
        let key: Key = (list, weight.to_bits(), slope, size.to_bits(), plain, look);
        if let Some(&c) = self.chain_ix.borrow().get(&key) {
            return c;
        }
        let made = self.make_chain(style, builtin, weight, slope, look, size, plain);
        let at = made.map(|c| {
            let mut chains = self.chains.borrow_mut();
            chains.push(c);
            chains.len() as u16 - 1
        });
        self.chain_ix.borrow_mut().insert(key, at);
        at
    }

    /// The number of the settings of a style. The settings are read once for each picture set, and equal ones share a number.
    fn look_of(&self, style: &ComputedStyle) -> u16 {
        let set = style.picture_set();
        if let Some(&n) = self.look_ix.borrow().get(&set) {
            return n;
        }
        let look = Look::of(style);
        let mut looks = self.looks.borrow_mut();
        let n = looks.iter().position(|l| **l == look).unwrap_or(looks.len()).min(usize::from(u16::MAX));
        if n == looks.len() {
            looks.push(Rc::new(look));
        }
        self.look_ix.borrow_mut().insert(set, n as u16);
        n as u16
    }

    fn make_chain(&self, style: &ComputedStyle, builtin: Face, weight: f32, slope: u8, look: u16, size: f32, plain: bool) -> Option<Chain> {
        let names = families::names(style.get(Property::FontFamily))?;
        let set = self.set.borrow();
        let slope = match slope {
            2 => Slope::Italic,
            1 => Slope::Oblique(14.0, 14.0),
            _ => Slope::Normal,
        };
        let look = self.looks.borrow()[look as usize].clone();
        let req = Request { weight, style: slope, stretch: look.stretch };
        let mut fams = Vec::new();
        for n in names.iter() {
            if n.generic {
                break;
            }
            let mut faces = set.group(&n.text, &req);
            if faces.is_empty() {
                continue;
            }
            faces.reverse();
            fams.push(Fam { slots: faces.iter().map(|_| Cell::new(Slot::Todo)).collect(), faces });
        }
        (!fams.is_empty() && self.chains.borrow().len() < Face::MAX_CHAINS).then_some(Chain { builtin, fams, weight, slope, look, size, plain, primary: Cell::new(None) })
    }

    /// The instance of face `face` for the request of `chain`, made on first use. `None` when the file is not good.
    fn instance_for(&self, face: u16, chain: &Chain) -> Option<u16> {
        let set = self.set.borrow();
        let wf = set.face(face)?;
        let State::Loaded(bytes) = &wf.state else { return None };
        let Ok(tt) = ttf_parser::Face::parse(bytes, 0) else { return None };
        let coords = coords_for(&tt, &wf.face, chain);
        let features = chain.look.features_in(&tt, chain.plain);
        // The instance holds what paint needs for a request that the face cannot serve (heavier or slanted outlines), so those are in the key.
        let slanted = !matches!(chain.slope, Slope::Normal);
        let by_axis = coords.iter().any(|(t, _)| matches!(t, b"ital" | b"slnt"));
        let synthetic_italic = slanted && matches!(wf.face.style, Slope::Normal) && !by_axis;
        let synthetic_bold = chain.weight >= 600.0 && wf.face.weight.1 < 600.0 && !coords.iter().any(|(t, _)| t == b"wght");
        let key = (face, coords.clone().into_iter().map(|(t, v)| (t, v.to_bits())).collect::<Vec<_>>(), features.clone(), synthetic_italic as u8 | (synthetic_bold as u8) << 1);
        if let Some(&i) = self.inst_ix.borrow().get(&key) {
            return i;
        }
        let tables = match (coords.is_empty() && features.is_empty()).then(|| self.base.borrow().get(&face).cloned()).flatten() {
            Some(t) => Some(t),
            // A panic in the font code loses the face, not the page.
            None => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| FaceTables::new_with(bytes.clone(), &coords, &features).ok().map(Arc::new))).ok().flatten(),
        };
        // Paint has 9 bits for the number of an instance in the key of a mask (`WEB` is the first face id).
        let made = tables.filter(|_| self.insts.borrow().len() < MAX_INSTANCES).and_then(|tables| {
            let upem = f32::from(tt.units_per_em()).max(1.0);
            // `ttf-parser` takes the `OS/2` typo metrics when `USE_TYPO_METRICS` is set, else `hhea`.
            let (a, d, g) = (f32::from(tt.ascender()), f32::from(tt.descender()), f32::from(tt.line_gap()));
            let f = &wf.face;
            let adjust = f.size_adjust / 100.0;
            let em = |v: f32, over: Option<f32>| over.map_or(v / upem, |o| o / 100.0) * adjust;
            Some(Instance { tables, face, ascent: em(a, f.ascent), descent: em(-d, f.descent), gap: em(g, f.line_gap), adjust, coords: coords.clone(), synthetic_italic, synthetic_bold })
        });
        let mut insts = self.insts.borrow_mut();
        let at = made.map(|m| {
            insts.push(m);
            insts.len() as u16 - 1
        });
        self.inst_ix.borrow_mut().insert(key, at);
        at
    }

    /// The face for a letter: the first family with a loaded face that holds it.
    pub fn pick(&self, chain: u16, c: char) -> Pick {
        let chains = self.chains.borrow();
        let Some(ch) = chains.get(chain as usize) else { return Pick::Built };
        for fam in &ch.fams {
            let set = self.set.borrow();
            for (k, &fi) in fam.faces.iter().enumerate() {
                let Some(wf) = set.face(fi) else { continue };
                if !covers(&wf.face, c) {
                    continue;
                }
                match &wf.state {
                    State::Unloaded => {
                        let mut w = self.wanted.borrow_mut();
                        if !w.contains(&fi) {
                            w.push(fi);
                        }
                    }
                    State::Loaded(_) => {
                        let slot = match fam.slots[k].get() {
                            Slot::Todo => {
                                let s = self.instance_for(fi, ch).map_or(Slot::No, Slot::Is);
                                fam.slots[k].set(s);
                                s
                            }
                            s => s,
                        };
                        if let Slot::Is(n) = slot {
                            if self.insts.borrow()[n as usize].tables.has(c) {
                                return Pick::Web(n);
                            }
                        }
                    }
                    State::Loading | State::Failed => {}
                }
                // The face that holds the letter in its range decides: the others of the segmented face do not hold it.
                break;
            }
        }
        Pick::Built
    }

    /// The instance for the line metrics of a chain: the first face of the first family that is loaded.
    fn primary(&self, chain: u16) -> Option<u16> {
        let chains = self.chains.borrow();
        let ch = chains.get(chain as usize)?;
        if let Some(p) = ch.primary.get() {
            return p;
        }
        let set = self.set.borrow();
        let mut found = None;
        'all: for fam in &ch.fams {
            for (k, &fi) in fam.faces.iter().enumerate().rev() {
                if matches!(set.face(fi).map(|w| &w.state), Some(State::Loaded(_))) {
                    let s = match fam.slots[k].get() {
                        Slot::Todo => {
                            let s = self.instance_for(fi, ch).map_or(Slot::No, Slot::Is);
                            fam.slots[k].set(s);
                            s
                        }
                        s => s,
                    };
                    if let Slot::Is(n) = s {
                        found = Some(n);
                        break 'all;
                    }
                }
            }
        }
        ch.primary.set(Some(found));
        found
    }

    fn builtin(&self, chain: u16) -> Face {
        self.chains.borrow().get(chain as usize).map_or(Face::Sans, |c| c.builtin)
    }

    /// Cut `text` where the face changes and call `f` for each run. A mark or a joiner has no width of its own: it stays with the letter before.
    fn runs(&self, chain: u16, text: &str, mut f: impl FnMut(Range<usize>, Pick)) {
        self.runs_in(chain, text, 0..text.len(), &mut f)
    }

    /// `runs` for `text[span]`: the ranges are offsets in `text`.
    fn runs_in(&self, chain: u16, text: &str, span: Range<usize>, mut f: impl FnMut(Range<usize>, Pick)) {
        let mut cur: Option<Pick> = None;
        let mut start = span.start;
        for (i, c) in text[span.clone()].char_indices().map(|(i, c)| (i + span.start, c)) {
            let p = match cur {
                Some(p) if !font::has_width(c) => p,
                _ => self.pick(chain, c),
            };
            if cur.is_some_and(|q| q != p) {
                f(start..i, cur.unwrap_or(Pick::Built));
                start = i;
            }
            cur = Some(p);
        }
        if let Some(p) = cur {
            f(start..span.end, p);
        }
    }

    fn scaled(&self, n: u16, u: Units) -> Units {
        let a = self.insts.borrow()[n as usize].adjust;
        if a == 1.0 { u } else { (u as f32 * a + 0.5) as Units }
    }

    pub(crate) fn run_width(&self, chain: u16, text: &str, range: Range<usize>, pick: Pick) -> Units {
        match pick {
            Pick::Built => font::width(self.builtin(chain), &text[range]),
            Pick::Web(n) => {
                let tables = self.insts.borrow()[n as usize].tables.clone();
                // `unit_width` looks at the byte before and after the range: a space there is measured with the word. Only when this face
                // draws the space: a `unicode-range` can leave it to the next face, and then the word has no kerning with it.
                let with_spaces = self.pick(chain, ' ') == Pick::Web(n);
                self.scaled(n, if with_spaces { tables.unit_width(text, range) } else { tables.unit_width(&text[range.clone()], 0..range.len()) })
            }
        }
    }
}

/// The variation coordinates that a request needs from the font: `wght`, `wdth`, `slnt` or `ital`, and `opsz`, each clamped to the range of
/// the axis and of the descriptor, and the axes of `font-variation-settings`. An axis at its default value is left out, so a static font and a variable font at its default have none.
fn coords_for(tt: &ttf_parser::Face, face: &bare_css::font_face::FontFace, chain: &Chain) -> Vec<([u8; 4], f32)> {
    if !tt.is_variable() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for a in tt.variation_axes() {
        let tag = a.tag.to_bytes();
        let want = match &tag {
            b"wght" => chain.weight.clamp(face.weight.0.min(face.weight.1), face.weight.0.max(face.weight.1)),
            b"wdth" => chain.look.stretch.clamp(face.stretch.0.min(face.stretch.1), face.stretch.0.max(face.stretch.1)),
            b"ital" => f32::from(matches!(chain.slope, Slope::Italic) && !matches!(face.style, Slope::Normal)),
            b"slnt" if !matches!(face.style, Slope::Normal) => match chain.slope {
                Slope::Italic => -14.0,
                Slope::Oblique(a, _) => -a,
                Slope::Normal => 0.0,
            },
            b"opsz" if chain.look.optical => chain.size,
            _ => a.def_value,
        };
        // `font-variation-settings` wins over the axes that the other properties set. Its last value for an axis counts.
        let want = chain.look.axes.iter().rev().find(|(t, _)| *t == tag).map_or(want, |x| x.1);
        let v = want.clamp(a.min_value, a.max_value);
        if v != a.def_value {
            out.push((tag, v));
        }
    }
    out
}

/// The face of a style that names a family of the page's set, or `None`: the built-in face `builtin` draws it. Only for a `font-family`
/// that is a list (a keyword never has a web face).
#[cold]
#[inline(never)]
pub fn face_of(style: &ComputedStyle, builtin: Face) -> Option<Face> {
    with(|r| r.chain_of(style, builtin)).flatten().map(Face::web)
}

/// The built-in face behind a chain: its bold and mono flags, and its advances for the letters that no web face has.
pub fn builtin(chain: u16) -> Face {
    with(|r| r.builtin(chain)).unwrap_or(Face::Sans)
}

/// The width of text in a chain, in 1/1000 em, with a run for each face.
pub fn width(chain: u16, text: &str) -> Units {
    with(|r| {
        let mut sum: Units = 0;
        r.runs(chain, text, |range, pick| sum = sum.saturating_add(r.run_width(chain, text, range, pick)));
        sum
    })
    .unwrap_or_else(|| font::width(Face::Sans, text))
}

/// The width of the word `text[word]` in a chain, with the single spaces next to it in `text` (a font can kern the space).
pub fn width_in(chain: u16, text: &str, word: Range<usize>) -> Units {
    with(|r| {
        let mut sum: Units = 0;
        r.runs_in(chain, text, word, |range, pick| sum = sum.saturating_add(r.run_width(chain, text, range, pick)));
        sum
    })
    .unwrap_or(0)
}

/// The width of one letter.
pub fn width_of(chain: u16, c: char) -> Units {
    let mut b = [0u8; 4];
    width(chain, c.encode_utf8(&mut b))
}

/// The width of a space. A tab and a run of spaces count in these.
pub fn space(chain: u16) -> Units {
    with(|r| match r.pick(chain, ' ') {
        Pick::Web(n) => {
            let t = r.insts.borrow()[n as usize].tables.clone();
            t.space_units().map_or(260, |u| r.scaled(n, u))
        }
        Pick::Built => r.builtin(chain).space(),
    })
    .unwrap_or(260)
}

/// Each letter with its width. A cluster (a ligature) gives its width to the first letter and 0 to the others. The widths of a run add
/// up to its width: each letter takes the difference of the rounded sums.
pub fn widths(chain: u16, text: &str) -> Vec<(char, Units)> {
    let mut out: Vec<(char, Units)> = text.chars().map(|c| (c, 0)).collect();
    // The byte offset of each letter, to find the letter of a cluster.
    let at: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    with(|r| {
        r.runs(chain, text, |range, pick| match pick {
            Pick::Built => {
                let f = r.builtin(chain);
                for (k, (c, w)) in font::widths(f, &text[range.clone()]).enumerate() {
                    let i = at.partition_point(|&o| o < range.start) + k;
                    out[i] = (c, w);
                }
            }
            Pick::Web(n) => {
                let (tables, adjust) = {
                    let i = r.insts.borrow();
                    (i[n as usize].tables.clone(), i[n as usize].adjust)
                };
                let mut gl = Vec::new();
                let run = &text[range.clone()];
                if !tables.clusters(run, &mut gl) {
                    for (k, c) in run.chars().enumerate() {
                        let i = at.partition_point(|&o| o < range.start) + k;
                        out[i] = (c, font::width_of(Face::Sans, c));
                    }
                    return;
                }
                let first = at.partition_point(|&o| o < range.start);
                let mut sum = 0i32;
                let mut done = 0;
                for (cluster, adv) in gl {
                    sum += adv;
                    let target = tables.units(sum);
                    let target = if adjust == 1.0 { target } else { (target as f32 * adjust + 0.5) as Units };
                    let letter = first + at[first..].partition_point(|&o| o < range.start + cluster as usize);
                    if let Some(slot) = out.get_mut(letter) {
                        slot.1 += target.saturating_sub(done);
                    }
                    done = target;
                }
            }
        })
    });
    out
}

/// The ascent, descent and line gap of the chain in em, from its first loaded face. `None` when no face is loaded.
pub fn line_numbers(chain: u16) -> Option<(f32, f32, f32)> {
    with(|r| r.primary(chain).map(|n| r.instance(n, |i| (i.ascent, i.descent, i.gap)))).flatten()
}

/// The runs of `text` for paint: the byte range of each, with the instance that draws it (`None`: the built-in face).
pub fn run_list(chain: u16, text: &str) -> Vec<(Range<usize>, Pick)> {
    let mut out = Vec::new();
    with(|r| r.runs(chain, text, |range, pick| out.push((range, pick))));
    out
}

/// The tables, the coordinates and the file of an instance, for paint.
pub fn instance_of<R>(n: u16, f: impl FnOnce(&Instance, &[u8]) -> R) -> Option<R> {
    with(|r| {
        let insts = r.insts.borrow();
        let i = insts.get(n as usize)?;
        let set = r.set.borrow();
        match &set.face(i.face)?.state {
            State::Loaded(b) => Some(f(i, b)),
            _ => None,
        }
    })
    .flatten()
}

/// The width of one run of `run_list`, in 1/1000 em.
pub fn run_width(chain: u16, text: &str, range: Range<usize>, pick: Pick) -> Units {
    with(|r| r.run_width(chain, text, range, pick)).unwrap_or(0)
}

/// The glyphs of `text` in instance `n`, in font units. `false` when the instance or the shaper fails.
pub fn glyphs_of(n: u16, text: &str, out: &mut Vec<crate::face_tables::PlacedGlyph>) -> bool {
    let tables = with(|r| r.insts.borrow().get(n as usize).map(|i| i.tables.clone())).flatten();
    tables.is_some_and(|t| t.glyphs(text, out).is_ok())
}
