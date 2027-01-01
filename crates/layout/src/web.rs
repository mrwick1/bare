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
//! for it, else to the built-in face of the generic family.
//!
//! With the installed fonts (`use_system`), a name that no rule has is asked of the host, a generic name stands for the font that Chrome
//! takes for it, and the list ends with the standard font. A letter that none of them has goes to an installed font with the letter. An
//! installed file is opened when a letter first gets to its name in the list.
//! A word that has letters of two faces is measured in runs, one for each face
//! (Chrome cuts the run where the font changes). A face that is not loaded yet draws nothing here: the letter goes on to the next family,
//! and the face goes on the list of requests (`take_requests`) for the loader.
//!
//! The registry is read through a thread-local (`install`), so `Face::of(style)` keeps its signature: about 130 callers in layout, paint
//! and the host read a face from a style, and most have no `Cx`. A page with no `@font-face` installs nothing, and `Face::of` pays no
//! lookup for it. A style whose `font-family` is a keyword (`serif`, `monospace`, `sans-serif`) reads the registry only with installed fonts.

use crate::boxes::{Kind, Tree};
use crate::face_tables::{FaceTables, Fx};
use crate::face_wide::is_wide;
use crate::font::{self, Face, Units, FINE};
use bare_css::cascade::{ComputedStyle, Styles};
use bare_css::families;
use bare_css::font_face::Style as Slope;
use bare_css::font_set::{covers, FontSet, Request, State, WebFace};
use bare_css::rare::font_list;
use bare_css::values::{Keyword, Property, Value};
use bare_html::dom::{Document, NodeData, NodeId};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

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
    set_active(registry.as_ref().is_some_and(|r| SYSTEM.get().is_some() || !r.set.borrow().is_empty()));
    forget();
    bare_css::values::FONT_UNITS_OF.set(|s| {
        let (m, size) = (font::Metrics::of(s), s.px(bare_css::values::Property::FontSize));
        let (ex, zero) = Face::of(s).chain().and_then(font_units).unwrap_or(font::BUILT_IN_UNITS);
        (ex, zero, if size > 0.0 { m.line_height(s) / size } else { 0.0 })
    });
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
    let of = |r: &Registry| {
        if r.generation.get() == 0 {
            r.generation.set(next_generation());
        }
        r.generation.get()
    };
    if !active() { 0 } else { with(of).unwrap_or(0) }
}

fn next_generation() -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Faces that text needs and that are not loaded yet, in the order that text asked: the numbers of the face set. Layout calls this at its end.
pub fn take_requests() -> Vec<u16> {
    with(|r| std::mem::take(&mut *r.wanted.borrow_mut())).unwrap_or_default()
}

/// A face of an installed font: what a rule would say of it, with the file, and the tables at its default instance.
pub struct Installed {
    pub face: WebFace,
    pub tables: Arc<FaceTables>,
}

/// The faces that the text of a page needs and that are not loaded yet (`take_requests`), from its styles alone. A layout can ask for more: the
/// text of a control and the number of a list item are not in the tree.
pub fn text_requests(doc: &Document, styles: &Styles) -> Vec<u16> {
    let tree = Tree::new(doc, styles);
    // The letters that were asked for, for each chain: ASCII has a bit each.
    let (mut ascii, mut others) = (HashMap::<u16, u128>::new(), HashSet::new());
    let mut stack: Vec<NodeId> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop() {
        match tree.kind(n) {
            Kind::None => {}
            Kind::Text => {
                let NodeData::Text(span) = *doc.data(n) else { continue };
                let text = doc.text(span);
                if text.bytes().all(|b| b.is_ascii_whitespace()) {
                    continue;
                }
                let Some(chain) = Face::of(tree.style(n)).chain() else { continue };
                // All its letters count as asked for when no family of the list has a file to load.
                let seen = ascii.entry(chain).or_insert_with(|| if with(|r| r.unloaded(chain)) == Some(true) { 0 } else { u128::MAX });
                if *seen == u128::MAX && text.is_ascii() {
                    continue;
                }
                for c in text.chars().map(|c| if c.is_ascii_whitespace() { ' ' } else { c }) {
                    let new = if c.is_ascii() { std::mem::replace(seen, *seen | 1 << c as u32) & 1 << c as u32 == 0 } else { others.insert((chain, c)) };
                    if new && with(|r| r.ask(chain, c)) == Some(true) {
                        // Most letters are in the face that was asked for now: they need no look.
                        *seen |= with(|r| r.settled(chain)).unwrap_or(0);
                    }
                }
            }
            _ => {
                let at = stack.len();
                stack.extend(doc.flat_children(n));
                stack[at..].reverse();
            }
        }
    }
    take_requests()
}

/// Are the installed fonts in use in this process?
#[inline]
pub fn system() -> bool {
    SYSTEM.get().is_some()
}

/// The installed fonts. The host answers (`bare::installed`), and keeps the answers: the same question gives the same `Arc`.
pub trait System: Sync {
    /// The name of the font for a generic family (`serif`), or `None` when the system has none for it. Then the next name has its turn.
    /// The font of `serif` is also at the end of each list, as in Chrome.
    fn generic(&self, name: &str) -> Option<&'static str>;
    /// The face for a family name, or `None` when no installed font stands for the name.
    fn find(&self, family: &str, want: &Request) -> Option<Arc<Installed>>;
    /// A face that has the letter, when no family of the list has it.
    /// `color`: a font of color pictures, for an emoji.
    fn for_char(&self, c: char, color: bool) -> Option<Arc<Installed>>;
}

static SYSTEM: OnceLock<&'static dyn System> = OnceLock::new();

/// Read the installed fonts in this process from now on. Without this call, text has the built-in faces and the web fonts only, and the pixels
/// do not depend on the machine: the tests run so.
pub fn use_system(system: &'static dyn System) {
    if SYSTEM.set(system).is_ok() {
        THREADS.fetch_add(1, Ordering::Relaxed);
    }
}

/// The number of the first face of an installed font. The faces of the set have the numbers below it.
const INSTALLED: u16 = 0x8000;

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
    /// The number of the face in the set, or of an installed face.
    pub face: u16,
    /// The place of the face in its file: not 0 only in a collection.
    pub index: u32,
    /// Ascent, descent and line gap in em, with the overrides and `size-adjust` applied.
    pub ascent: f32,
    pub descent: f32,
    pub gap: f32,
    /// The average width of a letter and the width of the box that holds any glyph, in em. A text field takes its width from them.
    average: f32,
    widest: f32,
    /// The height of the `x` and the width of the `0` in em.
    ex: f32,
    zero: f32,
    /// `size-adjust` as a factor: it scales the advances.
    pub adjust: f32,
    /// The variation coordinates, for paint.
    pub coords: Vec<([u8; 4], f32)>,
    /// The style asks for italic and the face has none (no `ital` or `slnt` axis was set, and the rule says `normal`): paint leans the glyphs,
    /// as it does for the built-in faces.
    pub synthetic_italic: bool,
    /// Chrome draws a heavier outline for a request of weight 600 or more that only a face whose rule gives a lighter weight can serve, also when its file has a `wght` axis. Advances stay.
    pub synthetic_bold: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Todo,
    Is(u16),
    No,
}

enum Fam {
    /// The faces of the segmented face, the last rule first (the later rule wins for a letter).
    Rules { faces: Vec<u16>, slots: Vec<Cell<Slot>> },
    /// The name of an installed font. The host is asked when a letter first gets here.
    Installed { name: Arc<str>, slot: Cell<Slot> },
}

/// What the rare font properties of a style ask for: `font-stretch`, `font-feature-settings`, `font-variation-settings`, `font-kerning`,
/// `font-optical-sizing`, `font-variant-alternates`, `font-variant-ligatures` and `font-variant-numeric`.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    stretch: f32,
    /// `font-optical-sizing: auto`: the `opsz` axis follows the font size.
    optical: bool,
    /// The features of the `font-variant-*` properties and `font-kerning`, then the ones of `font-feature-settings`, which win.
    features: Vec<([u8; 4], u32)>,
    axes: Vec<([u8; 4], f32)>,
    /// `font-variant-alternates`. The family of a face gives its names a meaning (`FontSet::features_of`).
    alternates: Option<Arc<str>>,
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
            alternates: list(Property::FontVariantAlternates),
            axes: axes.iter().flat_map(|l| settings(l)).collect(),
        }
    }

    /// The features for a font, with the ones that change nothing left out, so that the font keeps its fast tables: a feature that the font does
    /// not have, and a common one that is only turned on. `spaced`: the text has `letter-spacing`, and then Chrome joins no
    /// letters, also with `font-variant-ligatures: common-ligatures`. Only `font-feature-settings` turns them on.
    fn features_in(&self, tt: &ttf_parser::Face, spaced: bool, alternates: &[([u8; 4], u32)]) -> Vec<([u8; 4], u32)> {
        let has = |tag: &[u8; 4]| tag == b"kern" || [tt.tables().gsub, tt.tables().gpos].into_iter().flatten().any(|t| t.features.into_iter().any(|f| &f.tag.to_bytes() == tag));
        let off: &[([u8; 4], u32)] = if spaced { &[(*b"liga", 0), (*b"clig", 0)] } else { &[] };
        let all: Vec<_> = off.iter().chain(alternates).chain(&self.features).copied().filter(|(t, _)| has(t)).collect();
        const ON: [&[u8; 4]; 8] = [b"kern", b"liga", b"clig", b"calt", b"rlig", b"ccmp", b"locl", b"mark"];
        if all.iter().all(|(t, v)| *v == 1 && ON.contains(&t)) { Vec::new() } else { all }
    }
}

struct Chain {
    builtin: Face,
    fams: Vec<Fam>,
    /// The instance that draws all of printable ASCII, when there is one: then a word of ASCII needs no look at each letter.
    ascii: Cell<Option<Option<u16>>>,
    /// The instances for letters that no family of the list has.
    others: RefCell<HashMap<(char, bool), Option<u16>>>,
    /// The answers of `Registry::pick_in`. An answer that asked for the file of a face is not kept.
    picks: RefCell<HashMap<char, Pick, BuildHasherDefault<Fx>>>,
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
    /// The faces of installed fonts that this page uses. Their numbers start at `INSTALLED`.
    installed: RefCell<Vec<Arc<Installed>>>,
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
            self.generation.set(next_generation());
            self.base.borrow_mut().clear();
            self.insts.borrow_mut().clear();
            self.inst_ix.borrow_mut().clear();
            self.wanted.borrow_mut().clear();
        }
        let me = self as *const Registry;
        CURRENT.with_borrow(|c| {
            if c.as_deref().is_some_and(|c| std::ptr::eq(c, me)) {
                set_active(SYSTEM.get().is_some() || !empty);
                forget();
            }
        });
    }

    /// Call `f` with the face of this number, of the set or of an installed font.
    fn face<R>(&self, n: u16, f: impl FnOnce(&WebFace) -> R) -> Option<R> {
        match n.checked_sub(INSTALLED) {
            Some(i) => self.installed.borrow().get(usize::from(i)).map(|i| f(&i.face)),
            None => self.set.borrow().face(n).map(f),
        }
    }

    /// The number of an installed face on this page.
    fn add_installed(&self, i: Arc<Installed>) -> Option<u16> {
        let mut all = self.installed.borrow_mut();
        let at = all.iter().position(|a| Arc::ptr_eq(a, &i)).unwrap_or(all.len());
        if at == all.len() {
            all.push(i);
        }
        u16::try_from(at).ok().filter(|n| *n < INSTALLED).map(|n| n + INSTALLED)
    }

    /// The tables of a face at its default instance, if the host made them.
    fn base_of(&self, face: u16) -> Option<Arc<FaceTables>> {
        match face.checked_sub(INSTALLED) {
            Some(i) => self.installed.borrow().get(usize::from(i)).map(|i| i.tables.clone()),
            None => self.base.borrow().get(&face).cloned(),
        }
    }

    /// The face set that layout reads now.
    pub fn faces(&self) -> Rc<FontSet> {
        self.set.borrow().clone()
    }

    /// Change the face set in place: a state of a face, a script face that joins. The instances stay (the numbers of the faces
    /// do not move). The chains are made again only when the version moved: a kept display list holds the numbers of the chains. A caller that moves the numbers gives a new set with `set_faces` and `reset`.
    pub fn edit<R>(&self, f: impl FnOnce(&mut FontSet) -> R) -> R {
        let before = self.set.borrow().version;
        let r = f(Rc::make_mut(&mut self.set.borrow_mut()));
        let empty = self.set.borrow().is_empty();
        if self.set.borrow().version != before {
            self.chains.borrow_mut().clear();
            self.chain_ix.borrow_mut().clear();
        }
        let me = self as *const Registry;
        CURRENT.with_borrow(|c| {
            if c.as_deref().is_some_and(|c| std::ptr::eq(c, me)) {
                set_active(SYSTEM.get().is_some() || !empty);
                forget();
            }
        });
        r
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
        let list = family_bits(style.get(Property::FontFamily))?;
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
        let set = self.set.borrow();
        let slope = match slope {
            2 => Slope::Italic,
            1 => Slope::Oblique(14.0, 14.0),
            _ => Slope::Normal,
        };
        let look = self.looks.borrow()[look as usize].clone();
        let req = Request { weight, style: slope, stretch: look.stretch };
        let mut fams = Vec::new();
        let installed = |name: &str| Fam::Installed { name: name.into(), slot: Cell::new(Slot::Todo) };
        let mut add = |text: &str, generic: bool| {
            if generic {
                fams.extend(SYSTEM.get().and_then(|s| s.generic(text)).map(installed));
                // With the built-in faces only, the face of the generic name ends the list.
                return system();
            }
            let mut faces = set.group(text, &req);
            if !faces.is_empty() {
                faces.reverse();
                fams.push(Fam::Rules { slots: faces.iter().map(|_| Cell::new(Slot::Todo)).collect(), faces });
            } else if system() {
                fams.push(installed(text));
            }
            true
        };
        match style.get(Property::FontFamily) {
            Value::Keyword(k) => {
                add(k.name(), true);
            }
            list => {
                for n in families::names(list)?.iter() {
                    if !add(&n.text, n.generic) {
                        break;
                    }
                }
            }
        }
        fams.extend(SYSTEM.get().and_then(|s| s.generic("serif")).map(installed));
        (!fams.is_empty() && self.chains.borrow().len() < Face::MAX_CHAINS).then(|| Chain { builtin, fams, ascii: Cell::new(None), others: RefCell::default(), picks: RefCell::default(), weight, slope, look, size, plain, primary: Cell::new(None) })
    }

    /// The instance of face `face` for the request of `chain`, made on first use. `None` when the file is not good.
    fn instance_for(&self, face: u16, chain: &Chain) -> Option<u16> {
        self.face(face, |wf| self.make_instance(face, wf, chain)).flatten()
    }

    fn make_instance(&self, face: u16, wf: &WebFace, chain: &Chain) -> Option<u16> {
        let (bytes, index) = wf.state.file()?;
        let Ok(tt) = ttf_parser::Face::parse(bytes, index) else { return None };
        let coords = coords_for(&tt, &wf.face, chain);
        let features = chain.look.features_in(&tt, chain.plain, &chain.look.alternates.as_ref().map_or_else(Vec::new, |l| self.set.borrow().features_of(l, &wf.face.family)));
        // The instance holds what paint needs for a request that the face cannot serve (heavier or slanted outlines), so those are in the key.
        let slanted = !matches!(chain.slope, Slope::Normal);
        let by_axis = coords.iter().any(|(t, _)| matches!(t, b"ital" | b"slnt"));
        let synthetic_italic = slanted && matches!(wf.face.style, Slope::Normal) && !by_axis;
        let synthetic_bold = chain.weight >= 600.0 && wf.face.weight.1 < 600.0;
        let key = (face, coords.clone().into_iter().map(|(t, v)| (t, v.to_bits())).collect::<Vec<_>>(), features.clone(), synthetic_italic as u8 | (synthetic_bold as u8) << 1);
        if let Some(&i) = self.inst_ix.borrow().get(&key) {
            return i;
        }
        let tables = match (coords.is_empty() && features.is_empty()).then(|| self.base_of(face)).flatten() {
            Some(t) => Some(t),
            // A panic in the font code loses the face, not the page.
            None => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match &wf.state {
                    State::Loaded(b) => FaceTables::new_with(b.clone(), &coords, &features),
                    State::Installed(b, i) => FaceTables::installed(b, *i, &coords, &features),
                    _ => return None,
                }
                .ok()
                .map(Arc::new)
            }))
            .ok()
            .flatten(),
        };
        // Paint has 9 bits for the number of an instance in the key of a mask (`WEB` is the first face id).
        let made = tables.filter(|_| self.insts.borrow().len() < MAX_INSTANCES).and_then(|tables| {
            let upem = f32::from(tt.units_per_em()).max(1.0);
            // `ttf-parser` takes the `OS/2` typo metrics when `USE_TYPO_METRICS` is set, else `hhea`.
            let (a, d, g) = (f32::from(tt.ascender()), f32::from(tt.descender()), f32::from(tt.line_gap()));
            let f = &wf.face;
            let adjust = f.size_adjust / 100.0;
            let em = |v: f32, over: Option<f32>| over.map_or(v / upem, |o| o / 100.0) * adjust;
            let average = tt.raw_face().table(ttf_parser::Tag::from_bytes(b"OS/2")).and_then(|t| Some(f32::from(i16::from_be_bytes(t.get(2..4)?.try_into().ok()?))));
            let average = average.filter(|&a| a > 0.0).unwrap_or_else(|| tt.glyph_index('x').and_then(|g| tt.glyph_hor_advance(g)).map_or(0.0, f32::from));
            let all = tt.global_bounding_box();
            // Skia measures the `x` when the font does not give its height, and Chrome takes 0.56 of the ascent when there is no `x`.
            let ex = tt.x_height().filter(|&x| x != 0).or_else(|| Some(tt.glyph_bounding_box(tt.glyph_index('x')?)?.y_max)).map_or(a * 0.56, f32::from);
            let zero = tt.glyph_index('0').and_then(|g| tt.glyph_hor_advance(g)).map_or(upem / 2.0, f32::from);
            let widest = f32::from(all.x_max) - f32::from(all.x_min);
            Some(Instance { average: em(average, None), widest: em(widest, None), ex: em(ex, None), zero: em(zero, None), tables, face, index, ascent: em(a, f.ascent), descent: em(-d, f.descent), gap: em(g, f.line_gap), adjust, coords: coords.clone(), synthetic_italic, synthetic_bold })
        });
        let mut insts = self.insts.borrow_mut();
        let at = made.map(|m| {
            insts.push(m);
            insts.len() as u16 - 1
        });
        self.inst_ix.borrow_mut().insert(key, at);
        at
    }

    /// The instance of an installed font for a chain, and the slot that keeps it.
    fn installed_for(&self, name: &str, slot: &Cell<Slot>, ch: &Chain) -> Option<u16> {
        if slot.get() == Slot::Todo {
            let req = Request { weight: ch.weight, style: ch.slope, stretch: ch.look.stretch };
            let found = SYSTEM.get().and_then(|s| s.find(name, &req)).and_then(|i| self.add_installed(i));
            slot.set(found.and_then(|f| self.instance_for(f, ch)).map_or(Slot::No, Slot::Is));
        }
        if let Slot::Is(n) = slot.get() { Some(n) } else { None }
    }

    /// The instance of a loaded face of the set for a chain.
    fn loaded_for(&self, face: u16, slot: &Cell<Slot>, ch: &Chain) -> Option<u16> {
        if slot.get() == Slot::Todo {
            slot.set(self.instance_for(face, ch).map_or(Slot::No, Slot::Is));
        }
        if let Slot::Is(n) = slot.get() { Some(n) } else { None }
    }

    /// The face for a letter: the first family with a loaded face that holds it.
    pub fn pick(&self, chain: u16, c: char) -> Pick {
        let chains = self.chains.borrow();
        let Some(ch) = chains.get(chain as usize) else { return Pick::Built };
        if matches!(c, ' '..='~') {
            if let Some(n) = self.ascii(ch) {
                return Pick::Web(n);
            }
        }
        self.pick_in(ch, c)
    }

    /// The instance that draws all of printable ASCII for a chain.
    fn ascii(&self, ch: &Chain) -> Option<u16> {
        if let Some(known) = ch.ascii.get() {
            return known;
        }
        let set = self.set.borrow();
        // A question about a face that is not loaded asks for its file. The chain is made again when it loads.
        let waits = ch.fams.iter().any(|f| match f {
            Fam::Rules { faces, .. } => faces.iter().filter_map(|&f| set.face(f)).any(|w| !w.state.ended() && w.face.ranges.iter().any(|r| r.0 <= '~' as u32 && r.1 >= ' ' as u32)),
            Fam::Installed { .. } => false,
        });
        let one = (!waits).then(|| self.pick_in(ch, ' ')).and_then(|p| match p {
            Pick::Web(n) if ('!'..='~').all(|c| self.pick_in(ch, c) == p) => Some(n),
            _ => None,
        });
        ch.ascii.set(Some(one));
        one
    }

    /// `pick` for a letter with the emoji variation or a skin tone after it. A font of color pictures comes before the families of the list.
    #[cold]
    fn pick_picture(&self, chain: u16, c: char) -> Pick {
        let n = self.chains.borrow().get(chain as usize).and_then(|ch| self.other(ch, c, true));
        n.map_or_else(|| self.pick(chain, c), Pick::Web)
    }

    fn pick_in(&self, ch: &Chain, c: char) -> Pick {
        if let Some(&p) = ch.picks.borrow().get(&c) {
            return p;
        }
        let (p, asked) = self.find_pick(ch, c);
        if !asked {
            ch.picks.borrow_mut().insert(c, p);
        }
        p
    }

    /// The face for a letter, and if it asked for the file of another face.
    fn find_pick(&self, ch: &Chain, c: char) -> (Pick, bool) {
        let (mut asked, mut waits) = (false, false);
        let has = |n: u16| self.insts.borrow()[n as usize].tables.has(c);
        for fam in &ch.fams {
            match fam {
                Fam::Installed { name, slot } => {
                    if let Some(n) = self.installed_for(name, slot, ch).filter(|&n| has(n)) {
                        return (Pick::Web(n), asked);
                    }
                }
                Fam::Rules { faces, slots } => {
                    let set = self.set.borrow();
                    // The face that holds the letter in its range decides: the others of the segmented face do not hold it.
                    let Some((k, wf)) = faces.iter().enumerate().find_map(|(k, &f)| set.face(f).filter(|w| covers(&w.face, c)).map(|w| (k, w))) else { continue };
                    match &wf.state {
                        State::Unloaded => {
                            asked = true;
                            let mut w = self.wanted.borrow_mut();
                            // While the file of a family before it is on its way, this one is not needed yet (as in Chrome).
                            if !waits && !w.contains(&faces[k]) {
                                w.push(faces[k]);
                            }
                            waits = true;
                        }
                        State::Loaded(_) | State::Installed(..) => {
                            if let Some(n) = self.loaded_for(faces[k], &slots[k], ch).filter(|&n| has(n)) {
                                return (Pick::Web(n), asked);
                            }
                        }
                        State::Loading => waits = true,
                        State::Failed => {}
                    }
                }
            }
        }
        (self.other(ch, c, false).map_or(Pick::Built, Pick::Web), asked)
    }

    /// Does a family of the list have a face that is not loaded?
    fn unloaded(&self, chain: u16) -> bool {
        let (chains, set) = (self.chains.borrow(), self.set.borrow());
        let faces = chains.get(chain as usize).into_iter().flat_map(|ch| &ch.fams).filter_map(|f| if let Fam::Rules { faces, .. } = f { Some(faces) } else { None });
        faces.flatten().any(|&f| set.face(f).is_some_and(|w| matches!(w.state, State::Unloaded)))
    }

    /// Ask for the file of the face that draws a letter, if it is not loaded. Gives whether it is a new one.
    fn ask(&self, chain: u16, c: char) -> bool {
        let Some(f) = self.missing(chain, c) else { return false };
        let mut w = self.wanted.borrow_mut();
        let new = !w.contains(&f);
        if new {
            w.push(f);
        }
        new
    }

    /// The ASCII letters that need no other file than the ones that were asked for.
    fn settled(&self, chain: u16) -> u128 {
        let done = |b: &u8| self.missing(chain, *b as char).is_none_or(|f| self.wanted.borrow().contains(&f));
        (0..128).filter(done).fold(0, |m, b| m | 1 << b)
    }

    /// The face that draws a letter, when its file is not loaded and not on its way. It stops there: `pick` would load an installed font for the
    /// time until the file is here.
    fn missing(&self, chain: u16, c: char) -> Option<u16> {
        let chains = self.chains.borrow();
        let ch = chains.get(chain as usize)?;
        let has = |n: u16| self.insts.borrow()[n as usize].tables.has(c);
        for fam in &ch.fams {
            match fam {
                Fam::Installed { name, slot } => {
                    if self.installed_for(name, slot, ch).is_some_and(has) {
                        return None;
                    }
                }
                Fam::Rules { faces, slots } => {
                    let set = self.set.borrow();
                    let Some((k, wf)) = faces.iter().enumerate().find_map(|(k, &f)| set.face(f).filter(|w| covers(&w.face, c)).map(|w| (k, w))) else { continue };
                    match &wf.state {
                        State::Unloaded => return Some(faces[k]),
                        State::Loading => return None,
                        State::Loaded(_) | State::Installed(..) if self.loaded_for(faces[k], &slots[k], ch).is_some_and(has) => return None,
                        _ => {}
                    }
                }
            }
        }
        None
    }

    /// The instance of an installed font for a letter that no family of the list has.
    /// `emoji`: the next character asks for the color picture.
    fn other(&self, ch: &Chain, c: char, emoji: bool) -> Option<u16> {
        let system = SYSTEM.get()?;
        if c.is_control() || !font::has_width(c) {
            return None;
        }
        if let Some(&n) = ch.others.borrow().get(&(c, emoji)) {
            return n;
        }
        let n = (emoji || is_picture(c)).then(|| system.for_char(c, true)).flatten().or_else(|| system.for_char(c, false)).and_then(|i| self.add_installed(i)).and_then(|f| self.instance_for(f, ch));
        ch.others.borrow_mut().insert((c, emoji), n);
        n
    }

    /// The instance for the line metrics of a chain: the first face of the first family that is loaded.
    fn primary(&self, chain: u16) -> Option<u16> {
        let chains = self.chains.borrow();
        let ch = chains.get(chain as usize)?;
        if let Some(p) = ch.primary.get() {
            return p;
        }
        let set = self.set.borrow();
        let found = ch.fams.iter().find_map(|fam| match fam {
            Fam::Installed { name, slot } => self.installed_for(name, slot, ch),
            Fam::Rules { faces, slots } => faces.iter().zip(slots).rev().filter(|(f, _)| set.face(**f).is_some_and(|w| w.state.file().is_some())).find_map(|(&f, slot)| self.loaded_for(f, slot, ch)),
        });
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
        if !span.is_empty() && text.as_bytes()[span.clone()].iter().all(|b| matches!(b, b' '..=b'~')) {
            if let Some(n) = self.chains.borrow().get(chain as usize).and_then(|ch| self.ascii(ch)) {
                return f(span, Pick::Web(n));
            }
        }
        let mut cur: Option<Pick> = None;
        let mut start = span.start;
        for (i, c) in text[span.clone()].char_indices().map(|(i, c)| (i + span.start, c)) {
            let p = match cur {
                Some(p) if !font::has_width(c) => p,
                _ if asks_picture(&text.as_bytes()[i + c.len_utf8()..]) => self.pick_picture(chain, c),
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

    /// `kerning` of two letters of one face that no rule starts at: only the rounding of their widths.
    fn wide_kerning(&self, chain: u16, a: char, b: char) -> Option<i32> {
        let Pick::Web(n) = self.pick(chain, a) else { return None };
        if self.pick(chain, b) != Pick::Web(n) {
            return None;
        }
        let tables = self.insts.borrow()[n as usize].tables.clone();
        let (a, b) = (tables.wide_adv(a)?, tables.wide_adv(b)?);
        let width = |w| self.scaled(n, tables.units(w)) as i32;
        Some(width(a + b) - width(a) - width(b))
    }

    pub(crate) fn run_width(&self, chain: u16, text: &str, range: Range<usize>, pick: Pick) -> Units {
        match pick {
            Pick::Built => font::width(self.builtin(chain), &text[range]).saturating_mul(FINE),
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

/// Is the letter an emoji that is a color picture with nothing after it (`Emoji_Presentation`)?
fn is_picture(c: char) -> bool {
    static ALL: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    let all = ALL.get_or_init(|| bare_unicode::property::property_ranges("Emoji_Presentation", None).unwrap_or_default());
    let i = all.partition_point(|r| r.1 < c as u32);
    all.get(i).is_some_and(|r| r.0 <= c as u32)
}

/// Does the text after a letter start with U+FE0F or a skin tone (U+1F3FB to U+1F3FF)?
fn asks_picture(rest: &[u8]) -> bool {
    matches!(rest, [0xef, 0xb8, 0x8f, ..] | [0xf0, 0x9f, 0x8f, 0xbb..=0xbf, ..])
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

/// The number of a `font-family` for a key: the list, or the keyword.
fn family_bits(v: Value) -> Option<u32> {
    match v {
        Value::Number(n) => Some(n.to_bits()),
        // A NaN with the number of the keyword: no list has these bits.
        Value::Keyword(k @ (Keyword::Serif | Keyword::SansSerif | Keyword::Monospace)) => Some(0xffff_0000 | k as u32),
        _ => None,
    }
}

/// What a face depends on, as the style gives it with no lookup: the family, the weight, the slope, the size, the spacing and the picture set.
type Asked = (Value, Value, Value, u32, bool, u32);

thread_local! {
    /// The last answers of `face_of`: callers ask for the same few styles many times. Empty after each change of the registry.
    static LAST: RefCell<[Option<(Asked, Option<Face>)>; 32]> = const { RefCell::new([None; 32]) };
}

fn forget() {
    LAST.with_borrow_mut(|l| *l = [None; 32]);
}

/// The face of a style that names a family of the page's set or an installed font, or `None`: the built-in face `builtin` draws it.
#[cold]
#[inline(never)]
pub fn face_of(style: &ComputedStyle, builtin: Face) -> Option<Face> {
    let family = style.get(Property::FontFamily);
    let bits = family_bits(family)?;
    let size = style.px(Property::FontSize).to_bits();
    let asked: Asked = (family, style.get(Property::FontWeight), style.get(Property::FontStyle), size, style.px(Property::LetterSpacing) != 0.0, style.picture_set());
    let at = ((bits ^ size ^ asked.5).wrapping_mul(0x9e37_79b9) >> 27) as usize;
    if let Some((_, face)) = LAST.with_borrow(|l| l[at].filter(|(a, _)| *a == asked)) {
        return face;
    }
    let face = with(|r| r.chain_of(style, builtin)).flatten().map(Face::web);
    LAST.with_borrow_mut(|l| l[at] = Some((asked, face)));
    face
}

/// The built-in face behind a chain: its bold and mono flags, and its advances for the letters that no web face has.
pub fn builtin(chain: u16) -> Face {
    with(|r| r.builtin(chain)).unwrap_or(Face::Sans)
}

/// The width of text in a chain, in `Units` of a chain (`FINE`), with a run for each face.
pub fn width(chain: u16, text: &str) -> Units {
    with(|r| {
        let mut sum: Units = 0;
        r.runs(chain, text, |range, pick| sum = sum.saturating_add(r.run_width(chain, text, range, pick)));
        sum
    })
    .unwrap_or_else(|| font::width(Face::Sans, text).saturating_mul(FINE))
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

/// How much closer (below 0) or wider the letters `a` and `b` are next to each other.
pub fn kerning(chain: u16, a: char, b: char) -> i32 {
    if is_wide(a) && is_wide(b) && let Some(k) = with(|r| r.wide_kerning(chain, a, b)).flatten() {
        return k;
    }
    let mut both = String::with_capacity(8);
    both.extend([a, b]);
    width(chain, &both) as i32 - width_of(chain, a) as i32 - width_of(chain, b) as i32
}

/// The width of the word at the start of `text`, `len` bytes long, when it is ASCII and one face draws all of printable ASCII, with a
/// `size-adjust` that leaves its widths as they are: one look at the face for the whole word. `None`: ask `width_in`.
pub fn ascii_width(chain: u16, text: &str, len: usize) -> Option<Units> {
    with(|r| {
        let n = r.chains.borrow().get(chain as usize).and_then(|ch| r.ascii(ch))?;
        let i = &r.insts.borrow()[n as usize];
        if i.adjust == 1.0 { i.tables.ascii_width(text, len) } else { None }
    })
    .flatten()
}

/// `kerning` of a space and the letter `c` after it.
pub fn after_space(chain: u16, c: char) -> i32 {
    with(|r| {
        let one = if matches!(c, ' '..='~') { r.chains.borrow().get(chain as usize).and_then(|ch| r.ascii(ch)) } else { None };
        let n = match one.map_or_else(|| r.pick(chain, ' '), Pick::Web) {
            Pick::Web(n) if one.is_some() || r.pick(chain, c) == Pick::Web(n) => n,
            _ => return 0,
        };
        let i = &r.insts.borrow()[n as usize];
        let k = i.tables.after_space(c);
        if i.adjust == 1.0 { k as i32 } else { (k as f32 * i.adjust).round() as i32 }
    })
    .unwrap_or(0)
}

/// The width of a space. A tab and a run of spaces count in these.
pub fn space(chain: u16) -> Units {
    with(|r| match r.pick(chain, ' ') {
        Pick::Web(n) => {
            let t = r.insts.borrow()[n as usize].tables.clone();
            t.space_units().map_or(260 * FINE, |u| r.scaled(n, u))
        }
        Pick::Built => r.builtin(chain).space() * FINE,
    })
    .unwrap_or(260 * FINE)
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
                    out[i] = (c, w * FINE);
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
                        out[i] = (c, font::width_of(Face::Sans, c) * FINE);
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

/// The average and the greatest letter width of the chain in em, from its first loaded face.
#[cold]
pub fn letter_widths(chain: u16) -> Option<(f32, f32)> {
    with(|r| r.primary(chain).map(|n| r.instance(n, |i| (i.average, i.widest)))).flatten()
}

/// The height of the `x` and the width of the `0` of the chain in em, from its first loaded face.
#[cold]
pub fn font_units(chain: u16) -> Option<(f32, f32)> {
    with(|r| r.primary(chain).map(|n| r.instance(n, |i| (i.ex, i.zero)))).flatten()
}

/// Call `f` with the line numbers (`line_numbers`) of each face that draws a part of `text` and is not the one that the line numbers of the
/// chain come from. `None`: the built-in face.
pub fn other_lines(chain: u16, text: &str, mut f: impl FnMut(Option<(f32, f32, f32)>)) {
    with(|r| {
        let first = r.primary(chain).map_or(Pick::Built, Pick::Web);
        if text.is_ascii() && r.chains.borrow().get(chain as usize).and_then(|ch| r.ascii(ch)).map(Pick::Web) == Some(first) {
            return;
        }
        let mut last = first;
        r.runs(chain, text, |range, pick| {
            // A newline of the source is a space, and no face has it.
            if pick != first && pick != last && text[range].bytes().any(|b| b > b' ') {
                f(if let Pick::Web(n) = pick { Some(r.instance(n, |i| (i.ascent, i.descent, i.gap))) } else { None });
            }
            last = pick;
        });
    });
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
        r.face(i.face, |w| w.state.file().map(|(b, _)| f(i, b))).flatten()
    })
    .flatten()
}

/// Where a run of text that starts at `x` ends on the 1/64 px grid. `w` is the sum of its word widths. Chrome adds up the advances of the
/// letters, each one rounded to 1/65536 px, and then goes up to the grid. `w` tells the answer unless it ends close to a grid line: only then is
/// the run measured again. `more`: the part of `w` from `letter-spacing` and `word-spacing`.
#[cold]
#[inline(never)]
pub fn run_end<'t>(chain: u16, size: f32, x: f32, (w, more): (f32, f32), raw: &str, text: impl FnOnce() -> std::borrow::Cow<'t, str>) -> f32 {
    let size = font::cut(size);
    let Some((wider, whole)) = with(|r| r.primary(chain).map(|n| r.instance(n, |i| i.tables.stretch(size * i.adjust)))).flatten() else { return font::lu_up(x + w) };
    // The rounded scale makes all letters a little wider or narrower.
    let near = f64::from(x + more) * 64.0 + f64::from(w - more) * 64.0 * wider;
    let slack = raw.len() as f64 * 0.5 / 1024.0 + 0.01;
    if (near - near.round()).abs() > slack {
        return (near.ceil() / 64.0) as f32;
    }
    // No advance has a part that rounds away: the run ends on the line.
    if whole && more == 0.0 && (near - near.round()).abs() < 0.01 && raw.is_ascii() {
        return (near.round() / 64.0) as f32;
    }
    let text = text();
    let (mut pens, mut out, mut built) = (0i64, Vec::new(), 0.0);
    for (range, pick) in run_list(chain, &text) {
        match pick {
            Pick::Built => built += run_width(chain, &text, range, pick) as f32 * size / Face::web(chain).per_em(),
            Pick::Web(n) => {
                out.clear();
                let Some(scale) = with(|r| r.instance(n, |i| i.tables.scale(size * i.adjust))) else { return font::lu_up(x + w) };
                let tables = with(|r| r.insts.borrow()[n as usize].tables.clone()).expect("an instance");
                if let Some(sum) = tables.table_run(&text[range.clone()], &scale) {
                    pens += sum;
                    continue;
                }
                let Ok(end) = tables.glyphs(&text[range], &mut out) else { return font::lu_up(x + w) };
                let mut from = 0;
                for to in out.iter().skip(1).map(|g| g.x).chain([end]) {
                    pens += scale.advance(to - from);
                    from = to;
                }
            }
        }
    }
    let exact = f64::from(x + more) * 64.0 + pens as f64 / 1024.0 + f64::from(built) * 64.0;
    // The kerning with the text before it is not in `text`.
    if (exact - near).abs() > slack + 0.05 { font::lu_up(x + w) } else { ((exact - 1e-6).ceil() / 64.0) as f32 }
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
