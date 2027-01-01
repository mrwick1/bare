//! `window.getComputedStyle(element)` over the native cascade (`bare_css::cascade`), CSSOM "resolved value" rules.
//!
//! How it works
//! - A computed declaration stores its element and nothing else. Every read builds the style again from the real document:
//!   the browser sheet (`UA_CSS`), then the author sheets in document order, then `compute`. So a held object always sees
//!   the current classes, `id`, `dir`, `style` attributes, `<style>` text, `<link>` elements and viewport. No snapshot is kept
//!   and no computed value is stored as JS data. The parsed `RuleSet` is cached while its inputs (the sheet texts, the layers and
//!   the viewport) are equal to the inputs of the last build. The last cascade of that `RuleSet` is cached too, while the document
//!   counters (`revision`, `text_revision`, length, user state revisions) are the same
//!   (see `cascade_for`).
//! - Author sheets: `<style>` text comes from the document. A `<link rel=stylesheet href>` has no text here: the embedder supplies it
//!   with `Browser::set_external_stylesheet(href, parts)`, keyed by the exact `href` attribute text (`@import` of an inline `<style>`:
//!   keyed by the exact url text). `parts` are the flattened sheets in cascade order, imports first (what `main.rs` `add_sheet` does).
//!   A sheet that is linked but not supplied makes every computed read `Unsupported`: a missing sheet is never read as "no rules".
//!   The exception is a driver that called `Browser::set_pending_sheets(true)` (the page loader does, once the sheets of the parsed
//!   document are in): then a sheet that is not supplied is "still loading", as in Chrome. It adds no rules, and the reads go on
//!   (Chrome: a script-inserted `<link>` is not in `styleSheets` and has no rules until it loads). A link keeps the sheet that it had
//!   until a new `href` is supplied (`Computed::bound`, set by `style_availability`). Still `Unsupported`: a link whose old sheet is
//!   gone, and a link whose `media` was off at the last `style_availability` (`Computed::off`: it may have just been turned on). A cached or preloaded URL is in the cache of the driver:
//!   it is supplied before the `<link>` asks. Supply an empty list for a sheet that failed to load, if the page should go on without it. `Browser::style_availability` tells which
//!   sheets are missing, so the loader knows what to fetch. A `<link>` with a `media` that does not match the viewport, an alternate
//!   sheet, a link with `disabled` and a link without `href` are not sources (`cascade::sources`).
//! - Not rendered: an element inside `display:none` gets its style on demand. `RuleSet::compute_for(doc, Some(el))` styles the elements
//!   from the root down to `el` inside a hidden subtree, in the same pass, so a hidden read costs the depth of `el`. Layout and the other
//!   readers do not ask, so they never see a style there. The content of a `<template>` reads as empty, as in Chrome (it is in another
//!   document there; here it is in the tree).
//! - Order of sheets: `<style>` and `<link>` in tree order, an `@import` of an inline sheet before its text. A later sheet beats an earlier one on a tie.
//! - Not a snapshot object: `getComputedStyle(el) !== getComputedStyle(el)`. The object has its own prototype (`CSSStyleDeclaration` is
//!   its parent, so `instanceof` works). It does not share the brand of the mutable inline declaration of `browser_style.rs`: every
//!   method and accessor has a computed version, and a method of the other brand is `TypeError: Illegal invocation`.
//! - Order of work for a method: brand, argument count, argument conversion (user code may run, nothing is borrowed), then the work.
//!
//! Supported (tested)
//! - Names: every longhand of `bare_css::values::Property::ALL` and every shorthand of `SHORTHANDS`, in camelCase and dashed form (and
//!   `cssFloat`), plus custom properties through `getPropertyValue`. `stroke-dasharray` and `stroke-dashoffset` are read as the SVG painter reads them (`computed_dash`). Anything else is not on the prototype and `getPropertyValue` gives `""`.
//! - Values are the engine's computed values as text: keywords, `<n>px`, `<n>%`, numbers, `rgb()`/`rgba()`. `getPropertyValue` of a
//!   shorthand is built from its longhands with the serializer of `browser_style_block.rs`.
//! - `length` and `item(i)`: the supported longhands in lexicographic order, followed by custom properties. A computed object of an element that is not
//!   connected is empty (CSSOM): `length` 0, `""` everywhere. Shorthands are not listed.
//! - `getPropertyPriority` is `""`. `parentRule` is `null`. `setProperty`, `removeProperty`, a `cssText` write and every named write
//!   throw `NoModificationAllowedError` after the arguments are converted.
//! - `direction` (`ltr`, `rtl`) is a native property: starts `ltr`, inherited, `inherit/initial/unset/var()` work. The HTML `dir` attribute
//!   is a rule of the browser sheet (`ua.css`), so a rule of the page or the `style` attribute beats it (`dir=auto` and `bdi` below).
//!
//! Gates (on purpose, none is silently faked; each is `Error::Unsupported`)
//! - Resolved values that are used values (CSSOM "resolved value") come from layout (`browser_used.rs`): `width` and `height` of a box,
//!   `auto` and percent `margin-*`, percent `padding-*`, the offsets of a positioned box, grid track lists, a numeric `line-height`
//!   (in px). The read runs the geometry layout, so `GeometryLimits` apply (`geometry-*`, never catchable). A value that needs no
//!   layout (a px length, an element that is not rendered, a non-atomic inline box) is the computed value and costs no layout. Gated:
//!   a percent padding or margin of a grid item, an auto margin of a grid item or of an item of a wrapping flex container, and a box whose containing block is an inline box.
//! - Page-level or per-read? A gate is never an empty string: that would fake a value that Chrome does not give. A script that reaches a
//!   gate gets a `NotSupportedError` and the page goes on (owner decision 2026-11-25, `docs/internal/design-unsupported-throws.md`).
//! - A light child of a shadow host that no slot takes has no style (it is not rendered; `RuleSet::compute_for` does not reach it).
//! - Values that the engine keeps only loosely: `align-*` and `justify-*` lose `safe`/`unsafe`, and `text-decoration` keeps only the line
//!   (the style, the color and the thickness are dropped, so `underline dotted` reads as `underline`). Those read as the text that the
//!   engine has, not a fake. A value with no text (an unresolved `var()`) and a shorthand that cannot be built from its longhands
//!   (`border` with different sides, `font`): gated.
//! - `direction` of an element whose `dir` chain reaches `dir=auto` or a `<bdi>` with no `ltr/rtl` before an explicit one: it depends on
//!   the text (not read). This is conservative: a rule of the page that sets `direction` in between does not lift it.
//! - `cssText` of a computed declaration. External sheets that are not supplied, unless the driver loads them later (see above).
//!
//! Caps (`ComputedLimits`, `Limit(Host(name))`, never catchable). All are checked before the work that they bound, because
//! `RuleSet::compute` cannot be interrupted: `computed-objects` (live objects), `computed-nodes` (document nodes at a read: the
//! engine makes one `u32` per node and up to one style (about 700 bytes) per different style, so this bounds its memory), `computed-sources`
//! (sheets, and bytes of `<style>` text, `href` and supplied parts that one read uses), `computed-rules` (selectors after the build:
//! the build is bounded by the bytes), `computed-work` (for the cascade of the whole document: nodes times rules, or if that is over `STYLED_FROM` the sum over the styled elements of the rules that their tree can meet: a loose upper
//! bound, the real work is far smaller because rules are indexed; see `styled_work`. For a chain read of one element: the length of its path times rules), `computed-external` and `computed-external-bytes` (stored external sheets). Steps are charged before the
//! build. A full compute charges one step per node before the work, then its tested candidates (`RuleSet::tested_candidates`). A restyle charges `STEPS_PER_RESTYLED_ELEMENT` for each element that it styles (`RuleSet::styled_elements`), and its tested candidates; a read that finds the last styles right charges 1. Names that the sheets add to the document table are bounded by the sheet bytes.
//!
//! Pseudo-elements (`getComputedStyle(el, '::before')`): `::before` and `::after` (and the old one-colon forms) read the style that their
//! rules give, with `content` (`RuleSet::style_pseudo`), also when they make no box. A pseudo-element with no rule, and the other ones,
//! read as one that no rule matches: the inherited properties (`bare_css::cascade::inherits`, and custom properties) are the element's,
//! every other property is initial (`display` is `inline`, `width` is `auto`), and `content` is `normal`. It throws nothing. Valid names:
//! `::before`, `::after`, `::first-line`, `::first-letter` (and the old one-colon forms), `::marker`, `::placeholder`, `::selection`,
//! `::backdrop`, `::file-selector-button`, `::-webkit-*`. Another string that starts with
//! `:` is an empty declaration (CSSOM). The values are read live. No layout runs for a pseudo-element.
//!
//! Not done: `document.styleSheets` does not exist (when it does, a pending sheet must not be in it, as in Chrome), no cache of `Styles` between reads (each read costs one pass over the document), no rule-based `getComputedStyle` of a
//! pseudo-element other than `::before` and `::after` (see above), `@import` inside a supplied part (the embedder flattens), `<style disabled>`.

use crate::eng::{Eng, Fault, Ops};
use crate::browser_sources::Roots;
use crate::browser::*;
use crate::browser_geom::illegal_s;
use crate::browser_scoped::*;
use crate::browser_style::{current, null_empty_s, required_s, to_u32_s};
use bare_js_api::{Args, Local, Type};
use crate::browser_style_block::{self as blk, Fail, Lim, custom};
use crate::browser_used::{Ctx, calc_of, calc_text, flow_text, grid_text};
use crate::browser_ui::chains;
use bare_css::cascade::{self, Change, ComputedStyle, Origin, RuleSet, Scopes, Source, StyleChain, Styles, UA_CSS, inherits};
use bare_css::rule_cache::{self, Part};
use bare_css::values::{Keyword, Length, Property, Value as Cv, all_longhands};
use bare_html::dom::{DAMAGE_STYLE, Mark, NodeData, NodeId};
use crate::js_limits::LimitKind;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::collections::HashMap;

/// The most layouts for the sizes of the containers. Each one settles at least one more level of containers in containers.
pub(crate) const CONTAINER_ROUNDS: usize = 8;

/// Bounds of the computed-style module (see the header). Each is checked before the thing grows.
#[derive(Clone, Copy, Debug)]
pub struct ComputedLimits {
    /// Live computed declarations. `computed-objects`.
    pub max_objects: usize,
    /// Document nodes at a read. `computed-nodes`.
    pub max_nodes: usize,
    /// Different sheets of one read (the `<style>`, `<link>` and parts), and supplied parts of one external sheet. `computed-sources`.
    /// A sheet that a cap drops is counted in `ComputedStats::dropped_sheets`.
    pub max_sources: usize,
    /// Sheets of one read with their repeats: the same text in many shadow trees counts once in `max_sources` and in the bytes, and each time here.
    pub max_occurrences: usize,
    /// Bytes of one read: `<style>` text, `href` text and the parts. Also the bytes of one supplied sheet. `computed-sources`.
    pub max_sheet_bytes: usize,
    /// Selectors of the built rule set. `computed-rules`.
    pub max_rules: usize,
    /// Nodes times (selectors + 1), or the sum over the styled elements of (selectors of the document and of its tree) when the first is over, for the cascade of the whole
    /// document. The elements of the path from the root times (selectors + 1), for a chain read of one element. `computed-work`.
    pub max_work: u64,
    /// Supplied external sheets. `computed-external`.
    pub max_external: usize,
    /// Bytes of all supplied external sheets (the keys count too). `computed-external-bytes`.
    pub max_external_bytes: usize,
}

impl Default for ComputedLimits {
    fn default() -> Self {
        ComputedLimits {
            max_objects: 1 << 16,
            max_nodes: 1 << 17,
            max_sources: 1024,
            max_occurrences: 1 << 16,
            max_sheet_bytes: 32 << 20,
            max_rules: 1 << 18,
            max_work: 1 << 30,
            max_external: 256,
            max_external_bytes: 64 << 20,
        }
    }
}

/// One flattened piece of a supplied sheet, in cascade order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPart {
    /// Shared: each plan of the sheets holds the text and does not copy it.
    pub text: Rc<String>,
    /// `Some("x")` or `Some("x.y")` when the piece was imported into a layer, `Some("")` for an unnamed layer, else `None`.
    pub layer: Option<String>,
}

/// Can `getComputedStyle` read now?
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleAvailability {
    Ready,
    /// These `href` texts are linked (or imported) by the document and not supplied. At most 16 are listed.
    MissingExternal { hrefs: Vec<String>, more: bool },
}

/// Counters for tests and the load tool.
#[derive(Clone, Copy, Debug, Default)]
pub struct ComputedStats {
    pub objects: usize,
    pub external_sheets: usize,
    pub external_bytes: usize,
    /// Rule sets built (parse of all sheets).
    pub builds: u64,
    /// Cascade passes over the document.
    pub computes: u64,
    /// Reads that restyled only the elements that the changes reach (`RuleSet::restyle`), and hidden reads that styled only the
    /// way down to the element (`RuleSet::style_hidden`). They are not in `computes`.
    pub restyles: u64,
    /// Reads that styled only the elements from the root down to the one asked about (`RuleSet::style_chain`). They are not in `computes`.
    pub chains: u64,
    /// Sheets that the last plan dropped because of `max_sources`, `max_sheet_bytes` or `max_occurrences`.
    pub dropped_sheets: u64,
}

/// The key of `Built::last`.
type LastKey = (u64, u64, usize, [u64; 3], Option<NodeId>);

pub(crate) struct Built {
    vp: (f32, f32),
    pub(crate) key: Vec<PlanPart>,
    /// How many parts of `key` each sheet is (`sheet_pieces`). Empty: `key` is not cut.
    pieces: Vec<u32>,
    // Boxed on purpose: the field is one pointer wide, and most documents have none.
    #[allow(clippy::box_collection)]
    inputs: Option<Box<HashMap<usize, bare_css::cascade::InputSheet>>>,
    /// The rules are shared with other documents when `shared` (`bare_css::rule_cache`): they do not change.
    pub(crate) rules: Rc<RuleSet>,
    /// Did the rules come from the rule cache, or go into it? A document with retained inline inputs (`set_inline_inputs`) needs rules of its own.
    shared: bool,
    /// The last cascade of these rules, and its key: `revision`, `text_revision`, length and user state revisions of the
    /// document, and `want`. The flag tells that it keeps what `restyle_frame` needs (`RuleSet::compute_kept`).
    /// Two places: `[0]` for no `want`, `[1]` for a `want`. A read of a hidden element asks for both (`snapshot`), and one
    /// place made each such read throw away the other cascade: a poll of a hidden element did two full cascades for each read.
    pub(crate) last: [Option<(LastKey, bool, Rc<Styles>)>; 2],
    /// The styles of the elements that `getComputedStyle` asked about, and of their ancestors, at the revision of the key (`snapshot`). They are made
    /// only while no cascade of the whole document is kept in `last[0]`, and they are not read again by anything else.
    chain: Option<(LastKey, StyleChain)>,
    /// Do the rules set a `transition-*` or `animation-*` property, or have `@keyframes`? A read of the whole document starts them (`motion_seen`): a chain read does not.
    motion: Cell<Option<bool>>,
    /// `Some` when `last[0]` is the cascade of the reads: the document logs its changes for it (`DAMAGE_STYLE`), and the next read
    /// restyles only what they reach. The user state chains (`chains`) of that cascade.
    pub(crate) read: Option<[Vec<NodeId>; 3]>,
    /// The style rules that use what the engine does not model (`content-visibility`, `display: contents`). `None`: such a value is
    /// where these rules cannot show it (a shadow tree sheet, a nested rule), so it may apply to any element. Read by `checkVisibility` only.
    pub(crate) odd: OnceCell<Option<Vec<crate::browser_element::OddRule>>>,
    /// The inputs of the plan that `key` came from (`revision`, `text_revision`, length, `sheet_gen`). Equal inputs give the same plan, so the
    /// read skips the walk over the sources, the copy of the sheet text and the comparison with `key`.
    stamp: (u64, u64, usize, u64),
    /// The sheet elements and their state (`sheet_nodes`, `sheet_revision`, `sheet_gen`) that `key` came from. A change of the page elsewhere makes
    /// the same plan. `None`: the plan needs more than these.
    sheets: Option<(Rc<[bare_html::dom::SheetNode]>, u64, u64)>,
    /// The face set (`web::generation`, `web::version`) that the cascades read for `ex` and `ch`.
    fonts: (u32, u32),
    /// The sheets that came or went since `last[0]` (`RuleSet::edit`): the next read restyles what their rules match.
    edits: Vec<u32>,
    /// The shadow trees that got other sheets since `last[0]`: the next read restyles their hosts and all that is inside.
    trees: Vec<NodeId>,
    /// `fonts` changed since `last[0]`.
    refont: bool,
}

#[derive(Default)]
pub(crate) struct Computed<E: Eng> {
    lim: Cell<ComputedLimits>,
    objs: RefCell<IdMap<<E as Eng>::Obj, NodeId>>,
    /// The declarations that are not of the element itself: `PSEUDO` (a pseudo-element) or `EMPTY` (a colon string that is no pseudo-element).
    pub(crate) kinds: RefCell<IdMap<<E as Eng>::Obj, u8>>,
    pub(crate) proto: OnceCell<<E as Eng>::Obj>,
    fixed: RefCell<Vec<<E as Eng>::Obj>>,
    /// The answer that `fill` made for the indexed read that asked for it: the object, the index, the number of names, and the name there.
    /// The read takes it at once, so a later read asks again: the names can change with each change of the page.
    asked: RefCell<Option<(<E as Eng>::Obj, usize, usize, Option<<E as Eng>::Str>)>>,
    pub(crate) ext: RefCell<HashMap<String, Vec<SheetPart>>>,
    ext_bytes: Cell<usize>,
    /// The driver loads a sheet that a script adds after the task (`Browser::set_pending_sheets`): until then the sheet adds no rules.
    pending_ok: Cell<bool>,
    /// A `<link>` to the `href` of the sheet it had at the last `style_availability`. It keeps those rules until the new sheet is supplied.
    bound: RefCell<HashMap<NodeId, String>>,
    /// The `<link>` elements that a `media` turned off at the last `style_availability`. Turned on, such a link may have had its sheet in Chrome.
    off: RefCell<std::collections::HashSet<NodeId>>,
    /// Moves when a supplied sheet is set or removed. `ResizeObserver` reads it to know that styles may have changed.
    pub(crate) sheet_gen: Cell<u64>,
    /// `CSS.registerProperty`: the name and the `@property` text of each call. They make a last sheet part (`plan`).
    pub(crate) registered: RefCell<Vec<(String, String)>>,
    pub(crate) cache: RefCell<Option<Built>>,
    /// The last answer of `styled_work`, and its key (`layout_revision`, length, builds of the rules).
    work: Cell<Option<((u64, usize, u64), u64)>>,
    builds: Cell<u64>,
    computes: Cell<u64>,
    restyles: Cell<u64>,
    /// Did a script or an agent read the styles of the whole document? Then the cascade of the reads (`Built::last`) is worth keeping beside the
    /// one that a window frame updates. A page that only draws keeps one.
    reads: Cell<bool>,
    chains: Cell<u64>,
    dropped: Cell<u64>,
}

const MISSING: &str = "computed style needs an external stylesheet that the embedder has not supplied (Browser::style_availability lists them)";
/// Is `e` the gate for a linked sheet that the embedder has not supplied (yet)?
pub(crate) fn is_missing_sheet<E: Eng>(e: &Fault<E>) -> bool {
    matches!(e, Fault::Unsupported(w) if *w == MISSING)
}
/// The kind of a computed declaration that is not of the element: a pseudo-element, or an empty declaration (CSSOM: a string that starts
/// with a colon and is no pseudo-element).
/// Above this bound (nodes x (rules + 1)) the work cap counts styled elements. This costs one tree walk.
const STYLED_FROM: u64 = 1 << 20;
/// Steps for each element that a restyle styles, over its candidate rules (one step each). Measured on 2026-11-13: a step is about 200 instructions, and a
/// restyle costs 6,500 to 7,200 instructions for each element with 8 candidates (`rest_13`, `compm_22000`), so about 33 to 36 steps for each element,
/// candidates included. See `docs/internal/decisions.md`.
const STEPS_PER_RESTYLED_ELEMENT: u64 = 32;
const PSEUDO: u8 = 1;
const EMPTY: u8 = 2;
/// `::before` and `::after`: `GENERATED + selector::BEFORE` or `AFTER`. They read the style of their rules (`RuleSet::style_pseudo`).
const GENERATED: u8 = 3;

/// Is `s` (`pseudoElt`, starts with `:`) a pseudo-element selector? One colon is for the four old names only.
fn pseudo_kind(s: &str) -> u8 {
    let l = s.to_ascii_lowercase();
    let (name, double) = match l.strip_prefix("::") {
        Some(n) => (n, true),
        None => (&l[1..], false),
    };
    let old = matches!(name, "before" | "after" | "first-line" | "first-letter");
    let new = matches!(name, "marker" | "placeholder" | "selection" | "backdrop" | "file-selector-button")
        || name.strip_prefix("-webkit-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    match name {
        _ if (old || double) && bare_css::selector::PARTS.contains(&name) => GENERATED + bare_css::selector::PARTS.iter().position(|p| *p == name).unwrap_or(0) as u8,
        _ if old || (double && new) => PSEUDO,
        _ => EMPTY,
    }
}
const NO_STYLE: &str = "an element that the style walk does not reach has no computed style in the engine (a light child of a shadow host that no slot takes)";
const AUTO_DIR: &str = "direction depends on dir=auto or bdi (the text decides it)";
const CSS_TEXT: &str = "computed cssText (CSSOM and browsers differ; not faked)";
const NO_TEXT: &str = "this computed value has no text (an unresolved value)";
const NO_SHORT: &str = "this shorthand has no single computed text (sides differ, or it needs more than the engine keeps)";

/// A sheet of a plan: its tree, its layer and its text. Equal texts share one allocation.
pub(crate) type PlanPart = (NodeId, Option<String>, Rc<String>);

struct Plan {
    /// The tree of the sheet (the document node, or a shadow root), its layer and its text.
    parts: Vec<PlanPart>,
    /// The texts of `parts`, by `cascade::text_key`: the same text is one allocation, and counts once in the caps of the bytes and of the sheets.
    texts: HashMap<u64, Vec<Rc<String>>>,
    distinct: usize,
    dropped: u64,
    /// Does the page have shadow trees: then equal texts are found and shared.
    share: bool,
    // Boxed on purpose: the field is one pointer wide, and most documents have none.
    #[allow(clippy::box_collection)]
    inputs: Option<Box<HashMap<usize, bare_css::cascade::InputSheet>>>,
    bytes: usize,
    missing: Vec<String>,
    more: bool,
    /// A missing sheet that a read must not take as "no rules" (see the header).
    strict: bool,
}

#[cfg(test)]
thread_local! {
    /// How many times the sheets were the same though the page changed.
    pub(crate) static SAME_SHEETS: Cell<u32> = const { Cell::new(0) };
    /// Tests: build a private tree for each scope, and all of them at each change, to compare with the shared build.
    pub(crate) static NO_SHARING: Cell<bool> = const { Cell::new(false) };
}

/// The rules of the sheets of `plan`, and of the browser.
fn build_rules(doc: &mut bare_html::dom::Document, vp: (f32, f32), plan: &Plan) -> RuleSet {
    let (mut rules, root) = (RuleSet::new(vp), doc.root());
    rules.add(doc, UA_CSS, Origin::UserAgent);
    // Without retained CSSOM inputs, a tree is read as a whole, and trees with equal lists share it. Else each tree has rules of its own.
    let whole = plan.inputs.is_none();
    #[cfg(test)]
    let whole = whole && !NO_SHARING.get();
    for (index, (scope, layer, text)) in plan.parts.iter().enumerate() {
        if let Some(inputs) = plan.inputs.as_ref().and_then(|all| all.get(&index)) {
            rules.add_inputs(doc, text, Origin::Author, layer.as_deref(), *scope, inputs);
        } else if *scope == root {
            rules.add_in_layer(doc, text, Origin::Author, layer.as_deref());
        } else if !whole {
            rules.add_scoped(doc, text, Origin::Author, layer.as_deref(), *scope);
        }
    }
    if whole {
        add_trees(doc, &mut rules, &tree_lists(&plan.parts, root), &HashMap::new());
    }
    rules
}

/// The sheets of a shadow tree: the layer and the text of each.
type TreeSheets<'a> = Vec<(Option<&'a str>, &'a Rc<String>)>;

/// The shadow trees of a plan in their order, each with its sheets.
fn tree_lists(parts: &[PlanPart], root: NodeId) -> Vec<(NodeId, TreeSheets<'_>)> {
    let (mut lists, mut at) = (Vec::<(NodeId, TreeSheets<'_>)>::new(), HashMap::new());
    for (scope, layer, text) in parts.iter().filter(|p| p.0 != root) {
        let i = *at.entry(*scope).or_insert_with(|| {
            lists.push((*scope, Vec::new()));
            lists.len() - 1
        });
        lists[i].1.push((layer.as_deref(), text));
    }
    lists
}

/// Add the trees of `lists` whose sheets are not the ones of `had`, which `rules` has. Equal texts of both are the same allocation. Gives the trees that it added.
fn add_trees(doc: &mut bare_html::dom::Document, rules: &mut RuleSet, lists: &[(NodeId, TreeSheets<'_>)], had: &HashMap<NodeId, TreeSheets<'_>>) -> Vec<NodeId> {
    fn key<'a>(list: &TreeSheets<'a>) -> Vec<(Option<&'a str>, *const String)> {
        list.iter().map(|(layer, text)| (*layer, Rc::as_ptr(text))).collect()
    }
    let stays = |(scope, list): &(NodeId, TreeSheets<'_>)| had.get(scope).is_some_and(|h| key(h) == key(list));
    let mut seen: HashMap<_, NodeId> = if had.is_empty() { HashMap::new() } else { lists.iter().filter(|l| stays(l)).map(|(scope, list)| (key(list), *scope)).collect() };
    let mut added = Vec::new();
    for (scope, list) in lists.iter().filter(|l| !stays(l)) {
        added.push(*scope);
        match seen.entry(key(list)) {
            std::collections::hash_map::Entry::Occupied(e) => rules.share_scope(*scope, *e.get()),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(*scope);
                rules.add_tree(doc, *scope, &list.iter().map(|(layer, text)| (*layer, text.as_str())).collect::<Vec<_>>());
            }
        }
    }
    if !lists.is_empty() {
        rules.arrange();
    }
    added
}

/// Give the texts of `parts` that `old` has too the allocation that `old` uses: then equal texts of the two lists have one address.
fn share_texts(old: &[PlanPart], parts: &mut [PlanPart]) {
    let mut texts: HashMap<u64, Vec<&Rc<String>>> = HashMap::new();
    for (.., text) in old {
        let same = texts.entry(cascade::text_key(text)).or_default();
        if !same.iter().any(|t| Rc::ptr_eq(t, text)) {
            same.push(text);
        }
    }
    let mut now: HashMap<*const String, Rc<String>> = HashMap::new();
    for (.., text) in parts {
        let was = now.entry(Rc::as_ptr(text)).or_insert_with(|| texts.get(&cascade::text_key(text)).and_then(|all| all.iter().find(|t| **t == text)).map_or_else(|| text.clone(), |t| Rc::clone(t)));
        *text = was.clone();
    }
}

/// The rules of `old` changed into the ones of `parts`: only the sheets that came, went or changed cost work. The ones of the document go in `edits`, and the shadow
/// trees with other sheets in `trees`. `None`: build the rules again.
fn update_rules(doc: &mut bare_html::dom::Document, old: Built, parts: &[PlanPart], edits: &mut Vec<u32>, trees: &mut Vec<NodeId>) -> Option<RuleSet> {
    let root = doc.root();
    fn of_page(all: &[PlanPart], root: NodeId) -> Vec<&PlanPart> {
        all.iter().filter(|p| p.0 == root).collect()
    }
    let (was, now) = (of_page(&old.key, root), of_page(parts, root));
    let start = was.iter().zip(&now).take_while(|(a, b)| a == b).count();
    let mut end = 0;
    if start < was.len() {
        end = was[start..].iter().rev().zip(now[start..].iter().rev()).take_while(|(a, b)| a == b).count();
        // Sheets that came, went or changed in the middle: put them in their place.
        if old.rules.has_inputs() || old.rules.sheets().0 != was.len() + 1 || now[start..now.len() - end].iter().any(|p| p.1.is_some()) {
            return None;
        }
    }
    let mut rules = rule_cache::unshare(old.rules)?;
    let had: HashMap<_, _> = tree_lists(&old.key, root).into_iter().collect();
    let lists = tree_lists(parts, root);
    let have: HashMap<_, _> = lists.iter().map(|(scope, list)| (*scope, list)).collect();
    for (scope, list) in &had {
        if have.get(scope).is_none_or(|l| *l != list) {
            trees.push(*scope);
            if !rules.drop_tree(*scope) {
                return None;
            }
        }
    }
    if start == was.len() {
        // Sheets only added at the end (a script appends a `<link>` or `<style>`): adding in order gives the same rules as a new build.
        for (_, layer, text) in &now[start..] {
            rules.add_in_layer(doc, text, Origin::Author, layer.as_deref());
            edits.push(rules.sheets().1);
        }
    } else {
        let texts: Vec<&str> = now[start..now.len() - end].iter().map(|p| p.2.as_str()).collect();
        rules = rules.edit(doc, start..was.len() - end, &texts, edits)?;
    }
    if !had.is_empty() || !lists.is_empty() {
        trees.extend(add_trees(doc, &mut rules, &lists, &had));
        if rules.tree_registers() {
            return None;
        }
    }
    Some(rules)
}

/// A layer of an imported piece: `outer` is the layer of the `@import`, `inner` the layer the piece had (as `main.rs` joins them).
pub(crate) fn join_layer(outer: Option<&str>, inner: Option<&str>) -> Option<String> {
    match (outer, inner) {
        (Some(o), Some(n)) if !n.is_empty() => Some(format!("{o}.{n}")),
        (o, None | Some("")) if o.is_some() => o.map(str::to_string),
        (_, n) => n.map(str::to_string),
    }
}

/// The styles of the document at one read, and the style of the element asked about.
pub(crate) struct Snap {
    pub(crate) styles: Rc<Styles>,
    pub(crate) style: ComputedStyle,
    /// The element is not rendered: it, or an ancestor, is `display:none`. Its resolved values are the computed ones.
    pub(crate) hidden: bool,
    /// Only the element and its ancestors have a style in `styles` (`Styles::partial`): layout cannot run on them.
    pub(crate) partial: bool,
}

const NO_MOVE: &str = "a computed transform move that is not in pixels or a percent";

/// A number as Chrome prints it: 6 significant digits, no trailing zeros, no `-0`.
pub(crate) fn num(n: f32) -> String {
    let v = n as f64;
    if v == 0.0 {
        return "0".into();
    }
    // Most sizes are whole: all digits of 6 or less are written.
    if v.abs() < 1e6 && v.fract() == 0.0 {
        return (v as i32).to_string();
    }
    // The exponent after rounding to 6 digits (`log10` would link libm, and cost startup).
    let exp: i32 = format!("{v:.5e}").rsplit_once('e').and_then(|(_, e)| e.parse().ok()).unwrap_or(0);
    let s = format!("{v:.*}", (5 - exp).clamp(0, 30) as usize);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s }
}

impl Snap {
    /// The computed text of a longhand, or the reason that there is none. `used` is the layout for the values that CSSOM
    /// resolves to the used value (`browser_used.rs`).
    pub(crate) fn text(&self, p: Property, used: Option<&Ctx>) -> Result<String, &'static str> {
        if let Some(t) = used.map(|c| c.text(self, p)).transpose()?.flatten() {
            return Ok(t);
        }
        let v = self.style.value(p);
        // A relative box with an `auto` offset moves by the opposite offset, backwards. The layout gives it when that offset is a percent.
        if !self.hidden && v == Cv::Keyword(Keyword::Auto) && self.style.get(Property::Position) == Cv::Keyword(Keyword::Relative) {
            let opposite = match p {
                Property::Top => Some(Property::Bottom),
                Property::Bottom => Some(Property::Top),
                Property::Left => Some(Property::Right),
                Property::Right => Some(Property::Left),
                _ => None,
            };
            if let Some(o) = opposite {
                return Ok(match self.style.get(o) {
                    Cv::Length(Length::Px(x)) => format!("{}px", num(-x)),
                    _ => "0px".to_string(),
                });
            }
        }
        let current = self.style.color(Property::TextColor);
        Ok(match v {
            // The two parts of `white-space` are not kept on their own.
            _ if p == Property::TextWrapMode => match self.style.get(Property::WhiteSpace) {
                Cv::Keyword(Keyword::Nowrap | Keyword::Pre) => "nowrap",
                _ => "wrap",
            }.to_string(),
            _ if p == Property::WhiteSpaceCollapse => match self.style.get(Property::WhiteSpace) {
                Cv::Keyword(Keyword::Pre | Keyword::PreWrap) => "preserve",
                Cv::Keyword(Keyword::PreLine) => "preserve-breaks",
                Cv::Keyword(Keyword::BreakSpaces) => "break-spaces",
                _ => "collapse",
            }.to_string(),
            Cv::Initial => match bare_css::rare::initial_text(p) {
                Some("rgb(0, 0, 0)") | None => return Err(NO_TEXT),
                Some(t) => t.to_string(),
            },
            Cv::Keyword(Keyword::CurrentColor) => color_text(current),
            // Chrome gives `normal` for `letter-spacing` and `0px` for `word-spacing`.
            Cv::Keyword(Keyword::Normal) if p == Property::WordSpacing => "0px".to_string(),
            Cv::Keyword(Keyword::None) if bare_css::motion::is_motion(p) => bare_css::motion::initial_text(p).to_string(),
            Cv::Grid(i) if bare_css::motion::is_motion(p) => match self.styles.grid(i) {
                bare_css::grid::Grid::Motion(m) => bare_css::motion::text(p, m),
                _ => return Err(NO_TEXT),
            },
            Cv::Keyword(Keyword::Center) if p == Property::TransformOrigin => "50% 50%".to_string(),
            Cv::Keyword(k) => k.name().to_string(),
            // A number `line-height` is times the font size of the element, in pixels.
            Cv::Number(n) if p == Property::LineHeight => format!("{}px", num(n * self.style.px(Property::FontSize))),
            Cv::Number(_) if p == Property::FontFamily => bare_css::families::text(v).ok_or(NO_TEXT)?,
            Cv::Number(_) if let Some(t) = bare_css::rare::font_list(p, v) => t.to_string(),
            Cv::Number(n) if p == Property::GridAutoFlow => flow_text(n).to_string(),
            Cv::Number(n) if matches!(p, Property::BackgroundImage | Property::MaskImage) => bare_css::urls::get(n as u32).map_or("none".to_string(), |u| format!("url(\"{u}\")")),
            // A negative ratio is `auto` with a ratio (see `values.rs`).
            Cv::Number(n) if p == Property::AspectRatio => format!("{}{} / 1", if n < 0.0 { "auto " } else { "" }, num(n.abs())),
            Cv::Number(n) => num(n),
            Cv::Length(Length::Px(x)) if p == Property::BackdropFilter => format!("blur({}px)", num(x)),
            Cv::Length(Length::Px(x)) => format!("{}px", num(x)),
            Cv::Length(Length::Percent(x)) => format!("{}%", num(x)),
            Cv::Length(Length::Calc(i)) if p.is_picture() => calc_of(bare_css::cascade::picture_calc(i)),
            Cv::Length(Length::Calc(i)) => calc_text(&self.styles, i),
            Cv::Grid(i) if let bare_css::grid::Grid::Rare(r) = self.styles.grid(i) => bare_css::rare::text(&r.0, Some(current), &|g| gradient_text(g, current)),
            Cv::Grid(i) if p == Property::BoxShadow => match self.styles.grid(i) {
                bare_css::grid::Grid::Shadows(list) => shadows_text(list, self.style.color(Property::TextColor)),
                _ => return Err(NO_TEXT),
            },
            Cv::Grid(i) if matches!(p, Property::BackgroundImage | Property::MaskImage) => match self.styles.grid(i) {
                bare_css::grid::Grid::Gradient(g) => gradient_text(g, self.style.color(Property::TextColor)),
                _ => return Err(NO_TEXT),
            },
            Cv::Grid(i) => grid_text(&self.styles, self.styles.grid(i)),
            Cv::Color(c) => color_text(c),
            _ => return Err(NO_TEXT),
        })
    }
}

fn color_text(c: bare_css::color::Color) -> String {
    let c = bare_css::wide::plain(c);
    if c.a == 255 { format!("rgb({}, {}, {})", c.r, c.g, c.b) } else { format!("rgba({}, {}, {}, {})", c.r, c.g, c.b, num((c.a as f32 / 255.0 * 1000.0).round() / 1000.0)) }
}

/// `in oklch longer hue`.
fn mix_text((space, hue): bare_css::gradient::Mix) -> String {
    let name = bare_css::modern_color::name(space);
    match hue as u8 {
        0 => format!("in {name}"),
        i => format!("in {name} {} hue", ["", "longer", "increasing", "decreasing"][usize::from(i)]),
    }
}

/// The computed text of a gradient: the shape when it is not the default one, then the stops. A stop with two places is two stops.
fn gradient_text(g: &bare_css::gradient::Gradient, current: bare_css::color::Color) -> String {
    use bare_css::gradient::{Form, Size};
    let len = |l: &bare_css::calc::Linear| match (l.px(), l.pct()) {
        (px, 0.0) => format!("{}px", num(px)),
        (0.0, pct) => format!("{}%", num(pct)),
        (px, pct) => format!("calc({}% {} {}px)", num(pct), if px < 0.0 { '-' } else { '+' }, num(px.abs())),
    };
    // A place of 0 is `left` or `top`, which Chrome writes as `0%`.
    let place = |l: &bare_css::calc::Linear| if (l.px(), l.pct()) == (0.0, 0.0) { "0%".to_string() } else { len(l) };
    let at = |at: &[bare_css::calc::Linear; 2]| (at.map(|l| l.pct()) != [50.0, 50.0] || at.iter().any(|l| l.px() != 0.0)).then(|| format!("at {} {}", place(&at[0]), place(&at[1])));
    let (name, head) = match g.form {
        Form::Linear(a) => ("linear", (a != 180.0).then(|| format!("{}deg", num(a)))),
        Form::Corner { right, bottom } => ("linear", Some(format!("to {} {}", if right { "right" } else { "left" }, if bottom { "bottom" } else { "top" }))),
        Form::Radial { circle, size, at: center } => {
            let word = match size {
                Size::ClosestSide => Some("closest-side".to_string()),
                Size::ClosestCorner => Some("closest-corner".to_string()),
                Size::FarthestSide => Some("farthest-side".to_string()),
                Size::FarthestCorner => None,
                Size::Circle(r) => Some(len(&r)),
                Size::Ellipse(x, y) => Some(format!("{} {}", len(&x), len(&y))),
            };
            let shape = (circle && !matches!(size, Size::Circle(_))).then(|| "circle".to_string());
            let parts: Vec<String> = [shape, word, at(&center)].into_iter().flatten().collect();
            ("radial", (!parts.is_empty()).then(|| parts.join(" ")))
        }
        Form::Conic { from, at: center } => {
            let parts: Vec<String> = [(from != 0.0).then(|| format!("from {}deg", num(from))), at(&center)].into_iter().flatten().collect();
            ("conic", (!parts.is_empty()).then(|| parts.join(" ")))
        }
    };
    let conic = matches!(g.form, Form::Conic { .. });
    let stops = g.stops.iter().map(|s| {
        let place = s.at.map(|l| if conic { format!("{}deg", num(l.pct() * 3.6)) } else { len(&l) });
        if s.hint {
            return place.unwrap_or_default();
        }
        let c = s.color.unwrap_or(current);
        let color = color_text(c);
        place.map_or(color.clone(), |p| format!("{color} {p}"))
    });
    let head = match g.mix {
        Some(mix) => Some(head.into_iter().chain([mix_text(mix)]).collect::<Vec<_>>().join(" ")),
        None => head,
    };
    let body: Vec<String> = head.into_iter().chain(stops).collect();
    format!("{}{name}-gradient({})", if g.repeating { "repeating-" } else { "" }, body.join(", "))
}

/// The computed text of `box-shadow`, as Chrome writes it: the color first (`current` for `currentcolor`), the four lengths, then `inset`.
fn shadows_text(list: &[bare_css::grid::Shadow], current: bare_css::color::Color) -> String {
    let len = |l| match l {
        Length::Px(x) => format!("{}px", num(x)),
        _ => "0px".to_string(),
    };
    let text = |s: &bare_css::grid::Shadow| {
        let c = s.color.unwrap_or(current);
        let color = color_text(c);
        format!("{color} {} {} {} {}{}", len(s.x), len(s.y), len(s.blur), len(s.spread), if s.inset { " inset" } else { "" })
    };
    list.iter().map(text).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
impl<E: Eng> Dom<E> {
    /// Forget the cascade and the layout of the reads: the next read makes both from nothing. For a test that compares a kept layout with a new one.
    pub(crate) fn forget_reads(&self) {
        self.geometry.shared.borrow_mut().take();
        if let Some(b) = self.computed.cache.borrow_mut().as_mut() {
            b.last = [None, None];
            b.chain = None;
            b.read = None;
        }
    }
}

impl<E: Eng> Dom<E> {
    pub(crate) fn gate(what: &'static str) -> Fault<E> {
        Fault::Unsupported(what)
    }

    /// The sheets of one read, in cascade order, and the supplied external ones that are missing.
    /// With `record`, each `<link>` is bound to the sheet that it has now (`Computed::bound`).
    fn plan(&self, doc: &mut bare_html::dom::Document, vp: (f32, f32), record: bool) -> R<E, Plan> {
        let l = self.computed.lim.get();
        let (sources, cut) = cascade::sources_capped(doc, vp, (l.max_sources, l.max_sheet_bytes, l.max_occurrences), doc.has_shadow_roots());
        let ext = self.computed.ext.borrow();
        let mut p = Plan { parts: Vec::new(), texts: HashMap::new(), distinct: 0, dropped: cut as u64, share: doc.has_shadow_roots(), inputs: None, bytes: 0, missing: Vec::new(), more: false, strict: false };
        let (pending_ok, bound) = (self.computed.pending_ok.get(), self.computed.bound.borrow());
        // With `record`: the links of this plan, and the bindings that change.
        let (mut seen, mut changes) = (Vec::new(), Vec::new());
        fn add<E: Eng>(d: &Dom<E>, p: &mut Plan, scope: NodeId, layer: Option<String>, text: Rc<String>) -> R<E, ()> {
            let l = d.computed.lim.get();
            // Only a page with shadow trees repeats texts: the other pages pay for no key.
            let h = if p.share { cascade::text_key(&text) } else { 0 };
            let text = match p.share.then(|| p.texts.get(&h)).flatten().and_then(|v| v.iter().find(|t| **t == text)) {
                Some(t) => t.clone(),
                None if text.len() > l.max_sheet_bytes.saturating_sub(p.bytes) || p.distinct >= l.max_sources => {
                    p.dropped += 1;
                    return Ok(());
                }
                None => {
                    p.bytes += text.len();
                    p.distinct += 1;
                    if p.share {
                        p.texts.entry(h).or_default().push(text.clone());
                    }
                    text
                }
            };
            if p.parts.len() >= l.max_occurrences {
                p.dropped += 1;
                return Ok(());
            }
            p.parts.push((scope, layer, text));
            Ok(())
        }
        fn miss(p: &mut Plan, href: &str) {
            if p.missing.iter().any(|m| m == href) {
                return;
            }
            if p.missing.len() < 16 { p.missing.push(href.to_string()) } else { p.more = true }
        }
        let (shadows, root) = (doc.has_shadow_roots(), doc.root());
        for (s, el) in sources {
            let scope = if shadows { doc.tree_root(el) } else { root };
            match s {
                Source::Inline(text) => {
                    // A sheet that CSSOM edited is the text in use, not the element text.
                    let text = crate::browser_cssom::owned_text(self, doc, el).unwrap_or(text);
                    if text.contains("@import") {
                        for imp in cascade::imports(doc, &text, vp) {
                            match ext.get(&imp.href) {
                                Some(parts) => {
                                    for part in parts {
                                        add(self, &mut p, scope, join_layer(imp.layer.as_deref(), part.layer.as_deref()), part.text.clone())?;
                                    }
                                }
                                None => {
                                    miss(&mut p, &imp.href);
                                    p.strict |= !pending_ok;
                                }
                            }
                        }
                    }
                    let (before, text) = (p.parts.len(), Rc::new(text));
                    add(self, &mut p, scope, None, text.clone())?;
                    if p.parts.len() > before
                        && let Some(inputs) = crate::browser_cssom::sheet_inputs(self, doc, el, &text)
                    {
                        let bytes = inputs.iter().flatten().flatten().map(|d| d.name.len() + d.value.len()).sum::<usize>();
                        if bytes > l.max_sheet_bytes.saturating_sub(p.bytes) { return Err(self.lim("computed-sources")); }
                        p.bytes += bytes;
                        p.inputs.get_or_insert_with(Default::default).insert(before, inputs);
                    }
                }
                Source::Link(href) if href.trim().is_empty() => {}
                Source::Link(href) => match ext.get(&href) {
                    Some(parts) => {
                        for part in parts {
                            add(self, &mut p, scope, part.layer.clone(), part.text.clone())?;
                        }
                        if record {
                            seen.push(el);
                            if bound.get(&el) != Some(&href) {
                                changes.push((el, href));
                            }
                        }
                    }
                    None => {
                        miss(&mut p, &href);
                        // Chrome: the link keeps the sheet that it had until the new one has loaded. Else it has none.
                        let old = bound.get(&el);
                        match old.and_then(|k| ext.get(k)) {
                            Some(parts) => {
                                for part in parts {
                                    add(self, &mut p, scope, part.layer.clone(), part.text.clone())?;
                                }
                            }
                            // The link had a sheet that is gone, or its `media` was off at the last pass (Chrome loaded it before).
                            // A new link with a `media` text is still loading.
                            None => p.strict |= old.is_some() || self.computed.off.borrow().contains(&el),
                        }
                        p.strict |= !pending_ok;
                        if record && old.is_some() {
                            seen.push(el);
                        }
                    }
                },
            }
        }
        // Constructed sheets come after the `<style>` and `<link>` sources of their tree.
        let mut adopted = Vec::new();
        crate::browser_cssom::adopted(self, &mut adopted);
        for (scope, text) in adopted {
            add(self, &mut p, scope, None, Rc::new(text))?;
        }
        let registered: String = self.computed.registered.borrow().iter().map(|r| r.1.as_str()).collect();
        if !registered.is_empty() {
            add(self, &mut p, doc.root(), None, Rc::new(registered))?;
        }
        drop(bound);
        self.computed.dropped.set(p.dropped);
        if record {
            let media = doc.find_atom("media");
            *self.computed.off.borrow_mut() = doc.sheet_nodes().iter().map(|s| s.node)
                .filter(|&el| doc.is_html(el, "link") && media.and_then(|m| doc.attr(el, m)).is_some_and(|m| !bare_css::at_rules::media_matches(m, vp)))
                .collect();
            let mut bound = self.computed.bound.borrow_mut();
            bound.extend(changes);
            // A link that is not a source any more loses its binding. Rare: only when there are more bindings than links.
            if bound.len() > seen.len() {
                let keep: std::collections::HashSet<NodeId> = seen.into_iter().collect();
                bound.retain(|n, _| keep.contains(n));
            }
        }
        Ok(p)
    }

    /// Is `el` in the document tree? `false`: it is not connected (a detached tree, or a shadow tree that is not attached). A shadow tree of a connected host is connected.
    pub(crate) fn in_document(&self, it: &mut E::Vm, el: NodeId) -> R<E, bool> {
        let doc = self.doc.borrow();
        let mut top = el;
        while let Some(p) = doc.parent(top) {
            it.charge_o(1)?;
            top = p;
        }
        it.charge_o(1)?;
        if top != doc.root() {
            if matches!(doc.data(top), NodeData::ShadowRoot) {
                let mut including = top;
                while let Some(p) = doc.parent_or_host(including) {
                    it.charge_o(1)?;
                    including = p;
                }
                if including == doc.root() {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// The user action state (`bare_css::selector::USES_*`) that the rules of the last cascade read. All of it before the first cascade.
    pub(crate) fn user_rules(&self) -> u8 {
        self.computed.cache.borrow().as_ref().map_or(u8::MAX, |b| b.rules.user_flags())
    }

    /// The styles of the last read of the whole document, if they are kept. It never makes a cascade.
    pub(crate) fn last_styles(&self) -> Option<Rc<Styles>> {
        Some(self.computed.cache.borrow().as_ref()?.last[0].as_ref()?.2.clone())
    }

    /// The styles of the whole document now (the cascade of one read). Charged and capped as described in the header.
    pub(crate) fn cascade_now(&self, it: &mut E::Vm) -> R<E, Rc<Styles>> {
        self.cascade_for(it, None)
    }

    /// Does a rule of the last cascade read the size of a container (`RuleSet::asks_containers`)?
    pub(crate) fn asks_containers(&self) -> bool {
        self.computed.cache.borrow().as_ref().is_some_and(|b| b.rules.asks_containers())
    }

    /// Give the document the containers of `layout`, made with `styles`. `true` when one moved: the page needs its styles again.
    pub(crate) fn contain(&self, styles: &Styles, layout: &bare_layout::fragment::Layout) -> bool {
        let mut doc = self.doc.borrow_mut();
        let new = bare_layout::containers::of(&doc, styles, layout);
        doc.set_containers(new)
    }

    /// `cascade_now` for a window frame: the styles keep what `restyle_frame` needs (`RuleSet::compute_kept`).
    pub(crate) fn cascade_frame(&self, it: &mut E::Vm) -> R<E, Rc<Styles>> {
        self.cascade_with(it, None, true)
    }

    /// `cascade_frame` without the animations (`Browser::styles_ahead`).
    pub(crate) fn cascade_ahead(&self, it: &mut E::Vm) -> R<E, Rc<Styles>> {
        self.cascade_inner(it, None, true, None)
    }

    /// The work bound of a page that the cheap bound (nodes x (rules + 1)) refuses. Only an element is styled, so the text and the
    /// comments do not count. An element meets the rules of the document and the rules of its own shadow tree, not those of the other trees. A
    /// host and its light children meet the rules of the shadow tree too (`:host`, `::slotted()`). It walks the tree like the cascade does
    /// (the shadow tree of a host and its light children, which is more than the cascade reaches). The count is kept while the tree and the
    /// rules do not change: a new `style` or `class` does not count.
    #[cold]
    fn styled_work(&self, doc: &bare_html::dom::Document, rules: &RuleSet) -> u64 {
        let key = (doc.layout_revision(), doc.len(), self.computed.builds.get());
        if let Some((k, n)) = self.computed.work.get()
            && k == key
        {
            return n;
        }
        let outside = rules.len_outside() as u64 + 1;
        // Each node with the number of rules that its tree holds.
        let (mut work, mut stack) = (0u64, vec![(doc.root(), 0u64)]);
        while let Some((node, own)) = stack.pop() {
            let inside = doc.shadow_root(node).map(|root| (root, rules.len_in(root) as u64));
            let met = inside.map_or(0, |(_, n)| n);
            if matches!(doc.data(node), NodeData::Element { .. }) {
                let slotted = doc.parent(node).and_then(|p| doc.shadow_root(p)).map_or(0, |root| rules.len_in(root) as u64);
                work = work.saturating_add(outside + own + met + slotted);
            }
            stack.extend(inside);
            stack.extend(doc.children(node).map(|c| (c, own)));
        }
        self.computed.work.set(Some((key, work)));
        work
    }

    /// The same, and `want` is styled even inside `display:none` (`RuleSet::compute_for`).
    fn cascade_for(&self, it: &mut E::Vm, want: Option<NodeId>) -> R<E, Rc<Styles>> {
        self.cascade_with(it, want, false)
    }

    fn cascade_with(&self, it: &mut E::Vm, want: Option<NodeId>, keep: bool) -> R<E, Rc<Styles>> {
        let quiet = want.is_none() && self.motion_before();
        let mut styles = self.cascade_inner(it, want, keep, None)?;
        if quiet && self.motion.moved.get() {
            // The change reached what moves: from the start, with the values of the page itself.
            drop(styles);
            return self.cascade_with(it, want, keep);
        }
        // The rules read the sizes of the containers: lay out and style again until they stay. A window frame does it with its own layout.
        if want.is_none() && !keep && self.asks_containers() {
            for _ in 0..CONTAINER_ROUNDS {
                let lay = self.layout_shared(it, &styles)?;
                if !self.contain(&styles, &lay.layout) {
                    break;
                }
                if quiet {
                    // The page changed after all: from the start, with its own values.
                    self.motion.moved.set(true);
                    drop(styles);
                    return self.cascade_with(it, want, keep);
                }
                styles = self.cascade_inner(it, None, false, None)?;
            }
        }
        if quiet {
            // Nothing starts and nothing ends. The animations go on, at the time of now.
            if self.motion_goes_on() {
                drop(styles);
                return self.cascade_with(it, want, keep);
            }
        } else if want.is_none() {
            let key = self.motion_key();
            // A cascade that the last one answered again has nothing new to show.
            if self.motion_key_changed(key) && self.motion_armed(&styles) {
                self.motion_seen(it, styles)?;
                self.motion_sample(true);
                // With what the animations show now.
                return self.cascade_inner(it, None, keep, None);
            }
            if self.motion_script_new(it, &styles)? {
                drop(styles);
                self.motion_sample(true);
                return self.cascade_inner(it, None, keep, None);
            }
        }
        Ok(styles)
    }

    /// The styles for a read of `el` that needs no layout: the cascade of the whole document when one is kept and current (or when
    /// the chain cannot be used), else only the elements from the root down to `el` (`Styles::partial`).
    fn cascade_lazy(&self, it: &mut E::Vm, el: NodeId) -> R<E, Rc<Styles>> {
        let styles = self.cascade_inner(it, None, false, Some(el))?;
        // The whole page: its containers and its animations count too.
        if self.asks_containers() || !styles.partial() {
            drop(styles);
            return self.cascade_now(it);
        }
        Ok(styles)
    }

    fn cascade_inner(&self, it: &mut E::Vm, want: Option<NodeId>, keep: bool, lazy: Option<NodeId>) -> R<E, Rc<Styles>> {
        let l = self.computed.lim.get();
        let vp = self.plat.s.borrow().viewport;
        let t0 = crate::force::start();
        let builds = self.computed.builds.get();
        if self.doc.borrow().live_len() > l.max_nodes {
            return Err(self.lim("computed-nodes"));
        }
        let mut doc = self.doc.borrow_mut();
        let stamp = (doc.revision(), doc.text_revision(), doc.len(), self.computed.sheet_gen.get());
        if self.style.has_pending.get() {
            // The retained inline inputs are written into the rules, so these rules must not be the ones that other documents use.
            let mut cache = self.computed.cache.borrow_mut();
            if cache.as_ref().is_some_and(|b| b.shared) {
                *cache = None;
            }
        }
        // The same inputs as the plan of the rules in the cache: that plan was not strict, and its sheets are the rules' sheets.
        let mut same = self.computed.cache.borrow().as_ref().is_some_and(|b| b.vp == vp && b.stamp == stamp);
        // A page with shadow trees makes the list again when a node moves, as a `<style>` can go to another tree at the same place of the list.
        let shadows = doc.has_shadow_roots();
        let sheets = (!same && !self.style.has_pending.get()).then(|| (doc.sheet_nodes(), doc.sheet_revision(), stamp.3));
        if let (Some(now), Some(b)) = (&sheets, &mut *self.computed.cache.borrow_mut())
            && b.vp == vp
            && let Some(was) = &b.sheets
            && (was.1, was.2) == (now.1, now.2)
            && (Rc::ptr_eq(&was.0, &now.0) || !shadows && was.0 == now.0)
        {
            (b.stamp, same) = (stamp, true);
            #[cfg(test)]
            {
                // Each test of the crate checks that the plan is the one of the cache. A sheet in `key` can be in pieces.
                let plan = self.plan(&mut doc, vp, false)?;
                let texts = |of: &[PlanPart]| of.iter().fold(Vec::<(NodeId, Option<String>, String)>::new(), |mut all, p| {
                    match all.last_mut() {
                        Some(l) if (l.0, &l.1) == (p.0, &p.1) => l.2 += &p.2,
                        _ => all.push((p.0, p.1.clone(), p.2.to_string())),
                    }
                    all
                });
                assert!(!plan.strict && plan.missing.is_empty() && plan.inputs.is_none() && texts(&plan.parts) == texts(&b.key), "the plan of the sheets changed");
                SAME_SHEETS.set(SAME_SHEETS.get() + 1);
            }
        }
        if !same {
            it.charge_o(doc.len() as u64 / 4 + 1)?;
            let mut plan = self.plan(&mut doc, vp, false)?;
            if plan.strict {
                return Err(Self::gate(MISSING));
            }
            it.charge_o(plan.bytes as u64 / 32)?;
            // A sheet that is still loading has other inputs too: `pending_ok` and `bound`.
            let sheets = sheets.filter(|_| plan.missing.is_empty() && plan.inputs.is_none());
            let mut cache = self.computed.cache.borrow_mut();
            let mut pieces = Vec::new();
            if let Some(b) = cache.as_ref().filter(|b| b.vp == vp && b.shared && b.key != plan.parts)
                && plan.inputs.is_none()
                && plan.parts.iter().all(|p| p.0 == doc.root())
            {
                let whole = vec![1; b.key.len()];
                (plan.parts, pieces) = crate::sheet_pieces::cut(&b.key, if b.pieces.is_empty() { &whole } else { &b.pieces }, plan.parts);
            }
            if shadows && let Some(b) = &*cache {
                share_texts(&b.key, &mut plan.parts);
            }
            if !cache.as_ref().is_some_and(|b| b.vp == vp && b.key == plan.parts && b.inputs == plan.inputs) {
                let root = doc.root();
                // The rules of a list that has no shadow tree sheet and no retained CSSOM input depend on the list and the window only.
                let share = !self.style.has_pending.get() && plan.inputs.is_none() && plan.parts.iter().all(|p| p.0 == root);
                let parts: Vec<Part<'_>> = if share { plan.parts.iter().map(|p| (p.1.as_deref(), p.2.as_str())).collect() } else { Vec::new() };
                let key = share.then(|| rule_cache::key(vp, &parts));
                // The last cascade of the reads, its user state, the face set and the sheets that changed since: what the new rules can update.
                let (mut kept_last, mut new_edits, mut new_trees) = (None, Vec::new(), Vec::new());
                let rules = match key.and_then(|k| rule_cache::lookup_key(k, vp, &parts)) {
                    Some(rules) => {
                        *cache = None;
                        rules
                    }
                    None => {
                        #[cfg(test)]
                        if NO_SHARING.get() {
                            cache.take();
                        }
                        let mut old = cache.take().filter(|b| b.vp == vp);
                        let mut edits = old.as_mut().filter(|b| b.read.is_some()).map(|b| std::mem::take(&mut b.edits));
                        if let Some(b) = &mut old {
                            new_trees = std::mem::take(&mut b.trees);
                            kept_last = b.read.take().zip(b.last[0].take()).map(|(read, last)| (read, last, (b.fonts, b.refont)));
                        }
                        // Only the sheets that came, went or changed: the rules of the other ones stay, with their numbers. Rules that other documents
                        // use cannot change: they are taken back only when this document and the cache are their only holders.
                        let simple = !self.style.has_pending.get() && plan.inputs.is_none();
                        let mut none = Vec::new();
                        let kept = old.filter(|b| simple && b.inputs.is_none()).and_then(|b| update_rules(&mut doc, b, &plan.parts, edits.as_mut().unwrap_or(&mut none), &mut new_trees));
                        if kept.is_none() {
                            (kept_last, edits) = (None, None);
                            new_trees.clear();
                        }
                        let rules = kept.unwrap_or_else(|| build_rules(&mut doc, vp, &plan));
                        if let Some(((_, (key, ..), _), edits)) = kept_last.as_mut().zip(edits) {
                            // The styles are of the rules before: no read may take them as they are.
                            key.0 = u64::MAX;
                            new_edits = edits;
                        }
                        let rules = Rc::new(rules);
                        // The check of the limits is below: a set that is over one is not kept for the next document.
                        if let Some(k) = key.filter(|_| rules.len() <= l.max_rules) {
                            rule_cache::insert_key(k, &parts, &rules);
                        }
                        rules
                    }
                };
                self.computed.builds.set(self.computed.builds.get() + 1);
                if rules.len() > l.max_rules {
                    return Err(self.lim("computed-rules"));
                }
                let (read, last, (fonts, refont)) = kept_last.map_or((None, None, ((0, 0), false)), |(read, last, fonts)| (Some(read), Some(last), fonts));
                *cache = Some(Built { vp, key: plan.parts, pieces, inputs: plan.inputs, rules, shared: share, last: [last, None], chain: None, motion: Cell::new(None), read, odd: OnceCell::new(), stamp, sheets: None, fonts, edits: new_edits, trees: new_trees, refont });
                if share {
                    rule_cache::settle();
                }
            }
            let built = cache.as_mut().expect("built");
            (built.stamp, built.sheets) = (stamp, sheets);
            drop(cache);
            crate::force::style(if self.computed.builds.get() == builds { "plan" } else { "rules" }, t0, 0);
        }
        let t0 = crate::force::start();
        let mut cache = self.computed.cache.borrow_mut();
        if self.style.has_pending.get() {
            let inputs = self.style_inputs(it, &doc)?;
            if !cache.as_ref().expect("built").rules.inline_inputs_are(&inputs) {
                let mut built = cache.take().expect("built");
                built.rules = RuleSet::set_inline_inputs(built.rules, inputs).expect("rules of a document with retained inputs are its own");
                built.last = [None, None];
                built.chain = None;
                built.motion.set(None);
                built.read = None;
                *cache = Some(built);
            }
        }
        let built = cache.as_mut().expect("built");
        // `ex` and `ch` are sizes of the font: a face that loaded changes the styles that have them.
        if bare_css::values::FONT_UNITS.get() {
            let fonts = (bare_layout::web::generation(), bare_layout::web::version());
            if std::mem::replace(&mut built.fonts, fonts) != fonts {
                built.last[1] = None;
                built.chain = None;
                if built.read.is_none() {
                    built.last[0] = None;
                }
                if let Some((key, ..)) = &mut built.last[0] {
                    // No read may take them as they are.
                    key.0 = u64::MAX;
                    built.refont = true;
                }
            }
        }
        // The cascade reads only the tree, the attributes, the text, the `set_ui` and `set_states` state (they move
        // `revision`), the hover, active and focus state (`UserState::revision`) and the custom element state (`set_custom_state`
        // moves `revision` too), and what an animation shows now (`style_revision`). `attach_shadow` adds a node, so the length moves.
        let key = (doc.style_revision(), doc.text_revision(), doc.len(), doc.user().revision, want);
        let slot = usize::from(want.is_some());
        if let Some((k, kept, styles)) = &built.last[slot]
            && *k == key
            && (*kept || !keep)
        {
            // The styles of the last read are still right: no cascade runs, so a read charges the check only.
            it.charge_o(1)?;
            crate::force::style("hit", t0, 0);
            return Ok(styles.clone());
        }
        // A read of one element that needs no layout, and no cascade of the whole document is kept: style the way down to the element only.
        // A cascade that is kept is updated for the changes (below), which costs what they reach, so it stays the way for a page that has one.
        if let Some(el) = lazy
            && built.last[0].is_none()
            && !self.motion_lives()
            && !built.motion.get().unwrap_or_else(|| {
                let m = built.rules.has_motion();
                built.motion.set(Some(m));
                m
            })
        {
            // The bound of this read: the path from the root to `el` (every element of it over every rule), not the page. The cheap bound
            // (nodes) comes first, so a small page does not walk up.
            if (doc.len() as u64).saturating_mul(built.rules.len() as u64 + 1) > l.max_work {
                let (mut depth, mut up) = (1u64, el);
                while let Some(p) = doc.parent(up) {
                    depth += 1;
                    up = p;
                }
                it.charge_o(depth / 8 + 1)?;
                if depth.saturating_mul(built.rules.len() as u64 + 1) > l.max_work {
                    return Err(self.lim("computed-work"));
                }
            }
            if built.chain.as_ref().is_some_and(|c| c.0 != key) {
                built.chain = None;
            }
            let chain = &mut built.chain.get_or_insert_with(|| (key, StyleChain::new(&built.rules, &doc))).1;
            let (tested, styled) = (built.rules.tested_candidates(), built.rules.styled_elements());
            if let Some(styles) = built.rules.style_chain(&doc, chain, el)
                // A style that starts a transition or an animation needs the cascade of the page before it, to compare with: the whole cascade.
                && !styles.style(el).is_some_and(crate::browser_motion::has_motion)
            {
                it.charge_o((built.rules.styled_elements() - styled).saturating_mul(STEPS_PER_RESTYLED_ELEMENT).saturating_add(built.rules.tested_candidates() - tested).saturating_add(1))?;
                crate::force::style("chain", t0, built.rules.styled_elements() - styled);
                self.computed.chains.set(self.computed.chains.get() + 1);
                return Ok(styles);
            }
        }
        // The bound of the whole cascade (a full compute or a restyle): nodes x (rules + 1), or `styled_work` when that is over
        // `STYLED_FROM` and over the cap: the walk gives less, never more. It is the cap check. The full compute charges nodes and tested candidates. A restyle charges the elements that it styles.
        let mut work = (doc.len() as u64).saturating_mul(built.rules.len() as u64 + 1);
        if work > l.max_work.max(STYLED_FROM) {
            work = self.styled_work(&doc, &built.rules);
        }
        if work > l.max_work {
            return Err(self.lim("computed-work"));
        }
        // A read after changes: restyle the cascade of the last read only where the changes reach, as a window frame does.
        // The first cascade of a window frame on a page with reads does the same.
        if want.is_none() && !keep {
            self.computed.reads.set(true);
        }
        // A window frame asks two times when an animation starts, and again when a font loads.
        let read = want.is_none() && (keep || self.computed.reads.get());
        let old = if slot == 0 { built.read.take() } else { None };
        let marks = old.as_ref().filter(|_| read).and_then(|_| doc.take_damage(DAMAGE_STYLE));
        drop(doc);
        let doc = self.doc.borrow();
        // The user state: the pointer and the focus.
        let new = chains(&doc);
        // Does the change leave all that moves as it is? Set until the restyle shows that it does.
        let look = slot == 0 && !self.motion.moved.get() && !marks.as_ref().is_some_and(|m| old.as_ref() == Some(&new) && !built.refont && built.edits.is_empty() && built.trees.is_empty() && built.rules.unread(&doc, m));
        let watch = look && marks.as_ref().is_some_and(|m| self.motion_can_stay(&doc, &built.rules, m));
        if look {
            self.motion.moved.set(true);
        }
        if let (Some(old), Some(marks), Some((k, true, styles))) = (old, marks, built.last[0].as_mut()) {
            // A window frame can hold the same styles and update them for itself (`restyle_frame`). Then this read takes a copy: a copy of the
            // tables costs far less than a cascade of the page.
            let alone = Rc::get_mut(styles).is_some();
            let st = Rc::make_mut(styles);
            let edits = Some((&built.edits[..], &built.trees[..], built.refont));
            // What the animations show moved too: style that first, so that `motion_stays` sees only what the page changed.
            let (shown, own): (Vec<Mark>, Vec<Mark>) = marks.iter().filter(|_| watch).partition(|m| matches!(m, Mark::Animated { .. }));
            let first = if shown.is_empty() { Some(Vec::new()) } else { restyle_marks(it, &built.rules, &doc, st, &shown, &old, &old, edits)? };
            if watch {
                self.motion_watch(st);
            }
            let rest = if watch { &own } else { &marks };
            // The plan above read the sheets of the document as they are now, and it gave the same rules.
            if let Some(mut changed) = first
                && let Some(last) = restyle_marks(it, &built.rules, &doc, st, rest, &old, &new, edits)?
            {
                let stays = watch && self.motion_stays(&doc, st, rest, &last);
                changed.extend(last);
                crate::force::style("restyle", t0, changed.len() as u64);
                if stays {
                    self.motion.moved.set(false);
                }
                // The styles change in place and keep their address: a layout made from them stays only if no size changed.
                let (mut moved, mut turned) = (Vec::new(), false);
                for (n, change) in st.changes_of(&changed) {
                    match change {
                        c if c >= Change::Move && doc.in_drawing(n) => {}
                        Change::Layout => moved.push(n),
                        c => turned |= c == Change::Move,
                    }
                }
                let mut shared = self.geometry.shared.borrow_mut();
                // The layout is keyed by the address of its styles, and a copy has another one.
                if !alone || shared.as_mut().is_some_and(|s| !s.update(marks, moved, turned)) {
                    *shared = None;
                }
                drop(shared);
                *k = key;
                built.read = Some(new);
                built.edits.clear();
                built.trees.clear();
                built.refont = false;
                self.computed.restyles.set(self.computed.restyles.get() + 1);
                return Ok(styles.clone());
            }
        }
        it.charge_o(doc.len() as u64 + 1)?;
        self.computed.computes.set(self.computed.computes.get() + 1);
        // The cascade of a read keeps what `restyle` needs: the next read after a change updates it.
        let before = built.rules.tested_candidates();
        let styles = Rc::new(if read { built.rules.compute_kept(&doc) } else { built.rules.compute_for(&doc, want) });
        // New styles may take the address of freed ones: the layout of a read (`layout_shared`, keyed by address) is not theirs.
        self.geometry.shared.borrow_mut().take();
        // The work cap bounds the compute. Charge the candidates the index tested, not nodes times all rules.
        it.charge_o(built.rules.tested_candidates() - before)?;
        built.last[slot] = Some((key, read, styles.clone()));
        if t0.is_some() {
            crate::force::style("compute", t0, elements_under(&doc, doc.root(), u64::MAX));
        }
        if slot == 0 {
            built.edits.clear();
            built.trees.clear();
            built.refont = false;
            // The styles have new numbers, which the copy of the last look does not know: the next change looks at the whole page.
            self.motion.moved.set(true);
        }
        if read {
            built.read = Some(new);
            drop(doc);
            self.doc.borrow_mut().track_damage(DAMAGE_STYLE);
        }
        Ok(styles)
    }

    /// Which rule set the document styles with: the same number for documents that share one (`bare_css::rule_cache`).
    #[cfg(test)]
    pub(crate) fn rules_id(&self) -> Option<usize> {
        self.computed.cache.borrow().as_ref().map(|b| Rc::as_ptr(&b.rules) as usize)
    }

    /// The rules that the document styles with, once it has styled (the `@font-face` rules are in them; the font loader reads them).
    pub(crate) fn font_rules(&self) -> Option<Rc<RuleSet>> {
        self.computed.cache.borrow().as_ref().map(|b| b.rules.clone())
    }

    /// The rules as the sheets are now: the rule set is built when the cache is not current (the cascade of the root element builds it).
    pub(crate) fn font_rules_now(&self, it: &mut E::Vm) -> R<E, Option<Rc<RuleSet>>> {
        let vp = self.plat.s.borrow().viewport;
        let current = {
            let doc = self.doc.borrow();
            let stamp = (doc.revision(), doc.text_revision(), doc.len(), self.computed.sheet_gen.get());
            self.computed.cache.borrow().as_ref().is_some_and(|b| b.vp == vp && b.stamp == stamp)
        };
        if !current {
            let root = {
                let doc = self.doc.borrow();
                doc.children(doc.root()).find(|&n| matches!(doc.data(n), NodeData::Element { .. }))
            };
            if let Some(root) = root {
                self.cascade_lazy(it, root)?;
            }
        }
        Ok(self.font_rules())
    }

    /// How many times the rule set was built. Styles from one build can be updated with the rules of the same build only.
    pub(crate) fn rule_builds(&self) -> u64 {
        self.computed.builds.get()
    }

    /// Update `styles` (from `cascade_frame` of rule build `builds`) for the changes `marks` of the tree and for the user state that
    /// moved from the element chains `old` to `new` (`:hover`, `:active`, focus: each element and its ancestors). Gives the elements
    /// whose style changed, with their old style number (`RuleSet::restyle`). `None` when only a new cascade is right: the rules were
    /// built again, or `restyle_marks` says so. Then `styles` is as it was, except for new styles at its end
    /// that no node uses.
    pub(crate) fn restyle_frame(&self, it: &mut E::Vm, styles: &mut Rc<Styles>, builds: u64, marks: &[Mark], old: &[Vec<NodeId>; 3], new: &[Vec<NodeId>; 3]) -> R<E, Option<Vec<(NodeId, u32)>>> {
        let vp = self.plat.s.borrow().viewport;
        let mut cache = self.computed.cache.borrow_mut();
        let Some(built) = cache.as_mut().filter(|b| b.vp == vp && self.computed.builds.get() == builds) else { return Ok(None) };
        // The kept last cascade is this one, from before the changes. With no reads yet the frame updates it in place, with no copy, and the first
        // read starts from it.
        let mut held = false;
        if !self.computed.reads.get() {
            for last in &mut built.last {
                if last.as_ref().is_some_and(|l| Rc::ptr_eq(&l.2, styles)) {
                    *last = None;
                    held = true;
                }
            }
            if built.last[0].is_none() {
                built.read = None;
            }
        }
        // The next read updates its own: this frame takes a copy.
        let st = Rc::make_mut(styles);
        let doc = self.doc.borrow();
        if doc.live_len() > self.computed.lim.get().max_nodes {
            return Err(self.lim("computed-nodes"));
        }
        if self.style.has_pending.get() {
            // The next cascade gives this document rules of its own.
            if built.shared || !built.rules.inline_inputs_are(&self.style_inputs(it, &doc)?) {
                // The rules change then: the cascade of the reads is not theirs.
                built.last = [None, None];
                built.chain = None;
                built.read = None;
                return Ok(None);
            }
        }
        let changed = restyle_marks::<E>(it, &built.rules, &doc, st, marks, old, new, None)?;
        if held && changed.is_some() && built.edits.is_empty() && built.trees.is_empty() && !built.refont {
            let key = (doc.style_revision(), doc.text_revision(), doc.len(), doc.user().revision, None);
            built.last[0] = Some((key, true, styles.clone()));
            built.read = Some(new.clone());
            drop(doc);
            self.doc.borrow_mut().track_damage(DAMAGE_STYLE);
            self.motion.moved.set(true);
        }
        Ok(changed)
    }

    /// `snapshot` of an element with no style in the cascade of the reads (it is inside `display: none`): the cascade of the reads,
    /// with the styles of the way down to `el` at its end (`RuleSet::style_hidden`), and the style of `el`. `None` when that cannot
    /// be done: then a walk with `want` (`cascade_for`) gives it.
    fn style_hidden(&self, it: &mut E::Vm, el: NodeId) -> R<E, Option<(Rc<Styles>, ComputedStyle)>> {
        drop(self.cascade_for(it, None)?);
        let mut cache = self.computed.cache.borrow_mut();
        let Some(built) = cache.as_mut().filter(|b| b.read.is_some()) else { return Ok(None) };
        let Some((_, true, styles)) = built.last[0].as_mut() else { return Ok(None) };
        if Rc::get_mut(styles).is_none() {
            // A window frame holds them too: this read adds to a copy, and the layout of the reads is keyed by the old address.
            self.geometry.shared.borrow_mut().take();
        }
        let st = Rc::make_mut(styles);
        let doc = self.doc.borrow();
        let Some(style) = built.rules.style_hidden(&doc, st, el) else { return Ok(None) };
        self.computed.restyles.set(self.computed.restyles.get() + 1);
        Ok(Some((styles.clone(), style)))
    }

    /// The style of the `::before` or `::after` of `el` (`which`: `selector::BEFORE` or `AFTER`) in the cascade of the reads
    /// (`RuleSet::style_pseudo`), as a snapshot with no box. `None` when no rule matches it, or when the cascade cannot give it (the
    /// element is not connected or not styled): then it reads as a pseudo-element with no rule.
    fn pseudo_snapshot(&self, it: &mut E::Vm, el: NodeId, which: u8) -> R<E, Option<Snap>> {
        if !self.in_document(it, el)? {
            return Ok(None);
        }
        drop(self.cascade_for(it, None)?);
        let mut cache = self.computed.cache.borrow_mut();
        let Some(built) = cache.as_mut().filter(|b| b.read.is_some()) else { return Ok(None) };
        let Some((_, true, styles)) = built.last[0].as_mut() else { return Ok(None) };
        if Rc::get_mut(styles).is_none() {
            // A window frame holds them too: this read adds to a copy, and the layout of the reads is keyed by the old address.
            self.geometry.shared.borrow_mut().take();
        }
        let st = Rc::make_mut(styles);
        let doc = self.doc.borrow();
        let Some(style) = built.rules.style_pseudo(&doc, st, el, which) else { return Ok(None) };
        let partial = st.partial();
        Ok(Some(Snap { styles: styles.clone(), style, hidden: true, partial }))
    }

    /// The style of `el` now, or `None` when the element is not connected (an empty declaration).
    pub(crate) fn snapshot(&self, it: &mut E::Vm, el: NodeId) -> R<E, Option<Snap>> {
        self.snapshot_with(it, el, false)
    }

    /// `snapshot`. With `lazy`, the styles may be the chain of `el` only (`Snap::partial`): the caller reads no value that needs layout.
    pub(crate) fn snapshot_with(&self, it: &mut E::Vm, el: NodeId, lazy: bool) -> R<E, Option<Snap>> {
        let _caller = crate::force::tag("getComputedStyle");
        if !self.in_document(it, el)? {
            return Ok(None);
        }
        let mut styles = if lazy { self.cascade_lazy(it, el)? } else { self.cascade_for(it, None)? };
        let style = match styles.style(el).cloned() {
            Some(style) => style,
            None => {
                // Not rendered: style the way down to `el` too. A rendered element never pays for it.
                drop(styles);
                match self.style_hidden(it, el)? {
                    Some((s, style)) => {
                        styles = s;
                        style
                    }
                    None => {
                        styles = self.cascade_for(it, Some(el))?;
                        let Some(style) = styles.style(el).cloned() else { return Err(Self::gate(NO_STYLE)) };
                        style
                    }
                }
            }
        };
        // Is it rendered? Is it in the content of a `<template>`? Chrome keeps that content in another document, so it reads as empty.
        let doc = self.doc.borrow();
        let (mut hidden, mut n) = (style.get(Property::Display) == Cv::Keyword(Keyword::None), 0u64);
        let template = doc.find_atom("template");
        let mut up = doc.flat_parent(el);
        while let Some(a) = up {
            n += 1;
            if let NodeData::Element { name, .. } = *doc.data(a) {
                if Some(name) == template && !doc.is_foreign(a) {
                    drop(doc);
                    it.charge_o(n / 8 + 1)?;
                    return Ok(None);
                }
                hidden |= styles.style(a).is_some_and(|s| s.get(Property::Display) == Cv::Keyword(Keyword::None));
            }
            up = doc.flat_parent(a);
        }
        drop(doc);
        it.charge_o(n / 8 + 1)?;
        let partial = styles.partial();
        Ok(Some(Snap { styles, style, hidden, partial }))
    }

    fn connected(&self, it: &mut E::Vm, el: NodeId) -> R<E, bool> {
        let doc = self.doc.borrow();
        let (mut top, mut n) = (el, 0u64);
        while let Some(p) = doc.parent(top) {
            top = p;
            n += 1;
        }
        it.charge_o(n / 8 + 1)?;
        Ok(top == doc.root())
    }

    /// Does the `direction` of `el` come from `dir=auto` or `<bdi>` (the text decides)? See the header.
    fn direction_needs_text(&self, it: &mut E::Vm, el: NodeId) -> R<E, bool> {
        let doc = self.doc.borrow();
        let (dir, bdi) = (doc.find_atom("dir"), doc.find_atom("bdi"));
        let (mut cur, mut n) = (Some(el), 0u64);
        let mut auto = false;
        while let Some(e) = cur {
            n += 1;
            if let NodeData::Element { name, .. } = *doc.data(e) {
                match dir.and_then(|a| doc.attr(e, a)) {
                    Some(v) if v.eq_ignore_ascii_case("ltr") || v.eq_ignore_ascii_case("rtl") => break,
                    Some(v) if v.eq_ignore_ascii_case("auto") => {
                        auto = true;
                        break;
                    }
                    _ if Some(name) == bdi && !doc.is_foreign(e) => {
                        auto = true;
                        break;
                    }
                    _ => {}
                }
            }
            cur = doc.parent(e);
        }
        drop(doc);
        it.charge_o(n / 8 + 1)?;
        Ok(auto)
    }

    /// `getPropertyValue(name)` of the computed declaration of `el`.
    /// `kind`: 0 for the element, `PSEUDO` for a pseudo-element (its inherited values are the element's, the rest is initial), `EMPTY` for no style.
    fn computed_value(&self, it: &mut E::Vm, el: NodeId, name: &str, kind: u8) -> R<E, String> {
        if kind == EMPTY {
            return Ok(String::new());
        }
        // `::before` and `::after` with a rule read its style as the style of an element with no box. With no rule, they read as `PSEUDO`.
        let generated = match kind {
            GENERATED.. => self.pseudo_snapshot(it, el, kind - GENERATED)?,
            _ => None,
        };
        let kind = if kind >= GENERATED { PSEUDO } else { kind };
        let is_custom = custom(name);
        let key = if is_custom { name.to_string() } else { name.to_ascii_lowercase() };
        if key == "content" && let Some(g) = &generated {
            return Ok(bare_css::content::serialize(g.style.picture(Property::Content)));
        }
        // A pseudo-element with no rule has `normal`. An element has no `content` of its own here: `normal` too.
        if key == "content" {
            return Ok("normal".into());
        }
        if key == "transform" || key == "-webkit-transform" {
            return self.computed_transform(it, el, kind);
        }
        if key == "stroke-dasharray" || key == "stroke-dashoffset" {
            return self.computed_dash(it, el, &key);
        }
        let long = Property::from_name(&key);
        if !is_custom && long.is_none() && all_longhands(&key).is_none() {
            // `-webkit-filter` is `filter`.
            let real = bare_css::rare::alias(&key);
            return if real == key { Ok(String::new()) } else { self.computed_value(it, el, real, kind) };
        }
        if long == Some(Property::Direction) && self.connected(it, el)? && self.direction_needs_text(it, el)? {
            return Err(Self::gate(AUTO_DIR));
        }
        let longs = long.as_ref().map(std::slice::from_ref).or_else(|| all_longhands(&key));
        // The chain of `el` has the styles of `el` and its ancestors. A value that layout decides needs those of the whole page.
        let ruled = generated.is_some();
        let snap = match generated {
            Some(g) => Some(g),
            None => self.snapshot_with(it, el, true)?,
        };
        let Some(mut s) = snap else { return Ok(String::new()) };
        if s.partial && !is_custom && kind != PSEUDO && self.layout_wanted(&s, el, longs.expect("a longhand or a shorthand")).is_some() {
            s = self.snapshot(it, el)?.expect("in the document");
        }
        if is_custom {
            return Ok(s.styles.custom_properties(&s.style).iter().find(|(n, _)| **n == *key).map(|(_, t)| t.to_string()).unwrap_or_default());
        }
        let longs = longs.expect("a longhand or a shorthand");
        // On the root element `contents` computes to `block` (CSS Display 3, 2.5). Layout gives the root a box in any case.
        if long == Some(Property::Display) && kind != PSEUDO && s.style.get(Property::Display) == Cv::Keyword(Keyword::Contents) {
            let doc = self.doc.borrow();
            if doc.flat_parent(el) == Some(doc.root()) {
                return Ok("block".into());
            }
        }
        // A pseudo-element has no box here: no layout, and the computed values stay.
        let used = if kind == PSEUDO { None } else { self.used_for(it, &s, el, longs)? };
        let init = (kind == PSEUDO && !ruled).then(|| Snap { styles: s.styles.clone(), style: ComputedStyle::initial(), hidden: true, partial: s.partial });
        let pick = |p: Property| match &init {
            Some(i) if !inherits(p) => i,
            _ => &s,
        };
        let doc = self.doc.borrow();
        let ctx = used.as_ref().map(|u| Ctx::new(&doc, &s.styles, &u.layout, &u.areas, el));
        if long.is_some() {
            return pick(longs[0]).text(longs[0], ctx.as_ref()).map_err(Self::gate);
        }
        if key == "all" {
            return Ok(String::new());
        }
        if bare_css::rare::joins(&key) {
            let list = longs.iter().map(|&p| pick(p).text(p, ctx.as_ref()).map_err(Self::gate)).collect::<R<E, Vec<_>>>()?;
            return Ok(bare_css::rare::join(&key, &list).unwrap_or_default());
        }
        if key == "grid-row" || key == "grid-column" {
            let (a, b) = (pick(longs[0]).text(longs[0], ctx.as_ref()).map_err(Self::gate)?, pick(longs[1]).text(longs[1], ctx.as_ref()).map_err(Self::gate)?);
            // `start / end`: an `auto` end is left out, and so is an end that repeats a name.
            let name = a.starts_with(|c: char| c.is_alphabetic() || c == '_') && !a.starts_with("span ") && a != "auto";
            return Ok(if b == "auto" || (name && a == b) { a } else { format!("{a} / {b}") });
        }
        // Chrome writes `font` as style, weight, size, `/ line-height` and family, and leaves out a `normal` style, a 400 weight and a `normal` line height.
        if key == "font" {
            let t = |p: Property| pick(p).text(p, ctx.as_ref()).map_err(Self::gate);
            let mut out = String::new();
            for (p, default) in [(Property::FontStyle, "normal"), (Property::FontWeight, "400")] {
                let v = t(p)?;
                if v != default {
                    out.push_str(&v);
                    out.push(' ');
                }
            }
            out.push_str(&t(Property::FontSize)?);
            let line = t(Property::LineHeight)?;
            if line != "normal" {
                out.push_str(" / ");
                out.push_str(&line);
            }
            out.push(' ');
            out.push_str(&t(Property::FontFamily)?);
            return Ok(out);
        }
        // Chrome writes `transition` as `property duration timing-function delay` for each name, and repeats the shorter lists.
        if key == "transition" {
            use bare_css::motion::Motion;
            let items = |p: Property| -> R<E, Vec<String>> {
                let s = pick(p);
                Ok(match s.style.value(p) {
                    Cv::Grid(i) => match s.styles.grid(i) {
                        bare_css::grid::Grid::Motion(Motion::Names(n)) => n.clone(),
                        bare_css::grid::Grid::Motion(Motion::Times(t)) => t.iter().map(|&t| bare_css::motion::text(p, &Motion::Times(vec![t]))).collect(),
                        _ => return Err(Self::gate(NO_TEXT)),
                    },
                    _ => vec![s.text(p, None).map_err(Self::gate)?],
                })
            };
            let (names, d, f, l) = (items(Property::TransitionProperty)?, items(Property::TransitionDuration)?, items(Property::TransitionTimingFunction)?, items(Property::TransitionDelay)?);
            let at = |v: &[String], i: usize| v.get(i % v.len().max(1)).cloned().unwrap_or_default();
            return Ok((0..names.len()).map(|i| format!("{} {} {} {}", names[i], at(&d, i), at(&f, i), at(&l, i))).collect::<Vec<_>>().join(", "));
        }
        let mut text = String::new();
        for &p in longs {
            text.push_str(&format!("{}:{};", p.name(), pick(p).text(p, ctx.as_ref()).map_err(Self::gate)?));
        }
        drop(doc);
        let lim = Lim { bytes: 64 << 10, decls: 256 };
        let fail = |f: Fail<E>| match f {
            Fail::Err(e) => e,
            Fail::Unsupported(w) => Self::gate(w),
            Fail::Bytes | Fail::Decls => self.lim("computed-shorthand"),
        };
        let list = blk::parse(&text, lim, &mut |n| it.charge_o(n)).map_err(fail)?;
        match blk::get(&list, &key, lim.bytes, &mut |n| it.charge_o(n)).map_err(fail)? {
            Some(t) if !t.is_empty() => Ok(t),
            _ => Err(Self::gate(NO_SHORT)),
        }
    }

    /// `stroke-dasharray` and `stroke-dashoffset` as the SVG painter reads them (`bare_paint::svg`, `Stroke::of`): the `style` attribute or
    /// the attribute of `el`, or of the nearest element above it that has one. Sheet rules are not read (the painter does not read them).
    /// Lengths are numbers or `px`, written as Chrome writes them (`4px, 2px`). A value the painter refuses reads as the initial value.
    fn computed_dash(&self, it: &mut E::Vm, el: NodeId, key: &str) -> R<E, String> {
        if !self.connected(it, el)? {
            return Ok(String::new());
        }
        let doc = self.doc.borrow();
        let (style, attr) = (doc.find_atom("style"), doc.find_atom(key));
        let (mut n, mut steps, mut found) = (Some(el), 0u64, None);
        while let Some(e) = n {
            steps += 1;
            let decls = style.and_then(|a| doc.attr(e, a)).map(|t| t.split(';').filter_map(|d| d.split_once(':')));
            let inline = decls.and_then(|d| d.filter(|(n, _)| n.trim().eq_ignore_ascii_case(key)).last()).map(|(_, v)| v.trim().trim_end_matches("!important").trim_end());
            found = inline.or_else(|| attr.and_then(|a| doc.attr(e, a)));
            if found.is_some() {
                break;
            }
            n = doc.parent(e);
        }
        it.charge_o(steps / 8 + 1)?;
        let px = |t: &str| t.strip_suffix("px").unwrap_or(t).trim_end().parse::<f32>().ok().filter(|n| n.is_finite()).map(|n| format!("{}px", num(n)));
        if key == "stroke-dashoffset" {
            return Ok(found.and_then(|v| px(v.trim())).unwrap_or_else(|| "0px".into()));
        }
        let list = found.and_then(|v| v.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).map(|t| px(t).filter(|p| !p.starts_with('-'))).collect::<Option<Vec<_>>>());
        Ok(list.filter(|l| !l.is_empty()).map_or_else(|| "none".into(), |l| l.join(", ")))
    }

    /// `transform`: `none`, or the 2D matrix of the list (`bare_css::transform`). A percent is of the border box, so a list with one runs the layout.
    /// A real 3D step (`rotateX`, `perspective`, a z move) gives a `matrix3d(...)`.
    fn computed_transform(&self, it: &mut E::Vm, el: NodeId, kind: u8) -> R<E, String> {
        use bare_css::{grid::Grid, transform::{Func, resolve, solid, solid_text, text}};
        // `transform` is not inherited: a pseudo-element here has the initial value.
        if kind == PSEUDO {
            return Ok("none".into());
        }
        let Some(mut s) = self.snapshot_with(it, el, true)? else { return Ok(String::new()) };
        let (x, y) = (s.style.value(Property::TranslateX), s.style.value(Property::TranslateY));
        let zero = Cv::Length(Length::Px(0.0));
        let list = match (x, y) {
            (Cv::Grid(i), _) => match s.styles.grid(i) {
                Grid::Transform(l) => l.clone(),
                _ => return Ok("none".into()),
            },
            (x, y) if (x, y) == (zero, zero) => return Ok("none".into()),
            // A plain move of two lengths.
            (x, y) => {
                let l = |v| match v {
                    Cv::Length(l @ (Length::Px(_) | Length::Percent(_))) => Some(l),
                    _ => None,
                };
                vec![Func::Translate(l(x).ok_or_else(|| Self::gate(NO_MOVE))?, l(y).ok_or_else(|| Self::gate(NO_MOVE))?)]
            }
        };
        let percent = list.iter().any(Func::percent);
        let (mut w, mut h) = (0.0, 0.0);
        if percent && !s.hidden {
            if s.partial {
                s = self.snapshot(it, el)?.expect("in the document");
            }
            let (layout, _, _) = self.layout_areas(it, &s.styles, None)?;
            if let Some(r) = crate::browser_geometry::border_box(&layout, el) {
                (w, h) = (r.w, r.h);
            }
        }
        Ok(resolve(&list, w, h).map_or_else(|| solid_text(&solid(&list, w, h)), text))
    }

    /// 0 for the element, `PSEUDO` or `EMPTY` (see `computed_value`). Call it after `computed_el_s` accepted `this`.
    fn computed_kind_s(&self, s: &mut Sc<'_, E>, this: Local<'_>) -> u8 {
        match obj_id::<E>(s, this) {
            Some(o) => self.computed.kinds.borrow().get(&o).copied().unwrap_or(0),
            None => 0,
        }
    }

    fn computed_el_s<'s>(&self, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, NodeId> {
        if let Some(o) = obj_id::<E>(s, this)
            && let Some(&el) = self.computed.objs.borrow().get(&o)
        {
            return Ok(el);
        }
        Err(illegal_s::<E>(s))
    }

    fn read_only_s<'s>(&self, s: &mut Sc<'s, E>, what: &str) -> bare_js_api::Error<'s> {
        self.dom_err_s(s, "NoModificationAllowedError", &format!("Failed to execute '{what}' on 'CSSStyleDeclaration': these styles are computed, and therefore read-only."))
    }
}

/// Restyle `styles` (kept by `RuleSet::compute_kept` with `rules`) for the changes `marks` and the user state chains `old` to `new`.
/// Gives the elements whose style changed, with their old style number. `None` when only a new cascade is right: a change touched
/// a `<style>`, `<link>` or `<base>` element (`edits`: only a `<base>`, as `rules` are of the sheets of the document now, and `edits` are the ones that came or went, the shadow trees that got other sheets, and whether the faces of the page changed), the rules read what changed in a way that `RuleSet::roots` does not bound, or
/// `RuleSet::restyle` cannot.
fn restyle_marks<E: Eng>(it: &mut E::Vm, rules: &RuleSet, doc: &bare_html::dom::Document, styles: &mut Styles, marks: &[Mark], old: &[Vec<NodeId>; 3], new: &[Vec<NodeId>; 3], edits: Option<(&[u32], &[NodeId], bool)>) -> R<E, Option<Vec<(NodeId, u32)>>> {
    let sheets = ["base", "style", "link"].map(|n| doc.find_atom(n));
    let sheets = if edits.is_some() { &sheets[..1] } else { &sheets[..] };
    let sheet = |n: NodeId| matches!(*doc.data(n), NodeData::Element { name, .. } if sheets.contains(&Some(name)));
    let scopes = rules.scopes();
    let mut roots = Vec::new();
    for &m in marks {
        let touched = match m {
            Mark::Link { parent, node } | Mark::Unlink { parent, node, .. } => {
                sheet(parent) || {
                    let mut stack = vec![node];
                    let mut found = false;
                    while let Some(n) = stack.pop() {
                        it.charge_o(1)?;
                        found |= sheet(n);
                        stack.extend(doc.children(n));
                    }
                    found
                }
            }
            Mark::Text { node } => doc.parent(node).is_some_and(sheet),
            Mark::Attr { el, .. } => sheet(el),
            Mark::Ui { .. } | Mark::Image { .. } | Mark::Animated { .. } | Mark::Pixels { .. } | Mark::Container { .. } | Mark::State { .. } | Mark::Shadow { .. } => false,
        };
        if touched || !rules.roots(doc, m, &mut roots) {
            return Ok(None);
        }
    }
    use bare_css::selector::{USES_ACTIVE, USES_FOCUS, USES_HOVER};
    rules.place_roots(doc, marks, &mut roots);
    if !rules.has_roots(doc, styles, marks, &[(USES_HOVER, &old[0], &new[0]), (USES_ACTIVE, &old[1], &new[1]), (USES_FOCUS, &old[2], &new[2])], &mut roots) {
        return Ok(None);
    }
    Scopes::user_roots(scopes.hover, &old[0], &new[0], doc, &mut roots);
    Scopes::user_roots(scopes.active, &old[1], &new[1], doc, &mut roots);
    Scopes::user_roots(scopes.focus, &old[2], &new[2], doc, &mut roots);
    let mut changed = Vec::new();
    let (tested, styled) = (rules.tested_candidates(), rules.styled_elements());
    if let Some((_, trees, _)) = edits {
        // The sheets of a tree style its host, what is in the tree, the nodes that its slots take and the parts of the hosts in it.
        roots.extend(trees.iter().filter_map(|t| doc.shadow_host(doc.node_at(t.index())?)).map(|host| (host, true)));
    }
    if let Some((edits, _, refont)) = edits.filter(|e| !e.0.is_empty() || e.2) {
        it.charge_o(doc.len() as u64 / 4)?;
        if refont && !rules.font_roots(doc, styles, &mut roots) || !edits.is_empty() && !rules.sheet_roots(doc, styles, edits, &mut roots) {
            return Ok(None);
        }
    }
    it.charge_o(roots.len() as u64 + 1)?;
    if !rules.restyle(doc, styles, &roots, &mut changed) {
        return Ok(None);
    }
    // The real work: the elements that `RuleSet::restyle` styled, and the candidates and look-ups of the index for them.
    it.charge_o((rules.styled_elements() - styled).saturating_mul(STEPS_PER_RESTYLED_ELEMENT).saturating_add(rules.tested_candidates() - tested))?;
    Ok(Some(changed))
}

/// The elements in the tree under `node` (the node too), as the cascade walks it: a shadow tree and the light children of its host.
/// Stops when the count reaches `max`.
fn elements_under(doc: &bare_html::dom::Document, node: NodeId, max: u64) -> u64 {
    let (mut n, mut stack) = (0u64, vec![node]);
    while let Some(node) = stack.pop() {
        n += u64::from(matches!(doc.data(node), NodeData::Element { .. }));
        if n >= max {
            break;
        }
        stack.extend(doc.shadow_root(node));
        let mut child = doc.last_child(node);
        while let Some(c) = child {
            stack.push(c);
            child = doc.prev_sibling(c);
        }
    }
    n
}

// ------------------------------------------------------------------------------------------ JS side

/// `window.getComputedStyle(element, pseudoElt)`
fn get_computed_style<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    if a.is_empty() {
        return Err(s.type_error("Failed to execute 'getComputedStyle' on 'Window': 1 argument required, but only 0 present."));
    }
    let a0 = arg_s::<E>(s, a, 0);
    let el = match d.node_of_s(s, a0) {
        Some(n) if d.is_element(n) => n,
        _ => return Err(s.type_error("Failed to execute 'getComputedStyle' on 'Window': parameter 1 is not of type 'Element'.")),
    };
    let a1 = arg_s::<E>(s, a, 1);
    let pseudo = if is_nullish::<E>(s, a1) { String::new() } else { d.string_arg_s(s, a1)? };
    let kind = if pseudo.starts_with(':') { pseudo_kind(&pseudo) } else { 0 };
    if d.computed.objs.borrow().len() >= d.computed.lim.get().max_objects {
        return Err(d.lim_s(s, "computed-objects"));
    }
    d.wrap_s(s, el)?;
    if d.computed.proto.get().is_none() {
        old::<E, _>(s, |it| crate::browser_style::ensure(d, it))?;
    }
    // The object is the owner of its entries: its trace visits the element wrapper, and its prune drops the entries.
    let o = d.new_source_s(s, crate::browser_sources::Source::Computed, Some(*d.computed.proto.get().expect("ensured")))?;
    d.computed.objs.borrow_mut().insert(o, el);
    if kind != 0 {
        d.computed.kinds.borrow_mut().insert(o, kind);
    }
    Ok(d.obj_local(s, o))
}

fn get_property_value<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.computed_el_s(s, this)?;
    required_s::<E>(s, a, 1, "getPropertyValue")?;
    let v = arg_s::<E>(s, a, 0);
    let name = d.string_arg_s(s, v)?;
    let kind = d.computed_kind_s(s, this);
    let v = old::<E, _>(s, |it| d.computed_value(it, el, &name, kind))?;
    d.js_str_s(s, &v)
}

fn get_property_priority<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    d.computed_el_s(s, this)?;
    required_s::<E>(s, a, 1, "getPropertyPriority")?;
    let v = arg_s::<E>(s, a, 0);
    d.string_arg_s(s, v)?;
    d.js_str_s(s, "")
}

fn set_property<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    d.computed_el_s(s, this)?;
    required_s::<E>(s, a, 2, "setProperty")?;
    let (n, v) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    d.string_arg_s(s, n)?;
    null_empty_s(d, s, v)?;
    if let Some(p) = a.get(2) && s.type_of(p) != Type::Undefined {
        null_empty_s(d, s, p)?;
    }
    Err(d.read_only_s(s, "setProperty"))
}

fn remove_property<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    d.computed_el_s(s, this)?;
    required_s::<E>(s, a, 1, "removeProperty")?;
    let v = arg_s::<E>(s, a, 0);
    d.string_arg_s(s, v)?;
    Err(d.read_only_s(s, "removeProperty"))
}

fn css_text<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    d.computed_el_s(s, this)?;
    Err(lift_err::<E>(s, Dom::<E>::gate(CSS_TEXT)))
}

fn set_css_text<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    d.computed_el_s(s, this)?;
    let v = arg_s::<E>(s, a, 0);
    null_empty_s(d, s, v)?;
    Err(d.read_only_s(s, "cssText"))
}

impl<E: Eng> Dom<E> {
    /// The number of names of a computed declaration (`length`), and its name `i`: the properties in order, then the custom ones.
    fn computed_name(&self, it: &mut E::Vm, el: NodeId, kind: u8, i: usize) -> R<E, (usize, Option<String>)> {
        static LISTED: std::sync::OnceLock<Vec<&str>> = std::sync::OnceLock::new();
        if kind == EMPTY {
            return Ok((0, None));
        }
        let Some(s) = self.snapshot_with(it, el, true)? else { return Ok((0, None)) };
        let listed = LISTED.get_or_init(|| {
            let mut names = Property::LISTED.iter().map(|p| p.name()).collect::<Vec<_>>();
            names.sort_unstable();
            names
        });
        let custom = s.styles.custom_properties(&s.style);
        it.charge_o(custom.len() as u64 + 1)?;
        let name = listed.get(i).copied().or_else(|| custom.get(i.checked_sub(listed.len())?).map(|(name, _)| &**name));
        Ok((listed.len() + custom.len(), name.map(str::to_string)))
    }
}

fn length<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.computed_el_s(s, this)?;
    let kind = d.computed_kind_s(s, this);
    let n = old::<E, _>(s, |it| d.computed_name(it, el, kind, 0))?.0;
    Ok(s.number(n as f64))
}

fn parent_rule<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    d.computed_el_s(s, this)?;
    Ok(s.null())
}

fn item<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.computed_el_s(s, this)?;
    required_s::<E>(s, a, 1, "item")?;
    let v = arg_s::<E>(s, a, 0);
    let i = to_u32_s::<E>(s, v)? as usize;
    let kind = d.computed_kind_s(s, this);
    let name = old::<E, _>(s, |it| d.computed_name(it, el, kind, i))?.1;
    d.js_str_s(s, &name.unwrap_or_default())
}

fn named_get<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let name = current(d, s)?;
    let el = d.computed_el_s(s, this)?;
    let kind = d.computed_kind_s(s, this);
    let v = old::<E, _>(s, |it| d.computed_value(it, el, name, kind))?;
    d.js_str_s(s, &v)
}

fn transform_get<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let el = d.computed_el_s(s, this)?;
    let kind = d.computed_kind_s(s, this);
    let v = old::<E, _>(s, |it| d.computed_value(it, el, "transform", kind))?;
    d.js_str_s(s, &v)
}

fn named_set<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let name = current(d, s)?;
    d.computed_el_s(s, this)?;
    let v = arg_s::<E>(s, a, 0);
    null_empty_s(d, s, v)?;
    Err(d.read_only_s(s, name))
}

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    let g = s.global();
    // Window operations are enumerable.
    let f = d.def_method_l(s, g, "getComputedStyle", 1, get_computed_style, true)?;
    *d.computed.fixed.borrow_mut() = vec![obj_id::<E>(s, f).expect("a function")];
    Ok(())
}

/// The getter and the setter of the property `css`. The computed `transform` is the matrix of the list (`computed_transform`).
pub(crate) fn accessors<E: Eng>(css: &str) -> (HS<E>, HS<E>) {
    (if matches!(css, "transform" | "-webkit-transform") { transform_get } else { named_get }, named_set)
}

/// The computed prototype, made with the style prototype `sproto` (`browser_style::ensure`).
pub(crate) fn fill<E: Eng>(d: &Dom<E>, it: &mut E::Vm, sproto: E::Obj) -> R<E, ()> {
    let proto = d.obj(it, sproto)?;
    d.def_get_s(it, proto, "cssText", css_text, Some(set_css_text))?;
    d.def_get_s(it, proto, "length", length, None)?;
    d.def_get_s(it, proto, "parentRule", parent_rule, None)?;
    d.def_method_s(it, proto, "item", 1, item)?;
    d.def_method_s(it, proto, "getPropertyValue", 1, get_property_value)?;
    d.def_method_s(it, proto, "getPropertyPriority", 1, get_property_priority)?;
    d.def_method_s(it, proto, "setProperty", 2, set_property)?;
    d.def_method_s(it, proto, "removeProperty", 1, remove_property)?;
    it.h_set_lazy_on(proto)?;
    d.computed.fixed.borrow_mut().push(proto);
    let _ = d.computed.proto.set(proto);
    Ok(())
}

/// `Host::indexed_len` of the computed declaration `o`.
pub(crate) fn indexed_len<E: Eng>(d: &Dom<E>, o: E::Obj) -> Option<Result<usize, bare_js_api::Pending>> {
    Some(match d.computed.asked.take() {
        Some((of, _, len, _)) if of == o => Ok(len),
        _ => Err(bare_js_api::Pending::Fill(0)),
    })
}

/// `Host::indexed_item` of the computed declaration `o`.
pub(crate) fn indexed_item<E: Eng>(d: &Dom<E>, o: E::Obj, index: usize) -> Option<Result<crate::eng::Slot<E>, bare_js_api::Pending>> {
    // No declaration has so many names, and the last indexes are the fill steps of other sources.
    let index = index.min(1 << 24);
    Some(match d.computed.asked.take() {
        Some((of, i, _, name)) if of == o && i == index => Ok(name.map_or(crate::eng::Slot::Absent, crate::eng::Slot::Str)),
        _ => Err(bare_js_api::Pending::Fill(index as u32)),
    })
}

/// `Host::fill` of the computed declaration `o`: answer the read at `index` that comes next.
pub(crate) fn fill_index<E: Eng>(d: &Dom<E>, it: &mut E::Vm, o: E::Obj, index: u32) -> R<E, bool> {
    let el = d.computed.objs.borrow().get(&o).copied();
    let Some(el) = el else { return Ok(false) };
    let kind = d.computed.kinds.borrow().get(&o).copied().unwrap_or(0);
    let (len, name) = d.computed_name(it, el, kind, index as usize)?;
    let name = match name {
        Some(n) => match E::kind(d.js_str(it, &n)?) {
            crate::eng::Val::String(s) => Some(s),
            _ => unreachable!("js_str makes a string"),
        },
        None => None,
    };
    *d.computed.asked.borrow_mut() = Some((o, index as usize, len, name));
    Ok(true)
}

// ------------------------------------------------------------------------------------------ GC hooks

pub(crate) fn roots<E: Eng>(d: &Dom<E>, out: &mut Roots<'_, '_, E>) {
    out.extend(d.computed.fixed.borrow().iter().map(|&o| E::obj_raw(o)));
    out.extend(d.computed.asked.borrow().iter().filter_map(|a| a.3).map(|s| E::str_raw(s)));
}

/// The owner `o` (a computed declaration) keeps its element's wrapper alive, and so the element's tree, attached or not.
pub(crate) fn trace_obj<E: Eng>(d: &Dom<E>, o: E::Obj, t: &mut bare_js_api::Tracer<'_, E::Raw>) {
    if let Some(&el) = d.computed.objs.borrow().get(&o)
        && let Some(w) = d.st.borrow().by_node.get(&el)
    {
        t.visit(w);
    }
}

/// The owner `o` is dead: drop its entries.
pub(crate) fn prune_obj<E: Eng>(d: &Dom<E>, o: E::Obj) {
    d.computed.objs.borrow_mut().remove(&o);
    let mut kinds = d.computed.kinds.borrow_mut();
    if !kinds.is_empty() {
        kinds.remove(&o);
    }
}

// ------------------------------------------------------------------------------------------ Browser API

impl<E: Eng> Browser<E> {
    /// Replace the bounds of this module. Call it before scripts run.
    pub fn set_computed_limits(&mut self, l: ComputedLimits) {
        self.dom.computed.lim.set(l);
    }

    pub fn computed_stats(&self) -> ComputedStats {
        let c = &self.dom.computed;
        ComputedStats {
            objects: c.objs.borrow().len(),
            external_sheets: c.ext.borrow().len(),
            external_bytes: c.ext_bytes.get(),
            builds: c.builds.get(),
            computes: c.computes.get(),
            restyles: c.restyles.get(),
            chains: c.chains.get(),
            dropped_sheets: c.dropped.get(),
        }
    }

    /// Supply the text of an external sheet (see the header): `href` is the exact `<link href>` (or `@import`) text, `parts` the
    /// flattened pieces in cascade order, imports first. It replaces an older entry of the same `href`. An empty list means "loaded,
    /// no rules" (use it for a sheet that failed, when the page should go on). Bounded: `computed-external`,
    /// `computed-external-bytes`, `computed-sources`. Nothing changes on an error.
    pub fn set_external_stylesheet(&mut self, href: &str, parts: Vec<SheetPart>) -> R<E, ()> {
        let c = &self.dom.computed;
        let l = c.lim.get();
        let bytes = href.len() + parts.iter().map(|p| p.text.len() + p.layer.as_ref().map_or(0, |s| s.len())).sum::<usize>();
        if parts.len() > l.max_sources || bytes > l.max_sheet_bytes {
            return Err(Fault::Limit(LimitKind::Host("computed-sources")));
        }
        let mut ext = c.ext.borrow_mut();
        let old = ext.get(href).map(|ps| href.len() + ps.iter().map(|p| p.text.len() + p.layer.as_ref().map_or(0, |s| s.len())).sum::<usize>());
        if old.is_none() && ext.len() >= l.max_external {
            return Err(Fault::Limit(LimitKind::Host("computed-external")));
        }
        let total = c.ext_bytes.get() - old.unwrap_or(0) + bytes;
        if total > l.max_external_bytes {
            return Err(Fault::Limit(LimitKind::Host("computed-external-bytes")));
        }
        ext.insert(href.to_string(), parts);
        c.ext_bytes.set(total);
        c.sheet_gen.set(c.sheet_gen.get() + 1);
        Ok(())
    }

    /// Say that the driver loads a sheet that a script adds, after the task that added it, and tells the page with `load` or
    /// `error`. From then on a `<link>` or `@import` that is not supplied is a sheet that is still loading, as in Chrome: it adds no rules
    /// and a read does not stop. Call it when every sheet of the parsed document is supplied. Before it (and for an embedder that
    /// never calls it) a missing sheet is `Unsupported`.
    pub fn set_pending_sheets(&mut self, on: bool) {
        let c = &self.dom.computed;
        // The loader says it after each pass: only a change makes a new plan of the sheets.
        if c.pending_ok.replace(on) != on {
            c.sheet_gen.set(c.sheet_gen.get() + 1);
        }
    }

    /// Forget a supplied sheet: a `<link>` to it is missing again. False when there was none.
    pub fn remove_external_stylesheet(&mut self, href: &str) -> bool {
        let c = &self.dom.computed;
        let mut ext = c.ext.borrow_mut();
        match ext.remove(href) {
            Some(ps) => {
                let n = href.len() + ps.iter().map(|p| p.text.len() + p.layer.as_ref().map_or(0, |s| s.len())).sum::<usize>();
                c.ext_bytes.set(c.ext_bytes.get() - n);
                c.sheet_gen.set(c.sheet_gen.get() + 1);
                true
            }
            None => false,
        }
    }

    /// Whether `getComputedStyle` can read now, or which external sheets are missing. Reads the document, runs no JS, charges no steps.
    /// Source caps are errors. The cascade node cap applies to computed reads, not sheet discovery.
    pub fn style_availability(&self) -> R<E, StyleAvailability> {
        let d = &self.dom;
        let vp = d.plat.s.borrow().viewport;
        let mut doc = d.doc.borrow_mut();
        let p = d.plan(&mut doc, vp, true)?;
        Ok(if p.missing.is_empty() { StyleAvailability::Ready } else { StyleAvailability::MissingExternal { hrefs: p.missing, more: p.more } })
    }
}

// ------------------------------------------------------------------------------------------ arena reclaim (`browser_reclaim.rs`)

/// The nodes that live computed declarations name.
pub(crate) fn held<E: Eng>(d: &Dom<E>, out: &mut Vec<NodeId>) {
    out.extend(d.computed.objs.borrow().values().copied());
}

/// Drop the state of the nodes that the reclaim freed.
pub(crate) fn forget<E: Eng>(d: &Dom<E>, gone: &dyn Fn(NodeId) -> bool) {
    d.computed.bound.borrow_mut().retain(|&n, _| !gone(n));
    d.computed.off.borrow_mut().retain(|&n| !gone(n));
}
