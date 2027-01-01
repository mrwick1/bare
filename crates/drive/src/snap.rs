//! What an agent reads of a live page, as text: an outline of the accessibility tree with refs (`snapshot`), the elements that match a
//! query (`find`), the rendered text (`read`) and the links (`links`). One walk of the DOM with the cascade of the last frame: no layout
//! query per element, so a snapshot of a large page costs a few milliseconds.
//!
//! A ref (`e7`) names an element of the document of now. Its number comes from one counter of the server, so no other document or session
//! gets it: a ref of an older page or of another session fails, and never names another element. It stays the same for the same element
//! across snapshots of one document, and fails as stale after a navigation. A document has an opaque id (`d3`) and a revision (the number
//! of full-page snapshots of it; a revision is a count of observations, not proof that the page was the same between two of them).
//! A diff also lists the refs that left the outline (`removed:`). `*` marks an element that the last snapshot of this document did not show, or showed with another
//! name, value or state. Replies are small on purpose (an agent pays for each character): a link line shows its `href` only when it has
//! no name (`links` has them all), a `diff` snapshot shows only the marked lines and their parents, and tracking parameters are cut from URLs.

use crate::findmodel;
use crate::findrank;
use crate::locate::{Cx, norm};
use crate::ranktext::{self as query, Query};
use bare::control::Handle;
use bare::page::Page;
use bare_css::values::{Keyword, Property, Value as Css};
use bare_html::dom::{NodeData, NodeId};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The next ref number and the next document id of this process: they never repeat, so a ref or a document id of one session is not
/// one of another, and a ref of an older document is not minted again.
static NEXT_REF: AtomicU32 = AtomicU32::new(1);
static NEXT_DOC: AtomicU32 = AtomicU32::new(1);

fn hash<T: Hash + ?Sized>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// What a snapshot showed: each element with a hash of its line, and the hashes of the text lines. `read` holds a hash of each line
/// of the rendered text, so an interactive diff can name the text that changed.
#[derive(Default)]
struct Seen {
    /// The mode of that snapshot: an outline of another mode shows other rows, so it is no baseline for this one.
    mode: Mode,
    els: HashMap<NodeId, u64>,
    text: HashSet<u64>,
    read: HashSet<u64>,
}

/// The most text lines, and the most characters of each, that a diff adds.
const TEXT_LINES: usize = 5;
const TEXT_CHARS: usize = 200;

/// A parameter that only tracks the visitor: it never changes the page that the URL names.
fn tracking(k: &str) -> bool {
    k.starts_with("utm_") || k.starts_with("wmf_") || matches!(k, "fbclid" | "gclid" | "dclid" | "msclkid" | "mc_cid" | "mc_eid" | "_ga" | "_gl" | "igshid" | "yclid" | "ref_src" | "ref_url")
}

/// `url` without tracking parameters.
fn clean_url(url: &str) -> String {
    let (rest, frag) = url.split_once('#').map_or((url, ""), |(a, b)| (a, b));
    let Some((path, query)) = rest.split_once('?') else { return url.to_string() };
    let kept: Vec<&str> = query.split('&').filter(|kv| !tracking(kv.split('=').next().unwrap_or(""))).collect();
    let mut out = path.to_string();
    if !kept.is_empty() {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if url.contains('#') {
        out.push('#');
        out.push_str(frag);
    }
    out
}

/// The refs of one session: those of the document of now, and the range of those of older documents (so an old ref fails as stale).
#[derive(Default)]
pub struct Refs {
    /// The generation of the page that the refs belong to.
    generation: Option<usize>,
    /// The opaque id of that document (`dN`), and the number of full-page snapshots of it.
    doc: u32,
    rev: u32,
    /// The id of the document that this one replaced, until its first snapshot.
    replaced: Option<u32>,
    nodes: HashMap<u32, NodeId>,
    ids: HashMap<NodeId, u32>,
    /// The first and the last ref of this document.
    span: Option<(u32, u32)>,
    /// What the last snapshot showed, for the `*` marks. `None` before the first snapshot of this document.
    last: Option<Seen>,
    /// The first and the last ref of the older documents of the session. Other sessions may have refs inside it: they fail too.
    old: Option<(u32, u32)>,
    /// The refs of the child pages of this document, by frame number, and which frame holds a ref (`within`). A ref has one number
    /// across all frames, so `act ref=e9` needs no frame: `route` finds it.
    kids: HashMap<u32, Refs>,
    owner: HashMap<u32, u32>,
}

impl Refs {
    fn sync(&mut self, generation: usize) {
        if self.generation != Some(generation) {
            let old = match (self.old, self.span) {
                (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
                (a, b) => a.or(b),
            };
            let replaced = self.generation.map(|_| self.doc);
            *self = Refs { generation: Some(generation), doc: NEXT_DOC.fetch_add(1, Relaxed), replaced, old, ..Refs::default() };
        }
    }

    fn mint(&mut self, p: &mut Page, n: NodeId) -> u32 {
        p.pin(n);
        *self.ids.entry(n).or_insert_with(|| {
            let r = NEXT_REF.fetch_add(1, Relaxed);
            self.nodes.insert(r, n);
            self.span = Some((self.span.map_or(r, |s| s.0), r));
            r
        })
    }

    /// The frames, from the top page down, that hold ref `r`. Empty: the page itself, or no such ref.
    pub fn route(&self, r: u32) -> Vec<u32> {
        let (mut path, mut at) = (Vec::new(), self);
        while let Some(&id) = at.owner.get(&r) {
            path.push(id);
            match at.kids.get(&id) {
                Some(k) => at = k,
                None => break,
            }
        }
        path
    }

    /// The line that names the document and its revision.
    fn doc_line(&self) -> String {
        format!("doc: d{} rev {}", self.doc, self.rev)
    }

    /// The element of ref `r`, or why there is none.
    pub fn get(&self, r: u32, generation: usize) -> Result<Handle, String> {
        let here = self.generation == Some(generation);
        if here && let Some(&node) = self.nodes.get(&r) {
            return Ok(Handle { doc: generation, node });
        }
        let inside = |s: Option<(u32, u32)>| s.is_some_and(|(a, b)| (a..=b).contains(&r));
        // Before the sync of a new document, the refs of the old one are still here: they are old.
        if inside(self.old) || (!here && inside(self.span)) {
            Err(format!("e{r} is from an older page (it navigated since), or not from this session: take a new snapshot"))
        } else if here && !self.nodes.is_empty() {
            Err(format!("e{r} is not a ref of this page (it may come from another session): take a snapshot"))
        } else {
            // No ref was ever minted for this document: refs come from snapshot, find, links and read.
            Err(format!("e{r}: no snapshot or find gave refs on this page yet: take a snapshot"))
        }
    }
}

/// The frame path of `s` as slot numbers: `f1` is the first child page of the top page, `f1>f2` is the second child of that child.
pub fn parse_path(s: &str) -> Result<Vec<u32>, String> {
    let bad = || format!("not a frame: {s:?} (use f1, or f1>f2 for a frame in a frame; the iframe line of a snapshot names it)");
    let path = s.trim().split('>').map(|f| f.trim().strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).and_then(|n| n.checked_sub(1)).ok_or_else(bad)).collect::<Result<Vec<u32>, _>>()?;
    Ok(path)
}

/// The frames that a snapshot opens under their iframe line: all of them, or the ones that are named (a frame in a frame needs its
/// path, and the frames above it open too).
#[derive(Clone, Default)]
pub struct Frames {
    pub all: bool,
    pub paths: Vec<String>,
}

impl Frames {
    /// `all`, or paths separated by commas: `f1,f2>f0`.
    pub fn parse(s: &str) -> Result<Frames, String> {
        if s.trim() == "all" {
            return Ok(Frames { all: true, paths: Vec::new() });
        }
        let paths = s.split(',').map(|p| parse_path(p).map(|v| v.iter().map(|n| format!("f{}", n + 1)).collect::<Vec<_>>().join(">"))).collect::<Result<Vec<_>, _>>()?;
        Ok(Frames { all: false, paths })
    }

    fn wants(&self, path: &str) -> bool {
        self.all || self.paths.iter().any(|p| p == path || p.strip_prefix(path).is_some_and(|rest| rest.starts_with('>')))
    }

    fn any(&self) -> bool {
        self.all || !self.paths.is_empty()
    }
}

/// Run `f` on the child page `id` of `p`, with the refs of that child. The refs that `f` mints belong to the child: `Refs::route` finds
/// them, and they are in the range of this document, so an old one fails as stale.
pub fn within<R>(p: &mut Page, refs: &mut Refs, id: u32, f: impl FnOnce(&mut Page, &mut Refs) -> R) -> Result<R, String> {
    refs.sync(p.generation());
    let mut kid = refs.kids.remove(&id).unwrap_or_default();
    let out = p.in_frame(id, |cp| f(cp, &mut kid));
    for &r in kid.nodes.keys().chain(kid.owner.keys()) {
        refs.owner.insert(r, id);
    }
    if let Some((a, b)) = kid.span {
        refs.span = Some(refs.span.map_or((a, b), |(c, d)| (a.min(c), b.max(d))));
    }
    refs.kids.insert(id, kid);
    out.ok_or_else(|| format!("frame f{} has no page that runs: it is loading, its load failed, or it left the document: take a new snapshot", id + 1))
}

/// `within` down a path of frames.
pub fn within_path<R>(p: &mut Page, refs: &mut Refs, path: &[u32], f: &mut dyn FnMut(&mut Page, &mut Refs) -> R) -> Result<R, String> {
    match path.split_first() {
        None => Ok(f(p, refs)),
        Some((&id, rest)) => within(p, refs, id, |cp, crefs| within_path(cp, crefs, rest, f))?,
    }
}

/// The frame path of a call: the one that is named, else the one that holds `r`. Empty: the top page.
pub fn frame_of(p: &mut Page, refs: &Refs, frame: Option<&str>, r: Option<u32>) -> Result<Vec<u32>, String> {
    match (frame, r) {
        (Some(f), _) => parse_path(f),
        // A ref from an older document of the top page is no route: `Refs::get` says why it fails.
        (None, Some(r)) if refs.generation == Some(p.generation()) => Ok(refs.route(r)),
        _ => Ok(Vec::new()),
    }
}

/// Run `f` on the page of a call: the top page, or the frame that the call names (`frame`) or that holds the ref `r`. The top page
/// settles first (the child pages run in its turns).
pub fn scoped<R>(p: &mut Page, refs: &mut Refs, frame: Option<&str>, r: Option<u32>, f: &mut dyn FnMut(&mut Page, &mut Refs) -> R) -> Result<R, String> {
    let path = frame_of(p, refs, frame, r)?;
    if !path.is_empty() {
        settle(p);
    }
    within_path(p, refs, &path, f)
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Mode {
    /// Controls, headings, landmarks, dialogs and alerts.
    #[default]
    Interactive,
    /// Those and the text between them.
    All,
}

/// Roles that an agent acts on.
const CONTROLS: &[&str] = &[
    "button", "link", "textbox", "searchbox", "checkbox", "radio", "combobox", "listbox", "option", "slider", "spinbutton", "switch", "tab",
    "menuitem", "menuitemcheckbox", "menuitemradio", "treeitem", "gridcell", "clickable",
];
/// Roles that give a control its context.
const MARKS: &[&str] = &[
    "heading", "dialog", "alertdialog", "alert", "status", "navigation", "main", "form", "search", "banner", "contentinfo", "complementary",
    "region", "tablist", "menu", "menubar", "tree", "grid", "table", "list", "img", "progressbar", "tabpanel", "log", "iframe",
];
/// Roles whose subtree adds nothing once the line shows their name.
const LEAVES: &[&str] = &[
    "button", "link", "textbox", "searchbox", "checkbox", "radio", "option", "slider", "spinbutton", "switch", "tab", "menuitem",
    "menuitemcheckbox", "menuitemradio", "heading", "img", "progressbar", "iframe",
];

struct Line {
    depth: usize,
    node: NodeId,
    role: &'static str,
    name: String,
    /// Attribute states, filled in the walk.
    flags: Vec<String>,
    /// A table row of plain cells: the parts of each cell. Empty for other lines.
    cells: Vec<Vec<Part>>,
}

/// A part of a cell: its text, or an element that has its own line (the cell shows its ref).
enum Part {
    Text(String),
    El(NodeId),
}

enum Item {
    El(Line),
    Text(usize, String),
}

fn intern(r: &str) -> &'static str {
    // The first letter rejects most of the names before the compare.
    let Some(first) = r.bytes().next().map(|b| b.to_ascii_lowercase()) else { return "generic" };
    CONTROLS.iter().chain(MARKS).chain(["paragraph", "listitem", "cell", "row", "columnheader", "rowheader", "group", "article"].iter()).find(|x| x.as_bytes()[0] == first && x.eq_ignore_ascii_case(r)).copied().unwrap_or("generic")
}

/// The DOM events that make an element clickable for a user.
const CLICKS: &[&str] = &["click", "mousedown", "mouseup", "pointerdown", "pointerup", "touchstart"];

/// The role that a snapshot shows for `n`, with the roles that `locate` does not give. `clicks`: the nodes with a click listener.
fn role_of(cx: &Cx, n: NodeId, clicks: &HashSet<NodeId>) -> Option<&'static str> {
    if let Some(r) = cx.role(n) {
        return Some(intern(r));
    }
    match cx.tag(n) {
        "iframe" => Some("iframe"),
        "summary" => Some("button"),
        "section" if cx.attr(n, "aria-label").is_some() || cx.attr(n, "aria-labelledby").is_some() => Some("region"),
        "search" => Some("search"),
        _ if cx.attr(n, "contenteditable").is_some_and(|v| v != "false") => Some("textbox"),
        // A focusable element with no role: a custom control (a `div` with a click handler and a tabindex).
        _ if cx.attr(n, "tabindex").and_then(|t| t.trim().parse::<i32>().ok()).is_some_and(|t| t >= 0) => Some("clickable"),
        // A script listens for clicks on it: what a user clicks, though the page gave it no role.
        _ if clicks.contains(&n) || cx.attr(n, "onclick").is_some() => Some("clickable"),
        // The top of a subtree with a pointer cursor: React and others listen on the document root, so the element has no listener of its own.
        _ if pointer(cx, n) && !cx.doc.parent_or_host(n).is_some_and(|p| pointer(cx, p)) => Some("clickable"),
        _ => None,
    }
}

/// Does an element below `n` (in the flat tree) have the role of a control and a name?
/// A control with no name (the `#` anchor icon of a docs heading) does not count: its line would cost tokens and tell nothing.
fn holds_control(cx: &Cx, n: NodeId) -> bool {
    let mut stack: Vec<NodeId> = cx.doc.flat_children(n).collect();
    while let Some(c) = stack.pop() {
        if !matches!(cx.doc.data(c), NodeData::Element { .. }) || !cx.boxed(c) {
            continue;
        }
        if cx.role(c).is_some_and(|r| CONTROLS.contains(&intern(r))) && !cx.name(c).is_empty() {
            return true;
        }
        stack.extend(cx.doc.flat_children(c));
    }
    false
}

fn vis_hidden(cx: &Cx, n: NodeId) -> bool {
    matches!(cx.styles.style(n).map(|s| s.get(Property::Visibility)), Some(Css::Keyword(Keyword::Hidden | Keyword::Collapse)))
}

/// The most options that a select line lists: a country list has about 250, and `act select` takes any label.
const OPTIONS: usize = 25;

/// The option labels of a `<select>` (also those in an `<optgroup>`), as one flag: `options: "a" | "b"`. `act select` takes a label.
/// The options have no box, so the walk does not show them.
fn select_options(cx: &Cx, n: NodeId, f: &mut Vec<String>) {
    let mut labels = Vec::new();
    let mut count = 0;
    for c in cx.doc.children(n) {
        let group: Vec<NodeId> = if cx.tag(c) == "optgroup" { cx.doc.children(c).collect() } else { vec![c] };
        for o in group.into_iter().filter(|&o| cx.tag(o) == "option") {
            count += 1;
            if labels.len() < OPTIONS {
                let l = cx.attr(o, "label").map(norm).filter(|l| !l.is_empty()).unwrap_or_else(|| norm(&cx.text(o)));
                labels.push(format!("{:?}", short(&l, 80)));
            }
        }
    }
    if labels.is_empty() {
        return;
    }
    let more = if count > labels.len() { format!(" | … {} more", count - labels.len()) } else { String::new() };
    f.push(format!("options: {}{more}", labels.join(" | ")));
}

fn pointer(cx: &Cx, n: NodeId) -> bool {
    cx.styles.style(n).is_some_and(|s| matches!(s.get(Property::Cursor), Css::Keyword(Keyword::Pointer)))
}

fn inline(cx: &Cx, n: NodeId) -> bool {
    cx.styles.style(n).is_some_and(|s| matches!(s.get(Property::Display), Css::Keyword(Keyword::Inline | Keyword::InlineBlock | Keyword::InlineFlex)))
}

/// The attribute states of a line: what `aria-*` and HTML attributes say. The live states (value, checked, focus) come later.
fn flags(cx: &Cx, n: NodeId, role: &str, href: bool) -> Vec<String> {
    let mut f = Vec::new();
    let a = |k| cx.attr(n, k);
    if role == "heading" {
        let lvl = a("aria-level").map(str::to_string).or_else(|| cx.tag(n).strip_prefix('h').filter(|d| d.len() == 1).map(str::to_string));
        if let Some(l) = lvl {
            f.push(format!("h{l}"));
        }
    }
    for (k, on) in [("aria-expanded", "expanded"), ("aria-selected", "selected"), ("aria-pressed", "pressed"), ("aria-current", "current")] {
        match a(k) {
            Some("true") => f.push(on.into()),
            Some("false") if k == "aria-expanded" => f.push("collapsed".into()),
            Some(v) if k == "aria-current" && v != "false" => f.push(on.into()),
            _ => {}
        }
    }
    if a("required").is_some() || a("aria-required") == Some("true") {
        f.push("required".into());
    }
    if a("readonly").is_some() || a("aria-readonly") == Some("true") {
        f.push("readonly".into());
    }
    if a("aria-invalid").is_some_and(|v| v != "false") {
        f.push("invalid".into());
    }
    if role == "link"
        && href
        && let Some(h) = a("href")
    {
        f.push(format!("href={}", short(&clean_url(h), 80)));
    }
    if cx.tag(n) == "input" && matches!(cx.input_type(n).as_str(), "email" | "password" | "tel" | "url" | "number" | "date" | "search" | "time" | "datetime-local" | "month" | "week") {
        f.push(cx.input_type(n));
    }
    f
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() > max { s.chars().take(max).collect::<String>() + "…" } else { s.to_string() }
}

/// The walk: elements with a shown role, and in `All` mode the text runs between them.
fn walk(cx: &Cx, root: NodeId, mode: Mode, clicks: &HashSet<NodeId>, out: &mut Vec<Item>) {
    let mut text = String::new();
    let flush = |text: &mut String, depth: usize, out: &mut Vec<Item>| {
        let t = norm(text);
        text.clear();
        if !t.is_empty() {
            out.push(Item::Text(depth, short(&t, 400)));
        }
    };
    // (node, depth, leaving): a node is visited when entered and, for a block, again when left to end its text run.
    let mut stack = vec![(root, 0usize, false)];
    while let Some((n, depth, leaving)) = stack.pop() {
        if leaving {
            flush(&mut text, depth, out);
            continue;
        }
        match cx.doc.data(n) {
            NodeData::Text(span) => {
                // `visibility: hidden` inherits, and a child may set `visible` again: the parent's style says if the text shows.
                if mode == Mode::All && !cx.doc.flat_parent(n).is_some_and(|p| vis_hidden(cx, p)) {
                    text.push_str(cx.doc.text(*span));
                    text.push(' ');
                }
                continue;
            }
            NodeData::Element { .. } | NodeData::Document | NodeData::ShadowRoot => {}
            _ => continue,
        }
        let el = matches!(cx.doc.data(n), NodeData::Element { .. });
        if el {
            if !cx.boxed(n) || cx.attr(n, "aria-hidden").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")) {
                continue;
            }
            if matches!(cx.tag(n), "head" | "script" | "style" | "template" | "noscript") {
                continue;
            }
        }
        let shown = el && !vis_hidden(cx, n);
        let role = if shown { role_of(cx, n, clicks) } else { None };
        let keep = role.is_some_and(|r| CONTROLS.contains(&r) || MARKS.contains(&r) || (mode == Mode::All && !matches!(r, "list" | "generic")));
        let block = el && !inline(cx, n);
        if keep || block {
            flush(&mut text, depth, out);
        }
        let mut inner = depth;
        if keep {
            let r = role.expect("kept");
            let mut name = cx.name(n);
            if name.is_empty() && (r == "clickable" || cx.tag(n) == "summary") {
                name = short(&norm(&cx.text(n)), 80);
            }
            // A live region says its message: the agent must see an error or a toast without a second read.
            if name.is_empty() && r == "iframe" {
                name = cx.attr(n, "title").or_else(|| cx.attr(n, "src")).map(norm).unwrap_or_default();
            }
            if name.is_empty() && matches!(r, "alert" | "status" | "log") {
                name = short(&norm(&cx.text(n)), 200);
            }
            // A plain block with no name is noise: its text follows as text lines.
            // An empty cell stays: a row line shows it, so the cells keep their columns.
            let skip = matches!(r, "paragraph" | "listitem" | "row" | "group" | "article") && name.is_empty();
            if !skip {
                // `links` has the href of each link: a line shows it only when the name cannot tell the link apart.
                let mut f = flags(cx, n, r, name.is_empty());
                if cx.tag(n) == "select" {
                    select_options(cx, n, &mut f);
                }
                out.push(Item::El(Line { depth, node: n, role: r, name: short(&name, 200), flags: f, cells: Vec::new() }));
                inner = depth + 1;
            }
            // A heading that holds a link (an issue title on GitHub) shows the link: the agent clicks it or takes its URL.
            if LEAVES.contains(&r) && !(r == "heading" && holds_control(cx, n)) {
                continue;
            }
        }
        if block {
            stack.push((n, inner, true));
        }
        // The flat tree: a shadow host shows its shadow tree, and a `<slot>` shows the light children that it takes.
        let first = stack.len();
        // A closed `<details>` shows its summary only.
        let closed = el && cx.tag(n) == "details" && cx.attr(n, "open").is_none();
        stack.extend(cx.doc.flat_children(n).filter(|&c| !closed || cx.tag(c) == "summary").map(|c| (c, inner, false)));
        stack[first..].reverse();
    }
    flush(&mut text, 0, out);
    rows(out);
    // A custom control that holds other lines says what it holds in them: its own copy of their text only costs tokens.
    for i in 0..out.len().saturating_sub(1) {
        let d = match &out[i + 1] {
            Item::El(l) => l.depth,
            Item::Text(d, _) => *d,
        };
        let (inner, text) = match &out[i + 1] {
            Item::El(l) => (l.name.clone(), None),
            Item::Text(_, t) => (String::new(), Some(t.clone())),
        };
        // A row or a cell takes its name from its text: the lines below it say that text. A name of `aria-label` stays. A cell that
        // holds only its text keeps the name, and the text line goes (below).
        let from_text = |l: &Line| matches!(l.role, "row" | "cell" | "columnheader" | "rowheader") && cx.attr(l.node, "aria-label").is_none() && cx.attr(l.node, "aria-labelledby").is_none() && text.as_ref() != Some(&l.name);
        if let Item::El(l) = &mut out[i]
            && d > l.depth
            && (l.role == "clickable" || (l.role == "heading" && l.name == inner) || from_text(l))
        {
            l.name.clear();
        }
    }
    // A `clickable` with no name, no state and no line below it tells the agent nothing.
    let at = |i: usize| match &out[i] {
        Item::El(l) => l.depth,
        Item::Text(d, _) => *d,
    };
    let blank = |i: usize| matches!(&out[i], Item::El(l) if l.role == "clickable" && l.name.is_empty() && l.flags.is_empty() && (i + 1 == out.len() || at(i + 1) <= l.depth));
    // A text run that only repeats the name of the element next to it (the text of a `<label>`) adds nothing.
    let named = |i: usize, t: &str| matches!(out.get(i), Some(Item::El(l)) if l.name == t);
    let keep: Vec<bool> = (0..out.len()).map(|i| match &out[i] {
        Item::El(_) => !blank(i),
        Item::Text(_, t) => !named(i.wrapping_sub(1), t) && !named(i + 1, t),
    }).collect();
    let mut keep = keep.into_iter();
    out.retain(|_| keep.next() == Some(true));
}

/// Make each table row of plain cells one line: `row: 1 | [e3] | $3.99`. A cell shows its text and the refs of the elements in it;
/// those elements follow on their own lines, one level up. The row and column relation stays, and the text of a cell is said once. A
/// row that holds another row (a layout table) keeps its lines.
fn rows(out: &mut Vec<Item>) {
    let depth = |it: &Item| match it {
        Item::El(l) => l.depth,
        Item::Text(d, _) => *d,
    };
    let mut items = std::mem::take(out).into_iter().peekable();
    while let Some(mut it) = items.next() {
        let Item::El(row) = &mut it else {
            out.push(it);
            continue;
        };
        if row.role != "row" {
            out.push(it);
            continue;
        }
        let d = row.depth;
        let mut sub = Vec::new();
        while let Some(x) = items.next_if(|x| depth(x) > d) {
            sub.push(x);
        }
        let cell = |x: &Item| matches!(x, Item::El(l) if l.depth == d + 1 && matches!(l.role, "cell" | "columnheader" | "rowheader"));
        let plain = sub.first().is_some_and(cell) && sub.iter().all(|x| depth(x) > d + 1 || cell(x)) && !sub.iter().any(|x| matches!(x, Item::El(l) if l.role == "row"));
        if !plain {
            out.push(it);
            out.extend(sub);
            continue;
        }
        row.name.clear();
        let (mut kept, mut fresh) = (Vec::new(), false);
        for x in sub {
            match x {
                // The name of a cell stands for it until its first part: a cell with no line below it (a name of `aria-label`) shows its name.
                Item::El(c) if c.depth == d + 1 => {
                    row.cells.push(if c.name.is_empty() { Vec::new() } else { vec![Part::Text(c.name)] });
                    fresh = true;
                }
                x => {
                    let Some(parts) = row.cells.last_mut() else { continue };
                    if std::mem::take(&mut fresh) {
                        parts.clear();
                    }
                    match x {
                        Item::Text(_, t) => parts.push(Part::Text(t)),
                        Item::El(mut l) => {
                            parts.push(Part::El(l.node));
                            l.depth -= 1;
                            kept.push(Item::El(l));
                        }
                    }
                }
            }
        }
        out.push(it);
        out.extend(kept);
    }
}

/// A request without a reply for this long, that also held a settle for its 2 s, does not hold the next one.
const STUCK: std::time::Duration = std::time::Duration::from_secs(5);

/// Settle the page before a read: the document loaded, and the tasks that are due now run. It returns as soon as the page is quiet: no
/// task ran, no timer is due within 20 ms and no `fetch` is open. A picture on its way is not work for a read (the 4 ms poll that it
/// asks for is not a reason to wait). A page that waits for a reply (a script that sets a role or fills a list after a `fetch`) gets
/// up to 2 s; otherwise the bound is 300 ms, so a busy page still answers.
///
/// A wait belongs to what is waited for, not to the call (`Page::patience`). A request that held a settle for its 2 s and is older than
/// `STUCK` does not hold the next one: a new request does, with a 2 s of its own. (A reply after 3 s still shows in the second read.) Timers that held a settle for its 300 ms do not hold the next one, until an
/// action or a new timer (or port) changes the page: a loop of short timers never ends, and the page can change in each of its runs.
/// An animation frame loop that held a settle for its 300 ms is known by the changes that it makes in a frame. After an action it holds
/// the settle for two frames, and longer while it changes more than that: the answer to the action runs through the loop.
pub fn settle(p: &mut Page) {
    // A child page runs in the turns of its parent: the caller settled the top page.
    if !p.frame_path().is_empty() {
        return;
    }
    let _ = p.wait_load_call(std::time::Duration::from_secs(10));
    let doc = p.generation();
    if p.patience.doc != doc {
        p.patience = bare::page::Patience { doc, acts: p.patience.acts, ..Default::default() };
    }
    // Since when only timers hold this settle: they get 300 ms of their own before the next settle skips them.
    let mut timers_from = std::time::Instant::now();
    let (start, (fetches, looped, acts)) = (std::time::Instant::now(), (p.patience.fetches, p.patience.looped, p.patience.acts));
    let (frames, ran) = (p.patience.frames, p.browser().map_or(0, |b| b.frame_level().0));
    let mut level = None;
    loop {
        let (more, next) = p.tick();
        let now = std::time::Instant::now();
        // Loader work that can run now, or a task due within 20 ms, holds the settle. A quiet loop (an animation frame loop or an
        // interval that changes nothing) does not: the engine's settle rule skips it, so a tick that ran it is no reason to go on.
        let (fetching, due, state) = p.browser().map_or((false, more, None), |b| {
            let sched = b.sched_stats();
            let state = (acts, sched.timers, sched.ports);
            // Old requests that had their 2 s are not waited for; a request that came after them is.
            let had = fetches.and_then(|t| Some(t.min(now.checked_sub(STUCK)?)));
            let fetching = had.map_or_else(|| b.pending_fetches(), |t| b.fetches_since(t)) > 0;
            let (runs, last) = b.frame_level();
            level = last;
            let known = frames.filter(|f| f.1 == acts || runs >= ran + 2).map(|f| f.0);
            let timers = looped != Some(state) && b.blocks_settle_known(b.now() + 20.0, known);
            (fetching, b.live_work() == Some(true) || timers, Some(state))
        });
        if fetching {
            timers_from = now;
        }
        let over = now.duration_since(start) > std::time::Duration::from_millis(if fetching { 2000 } else { 300 });
        if (!fetching && !due) || crate::run::cancelled() || over {
            let over = over && (fetching || due);
            if !crate::run::cancelled() {
                // The limit ended the wait: its cause has had its patience. Any other verdict of timers is kept while the page is as it was.
                p.patience.fetches = if over && fetching { Some(start) } else { fetches };
                let waited = over && !fetching && now.duration_since(timers_from) > std::time::Duration::from_millis(300);
                p.patience.frames = match (frames, level) {
                    (f, Some(l)) if waited => Some((f.map_or(l, |f| f.0.max(l)), acts)),
                    (Some(f), _) if !over => Some((f.0, acts)),
                    (f, _) => f,
                };
                p.patience.looped = if waited { state } else { looped.filter(|l| Some(*l) == state) };
            }
            break;
        }
        // No next time: the page stopped, but a `fetch` is still open (or a timer is due). Wait 5 ms, so the loop does not spin.
        if !more {
            let wait = next.map_or(std::time::Duration::from_millis(5), |t| t.saturating_duration_since(now));
            p.pause(wait.min(std::time::Duration::from_millis(20)));
        }
    }
}

fn header(p: &mut Page, refs: &Refs) -> String {
    let url = p.url().unwrap_or_default();
    let title = crate::locate::title(p).unwrap_or_default();
    format!("url: {}\ntitle: {}\n{}\n", crate::run::safe_url(&url), norm(&title), refs.doc_line())
}

/// The first and the last ref of `lines`, as `eA–eB`, or `""` when none has a ref.
fn ref_span(lines: &[String]) -> String {
    let num = |l: &String| l.find("[e").and_then(|i| l[i + 2..].split(']').next()).map(str::to_string);
    match (lines.iter().find_map(num), lines.iter().rev().find_map(num)) {
        (Some(a), Some(b)) => format!(" (e{a}–e{b})"),
        _ => String::new(),
    }
}

/// Keep `max` characters: 80 % from the top and 20 % from the end, cut at line ends. A line says what was cut, with the refs that the
/// cut lines hold (they stay valid). With `page` (snapshot), the lines before `offset` are skipped and the end is not kept: the call
/// pages forward, and the cut line gives the `offset` of the next page. It also gives, for each input line, whether the text shows it.
fn budget(lines: Vec<String>, max: usize, page: Option<usize>) -> (String, Vec<bool>) {
    let all = lines.len();
    let off = page.unwrap_or(0).min(all);
    let mut shown = vec![false; all];
    let lines = &lines[off..];
    let total: usize = lines.iter().map(|l| l.len() + 1).sum();
    if total <= max {
        shown[off..].fill(true);
        return (lines.join("\n"), shown);
    }
    // The cut line counts too: room for its longest form (all lines cut, the widest refs) comes off `max`.
    // `root`: the ref of the row that holds the first cut line, as `snapshot root=eN`, which gives that part with its own budget.
    let how = |next: usize, root: Option<&str>| match page {
        Some(_) => root.map_or(format!("snapshot offset={next}"), |r| format!("snapshot root=e{r}, or snapshot offset={next}")),
        None => "pass a larger max_chars".into(),
    };
    let room = max.saturating_sub(format!("\n… {} lines cut{}; use {} …", lines.len(), ref_span(lines), how(off + lines.len(), Some("4294967295"))).len());
    let keep = if off > 0 { room } else { room * 4 / 5 };
    let (mut head, mut used) = (Vec::new(), 0);
    for l in lines {
        if used + l.len() + 1 > keep {
            break;
        }
        used += l.len() + 1;
        head.push(l.as_str());
    }
    let (mut tail, mut used_t) = (Vec::new(), 0);
    if off == 0 {
        for l in lines[head.len()..].iter().rev() {
            if used_t + l.len() + 1 > room / 5 {
                break;
            }
            used_t += l.len() + 1;
            tail.push(l.as_str());
        }
        tail.reverse();
    }
    let cut = lines.len() - head.len() - tail.len();
    let span = ref_span(&lines[head.len()..lines.len() - tail.len()]);
    shown[off..off + head.len()].fill(true);
    shown[all - tail.len()..].fill(true);
    let indent = |l: &str| l.len() - l.trim_start().len();
    let first = &lines[head.len()];
    let holder = lines[..head.len()].iter().rev().find(|l| indent(l) < indent(first) && l.contains("[e")).and_then(|l| l.split_once("[e")).and_then(|(_, t)| t.split(']').next());
    let mut out = format!("{}\n… {cut} lines cut{span}; use {} …", head.join("\n"), how(off + head.len(), holder));
    if !tail.is_empty() {
        out.push('\n');
        out.push_str(&tail.join("\n"));
    }
    (out, shown)
}

/// The value, checked and focus states, which live in the page, not in attributes. `focus`: the focused element of the page.
fn live(p: &mut Page, h: Handle, focus: Option<Handle>, role: &str, flags: &mut Vec<String>) -> Option<String> {
    if matches!(role, "checkbox" | "radio" | "switch" | "menuitemcheckbox" | "menuitemradio") && p.checked(h) {
        flags.push("checked".into());
    }
    if CONTROLS.contains(&role) && p.disabled(h) {
        flags.push("disabled".into());
    }
    if focus == Some(h) {
        flags.push("focused".into());
    }
    if !matches!(role, "textbox" | "searchbox" | "combobox" | "spinbutton" | "slider" | "listbox") {
        return None;
    }
    if let Some(labels) = p.selected_labels(h) {
        return Some(short(&labels.join(", "), 200));
    }
    let v = p.value(h)?;
    if p.is_password(h) {
        return Some(if v.is_empty() { String::new() } else { "••••".into() });
    }
    Some(short(&v, 200))
}

/// One output line, before the marks: its depth, its text (with no indent) and whether the last snapshot did not show it as it is.
struct Row {
    depth: usize,
    text: String,
    changed: bool,
    /// The element of the row; `None` for a text run.
    node: Option<NodeId>,
}

fn indent(d: usize) -> &'static str {
    &"                                                                "[..d.min(64)]
}

impl Row {
    fn render(&self, mark: bool) -> String {
        let m = if mark && self.changed && self.node.is_some() { "*" } else { "" };
        format!("{}{m}{}", indent(self.depth), self.text)
    }
}

/// `seen`: what the last snapshot showed. Text runs are never marked; `diff` keeps them if they are new.
fn format(p: &mut Page, refs: &mut Refs, items: Vec<Item>, seen: Option<&Seen>) -> Vec<Row> {
    let doc = p.generation();
    let controls: Vec<NodeId> = items.iter().filter_map(|i| if let Item::El(l) = i { Some(l).filter(|l| CONTROLS.contains(&l.role) && l.role != "link").map(|l| l.node) } else { None }).collect();
    // A link below the fold needs no state: `act` scrolls to it, and a page has many such links (85 on github.com, 12 % of its outline).
    let off = p.offscreen(&controls);
    let focus = p.active();
    let mut rows = Vec::with_capacity(items.len());
    for it in items {
        match it {
            Item::Text(depth, t) => {
                let text = format!("{t:?}");
                let changed = seen.is_some_and(|s| !s.text.contains(&hash(&text)));
                rows.push(Row { depth, text, changed, node: None });
            }
            Item::El(mut l) => {
                let h = Handle { doc, node: l.node };
                let value = live(p, h, focus, l.role, &mut l.flags);
                if l.role == "iframe" && let Some((_, state, path)) = p.frame_of(l.node) {
                    l.flags.push(format!("frame={path}"));
                    if state != "loaded" {
                        l.flags.push(state.into());
                    }
                }
                if off.contains(&l.node) {
                    l.flags.push("offscreen".into());
                }
                let mut s = String::with_capacity(48);
                // A plain table row has no ref: an agent acts on its cells' elements, which have their own.
                if l.cells.is_empty() {
                    let _ = write!(s, "[e{}] ", refs.mint(p, l.node));
                }
                s.push_str(l.role);
                for (k, parts) in l.cells.iter().enumerate() {
                    s.push_str(if k == 0 { ":" } else { " |" });
                    for part in parts {
                        let _ = match part {
                            Part::Text(t) => cell_text(&mut s, t),
                            Part::El(n) => write!(s, " [e{}]", refs.mint(p, *n)),
                        };
                    }
                }
                if !l.name.is_empty() {
                    let _ = write!(s, " {:?}", l.name);
                }
                if let Some(v) = value.filter(|v| !v.is_empty()) {
                    let _ = write!(s, " = {v:?}");
                }
                if !l.flags.is_empty() {
                    let _ = write!(s, " ({})", l.flags.join(", "));
                }
                let changed = seen.is_some_and(|p| p.els.get(&l.node) != Some(&hash(&s)));
                rows.push(Row { depth: l.depth, text: s, changed, node: Some(l.node) });
            }
        }
    }
    rows
}

/// The ref number of an element row.
fn row_ref(r: &Row) -> Option<&str> {
    r.text.strip_prefix("[e")?.split(']').next()
}

/// The name of an element row with its quotes, cut to `max` characters, or `None` when it has none.
fn row_name(r: &Row, max: usize) -> Option<String> {
    let t = r.text.split_once("] ")?.1;
    let start = t.find('"')?;
    let mut end = start + 1;
    let mut esc = false;
    for (i, c) in t[start + 1..].char_indices() {
        match (esc, c) {
            (true, _) => esc = false,
            (false, '\\') => esc = true,
            (false, '"') => {
                end = start + 1 + i + 1;
                break;
            }
            _ => {}
        }
    }
    let name = &t[start..end];
    Some(if name.chars().count() > max { format!("{}…\"", name.chars().take(max - 2).collect::<String>().trim_end_matches('\\')) } else { name.to_string() })
}

/// `[e7] role "name"` of an element row: what an agent needs to act on it.
fn row_label(r: &Row) -> String {
    let name = row_name(r, 30).map(|n| format!(" {n}")).unwrap_or_default();
    format!("[e{}] {}{name}", row_ref(r).unwrap_or_default(), row_role(r).unwrap_or_default())
}

/// The card of a new document, from the rows of its outline: the readiness, the landmarks, the first headings, the forms and the dialogs
/// with their fields, and the counts of links and buttons. Each ref in it was minted with the outline, so it works in an `act` at once.
fn nav_card(rows: &[Row], loading: bool) -> String {
    const HEADINGS: usize = 4;
    const FIELDS: usize = 4;
    const BOXES: usize = 2;
    let roles: Vec<&str> = rows.iter().map(|r| row_role(r).unwrap_or("")).collect();
    let mut out = String::from(if loading { "loading" } else { "ready" });
    let mut marks: Vec<(&str, usize)> = Vec::new();
    for role in roles.iter().filter(|r| matches!(**r, "banner" | "navigation" | "main" | "contentinfo" | "complementary" | "region")) {
        match marks.iter_mut().find(|m| m.0 == *role) {
            Some(m) => m.1 += 1,
            None => marks.push((role, 1)),
        }
    }
    if !marks.is_empty() {
        let list: Vec<String> = marks.iter().map(|(r, n)| if *n > 1 { format!("{r} x{n}") } else { r.to_string() }).collect();
        let _ = write!(out, "\nlandmarks: {}", list.join(", "));
    }
    let heads: Vec<String> = rows.iter().zip(&roles).filter(|(_, r)| **r == "heading").filter_map(|(r, _)| row_name(r, 40)).collect();
    if !heads.is_empty() {
        let _ = write!(out, "\nheadings: {}", heads.iter().take(HEADINGS).cloned().collect::<Vec<_>>().join(", "));
        if heads.len() > HEADINGS {
            let _ = write!(out, " (+{} more)", heads.len() - HEADINGS);
        }
    }
    let count = |role: &str| roles.iter().filter(|r| **r == role).count();
    let counts: Vec<String> = [("links", count("link")), ("buttons", count("button"))].iter().filter(|c| c.1 > 0).map(|(n, c)| format!("{n} {c}")).collect();
    if !counts.is_empty() {
        let _ = write!(out, "\ncounts: {}", counts.join(", "));
    }
    // A form or a dialog, with the controls below it.
    let boxes: Vec<usize> = (0..rows.len()).filter(|&i| matches!(roles[i], "form" | "search" | "dialog" | "alertdialog")).collect();
    for &i in boxes.iter().take(BOXES * 2) {
        let fields: Vec<String> = (i + 1..rows.len())
            .take_while(|&j| rows[j].depth > rows[i].depth)
            .filter(|&j| matches!(roles[j], "textbox" | "searchbox" | "combobox" | "checkbox" | "radio" | "switch" | "spinbutton" | "slider" | "listbox" | "button"))
            .map(|j| row_label(&rows[j]))
            .collect();
        let more = if fields.len() > FIELDS { format!(", +{} more", fields.len() - FIELDS) } else { String::new() };
        let sep = if fields.is_empty() { "" } else { ": " };
        let _ = write!(out, "\n{}{sep}{}{more}", row_label(&rows[i]), fields.iter().take(FIELDS).cloned().collect::<Vec<_>>().join(", "));
    }
    out.push_str("\nsnapshot for the full outline");
    out
}

/// The fewest consecutive sibling links that the default outline folds into one line.
const FOLD: usize = 8;

/// The lines of the full outline, and the rows that each line stands for. With `fold`, a run of `FOLD` or more links that share a
/// depth and have a row with a ref above them (its `root`) becomes one line: `links x576 (first 3: "A", "B", "C") -> snapshot root=e910`.
/// The refs of the folded links are minted, so they stay valid. A link that changed since the last snapshot is not in a run: it shows
/// as its own line, with its `*`. A run with no `root`, or with fewer than `FOLD` links, stays in the outline row by row.
fn outline(rows: &[Row], mark: bool, fold: bool) -> (Vec<String>, Vec<std::ops::Range<usize>>) {
    let link = |r: &Row| {
        #[cfg(test)]
        WORK.with(|w| w.set(w.get() + 1));
        r.node.is_some() && !(mark && r.changed) && r.text.split_once("] ").is_some_and(|(_, t)| t.starts_with("link"))
    };
    let (mut lines, mut spans) = (Vec::with_capacity(rows.len()), Vec::with_capacity(rows.len()));
    // The rows before `i` that no later row of their depth or lower hides: the nearest one of a lower depth than a row is the last one here.
    let mut above: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let mut end = i + 1;
        if fold && link(&rows[i]) {
            while end < rows.len() && rows[end].depth == rows[i].depth && link(&rows[end]) {
                end += 1;
            }
        }
        while above.last().is_some_and(|&a| {
            #[cfg(test)]
            WORK.with(|w| w.set(w.get() + 1));
            rows[a].depth >= rows[i].depth
        }) {
            above.pop();
        }
        let root = (end - i >= FOLD).then(|| above.last().and_then(|&a| rows[a].text.strip_prefix("[e")).and_then(|t| t.split(']').next())).flatten();
        if let Some(root) = root {
            let first: Vec<&str> = rows[i..i + 3].iter().map(|r| r.text.split_once(" \"").map_or("\"\"", |(_, n)| n)).collect();
            lines.push(format!("{}links x{} (first 3: {}) -> snapshot root=e{root}", indent(rows[i].depth), end - i, first.iter().map(|n| format!("\"{n}")).collect::<Vec<_>>().join(", ")));
            spans.push(i..end);
        } else {
            // Every row of the run has the same `root` (the rows before it, none of a lower depth): none can be folded.
            lines.extend(rows[i..end].iter().map(|r| r.render(mark)));
            spans.extend((i..end).map(|j| j..j + 1));
        }
        above.push(end - 1);
        i = end;
    }
    (lines, spans)
}

// The count of the steps of `outline`, for its test: it must grow in step with the rows.
#[cfg(test)]
thread_local! {
    static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Only the changed rows, each after the rows that hold it (the nearest row of each lower depth before it): the index of each row and its line.
fn diff(rows: &[Row]) -> (Vec<usize>, Vec<String>) {
    let mut keep = vec![false; rows.len()];
    // The rows that hold row `i`, the outermost first.
    let mut above: Vec<usize> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        while above.last().is_some_and(|&a| rows[a].depth >= row.depth) {
            above.pop();
        }
        above.push(i);
        if row.changed {
            // The rows that hold a kept row are kept.
            above.iter().rev().take_while(|&&a| !std::mem::replace(&mut keep[a], true)).for_each(drop);
        }
    }
    let idx: Vec<usize> = (0..rows.len()).filter(|&i| keep[i]).collect();
    let lines = idx.iter().map(|&i| rows[i].render(true)).collect();
    (idx, lines)
}

/// The strings that `lines` show in quotes, as they are there (with their escapes). A quote in a string starts one too: `{t:?}` is in a line
/// when, and only when, its part between the quotes is one of these.
fn quoted(lines: &[String]) -> HashSet<&str> {
    let mut out = HashSet::new();
    for line in lines {
        for (start, _) in line.match_indices('"') {
            let (rest, mut escaped) = (&line[start + 1..], false);
            let end = rest.bytes().position(|b| {
                let end = b == b'"' && !escaped;
                escaped = b == b'\\' && !escaped;
                end
            });
            out.extend(end.map(|end| &rest[..end]));
        }
    }
    out
}

/// The most rows of one run of new sibling elements with the same role that a diff lists. One line counts the others.
/// A changed element that the last snapshot showed is always listed.
const RUN: usize = 10;

/// The text of a table cell, bare: `| $3.99 |`. Text that could read as a cell border, a ref or a quote, or that is empty, is quoted.
fn cell_text(s: &mut String, t: &str) -> std::fmt::Result {
    if t.is_empty() || t.contains(['|', '[', '"', '\\']) || t.trim() != t || t.chars().any(char::is_control) { write!(s, " {t:?}") } else { write!(s, " {t}") }
}

/// The role word of a row: `option` in `[e4] option "x"`, `row` in `row: 1 | 2`.
fn row_role(r: &Row) -> Option<&str> {
    r.node?;
    let t = if r.text.starts_with("[e") { r.text.split_once("] ")?.1 } else { r.text.as_str() };
    t.split([' ', ':']).next()
}

/// Cut each run of more than `RUN` new sibling rows with the same role (the options of a dropdown that opened) to its first `RUN`
/// rows and one line that counts the rest. `new` says that a row is an element that the last snapshot did not show. Gives, for each
/// line, the rows that it stands for.
fn collapse(rows: &[Row], idx: Vec<usize>, lines: Vec<String>, new: impl Fn(&Row) -> bool) -> (Vec<Vec<usize>>, Vec<String>) {
    let (mut groups, mut out) = (Vec::new(), Vec::new());
    let mut k = 0;
    while k < idx.len() {
        let first = &rows[idx[k]];
        let mut end = k + 1;
        if new(first) && row_role(first).is_some() {
            while end < idx.len() && new(&rows[idx[end]]) && rows[idx[end]].depth == first.depth && row_role(&rows[idx[end]]) == row_role(first) {
                end += 1;
            }
        }
        let keep = if end - k > RUN { k + RUN } else { end };
        for j in k..keep {
            groups.push(vec![idx[j]]);
            out.push(lines[j].clone());
        }
        if keep < end {
            let rest: Vec<usize> = idx[keep..end].to_vec();
            // A plain table row has no ref, so a run of them has no span.
            let span = |i: usize| rows[i].text.strip_prefix('[').and_then(|t| t.split_once(']')).map(|(a, _)| a.to_string());
            let range = span(rest[0]).zip(span(rest[rest.len() - 1])).map_or(String::new(), |(a, b)| format!(" ({a}–{b})"));
            let parent = out.iter().rev().find(|l| l.len() - l.trim_start().len() < first.depth).and_then(|l| l.split_once("[e")).map(|(_, t)| t.split(']').next().unwrap_or(""));
            let how = parent.map_or("use find".to_string(), |e| format!("use find, or snapshot with root=e{e}"));
            out.push(format!("{} … {} more {} rows{range}; {how}", indent(first.depth), rest.len(), row_role(first).unwrap_or("")));
            groups.push(rest);
        }
        k = end;
    }
    (groups, out)
}

/// The most refs that a diff lists as removed. The others stay in the baseline, so the next diff lists them.
const REMOVED: usize = 20;

/// Put the full outline of each frame that `frames` names under its iframe line, one level deeper. The lines of a frame have its own
/// refs and no `*` marks: `snapshot frame=` gives the marks of a frame.
fn open_frames(p: &mut Page, refs: &mut Refs, rows: &[Row], marks: bool, body: String, mode: Mode, max: usize, frames: &Frames) -> String {
    let mut under: HashMap<String, String> = HashMap::new();
    for r in rows.iter().filter(|r| row_role(r) == Some("iframe")) {
        let Some((id, state, path)) = r.node.and_then(|n| p.frame_of(n)).filter(|(_, _, path)| frames.wants(path)) else { continue };
        let pad = indent(r.depth + 1);
        let got = if state == "loaded" {
            within(p, refs, id, |cp, crefs| snapshot_inner(cp, crefs, mode, None, 0, max, false, false, None, frames, false).map(|(t, _)| t))
                .and_then(|t| t)
                // The first three lines name the document: the iframe line has its address.
                .map(|t| t.splitn(4, '\n').nth(3).unwrap_or("").to_string())
        } else {
            Err(format!("{state}: take a snapshot later"))
        };
        let text = match got {
            Ok(t) => t.lines().map(|l| format!("{pad}{l}")).collect::<Vec<_>>().join("\n"),
            Err(why) => format!("{pad}(frame {path} not opened: {why})"),
        };
        under.insert(r.render(marks), text);
    }
    let mut out = String::with_capacity(body.len());
    for (i, line) in body.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(line);
        if let Some(t) = under.get(line) {
            out.push('\n');
            out.push_str(t);
        }
    }
    out
}

/// The outline of the page, or of the element `root`, in at most `max` characters. With `diff`, and a snapshot of this document before,
/// only the lines that changed since then (marked `*`), the lines that hold them, and the refs that left the outline (`removed:`).
///
/// The baseline of the next diff moves only over what this reply delivered: a row that `offset` skipped or the cut hid keeps its old hash
/// (or none), so it shows as changed next time. A snapshot with `root` leaves the baseline alone. A diff with no baseline (a new document,
/// another mode) gives the full outline and says `reset:` and why.
pub fn snapshot(p: &mut Page, refs: &mut Refs, mode: Mode, root: Option<u32>, offset: usize, max: usize, diff_only: bool) -> Result<String, String> {
    snapshot_inner(p, refs, mode, root, offset, max, diff_only, false, None, &Frames::default(), false).map(|(text, _)| text)
}

/// A diff against the revision `since` (`d<doc>`, `rev`) that an earlier reply printed. Only the last revision of the current document
/// is a baseline: any other `since` gives the full outline and a `reset:` line that says why.
pub fn snapshot_since(p: &mut Page, refs: &mut Refs, mode: Mode, since: (u32, u32), max: usize) -> Result<String, String> {
    snapshot_inner(p, refs, mode, None, 0, max, true, false, Some(since), &Frames::default(), false).map(|(text, _)| text)
}

/// Bounded evidence from the snapshot. Page strings and field values stay in the text receipt.
pub struct Changes {
    pub doc: u32,
    pub revision: u32,
    pub reset: Option<&'static str>,
    pub added_refs: Vec<u32>,
    pub changed_refs: Vec<u32>,
    pub removed_refs: Vec<u32>,
    pub element_changes: usize,
    pub removed_count: usize,
    pub text_changes: usize,
}

pub fn snapshot_with_changes(p: &mut Page, refs: &mut Refs, mode: Mode, root: Option<u32>, offset: usize, max: usize, diff_only: bool) -> Result<(String, Option<Changes>), String> {
    snapshot_inner(p, refs, mode, root, offset, max, diff_only, root.is_none(), None, &Frames::default(), false)
}

/// `snapshot_with_changes` (`summarize`: give the changes) that opens the frames of `frames` under their iframe lines. With `card`, a new
/// document (the first snapshot of it, or a diff that resets because the document changed) gives a short card, not the outline. The refs
/// of the card are valid, and the card is the baseline of the next diff.
pub fn snapshot_frames(p: &mut Page, refs: &mut Refs, mode: Mode, root: Option<u32>, offset: usize, max: usize, diff_only: bool, summarize: bool, since: Option<(u32, u32)>, frames: &Frames, card: bool) -> Result<(String, Option<Changes>), String> {
    snapshot_inner(p, refs, mode, root, offset, max, diff_only || since.is_some(), summarize && root.is_none(), since, frames, card)
}

fn snapshot_inner(p: &mut Page, refs: &mut Refs, mode: Mode, root: Option<u32>, offset: usize, max: usize, diff_only: bool, summarize: bool, since: Option<(u32, u32)>, frames: &Frames, card: bool) -> Result<(String, Option<Changes>), String> {
    settle(p);
    let doc = p.generation();
    refs.sync(doc);
    // A `since` that is not the last revision of this document is no baseline: drop the baseline, so the outline is full.
    let stale = since.and_then(|(d, r)| match () {
        _ if d != refs.doc => Some(format!("since d{d}:{r} is from another document (this is d{})", refs.doc)),
        _ if r != refs.rev || refs.last.is_none() => Some(format!("since d{d}:{r} is not the last revision (this is d{d} rev {})", refs.rev)),
        _ => None,
    });
    if stale.is_some() {
        refs.last = None;
    }
    let start = root.map(|r| refs.get(r, doc)).transpose()?;
    let clicks = p.browser().map(|b| b.listened(CLICKS)).unwrap_or_default();
    let mut items = Vec::new();
    let mut text = Vec::new();
    p.inspect(|d, frame| {
        let cx = Cx::new(d, &frame.styles);
        walk(&cx, start.map_or(d.root(), |h| h.node), mode, &clicks, &mut items);
        // The rendered text of the whole page, for the text lines of the next diff. One more walk, without names or roles.
        if root.is_none() {
            walk_text(&cx, d.root(), &mut text);
        }
    })
    .ok_or_else(|| p.errors.last().cloned().unwrap_or_else(|| "the page has no document or no layout yet".into()))?;
    let full = root.is_none();
    if full {
        refs.rev += 1;
    }
    let mut prev = if full { refs.last.take() } else { None };
    let reset = if full && (diff_only || summarize) {
        match &prev {
            None if stale.is_some() => Some("since_stale"),
            None => Some(if refs.replaced.is_some() && refs.rev == 1 { "document_changed" } else { "no_baseline" }),
            Some(s) if s.mode != mode => Some("mode_changed"),
            _ => None,
        }
    } else {
        None
    };
    if prev.as_ref().is_some_and(|s| s.mode != mode) {
        prev = None;
    }
    let refs_had_prev = prev.is_some();
    let rows = format(p, refs, items, prev.as_ref());
    // The text lines that the last snapshot did not show, in page order, once each. An interactive outline has no text lines, so
    // without these a changed message ("You clicked: Ok") gave `no change`.
    let mut new_text: Vec<&String> = Vec::new();
    if let Some(prev) = prev.as_ref().filter(|_| mode == Mode::Interactive) {
        let mut once = HashSet::new();
        new_text = text.iter().filter(|t| !prev.read.contains(&hash(t.as_str())) && once.insert(hash(t.as_str()))).collect();
    }
    // The elements that the last snapshot showed and this outline does not: gone from the page, or hidden.
    let mut removed: Vec<(u32, NodeId)> = Vec::new();
    if let Some(prev) = prev.as_ref().filter(|_| full) {
        let now: HashSet<NodeId> = rows.iter().filter_map(|r| r.node).collect();
        removed = prev.els.keys().filter(|n| !now.contains(n)).filter_map(|n| refs.ids.get(n).map(|&r| (r, *n))).collect();
        removed.sort_unstable_by_key(|&(r, _)| r);
    }
    let mut pending_text = HashSet::new();
    let mut delivered = vec![true; rows.len()];
    let mut listed = removed.len().min(REMOVED);
    let out = if diff_only && full && refs_had_prev {
        let changed = rows.iter().filter(|r| r.changed).count();
        let (idx, lines) = diff(&rows);
        let (groups, lines) = collapse(&rows, idx, lines, |r| r.changed && r.node.is_some_and(|n| prev.as_ref().is_some_and(|s| !s.els.contains_key(&n))));
        // A text that a changed line already shows as its name adds nothing.
        let shown = quoted(&lines);
        new_text.retain(|t| {
            let t = format!("{t:?}");
            !shown.contains(&t[1..t.len() - 1])
        });
        // Nor does the name of a row that a summary line counts.
        let summed: HashSet<&str> = groups.iter().filter(|g| g.len() > 1).flatten().filter_map(|&i| rows[i].text.split_once(" \"").map(|(_, n)| n.split('"').next().unwrap_or(""))).collect();
        new_text.retain(|t| !summed.contains(t.as_str()));
        if changed == 0 && new_text.is_empty() && removed.is_empty() {
            match since {
                Some(_) => format!("no change (d{} rev {})", refs.doc, refs.rev),
                None => format!("no change ({} lines)\n{}", rows.len(), refs.doc_line()),
            }
        } else {
            let mut out = String::new();
            if changed > 0 {
                let (body, shown) = budget(lines, max, None);
                // The rows that a summary line counts are delivered with it: the next diff does not list them again.
                for (k, g) in groups.iter().enumerate() {
                    for &i in g {
                        delivered[i] = shown[k] || !rows[i].changed;
                    }
                }
                out = format!("{body}\n({changed} of {} lines changed)", rows.len());
            }
            if !removed.is_empty() {
                let refs_list: Vec<String> = removed[..listed].iter().map(|(r, _)| format!("e{r}")).collect();
                let _ = write!(out, "\nremoved: {}", refs_list.join(", "));
                if removed.len() > listed {
                    let _ = write!(out, " … {} more removed: the next diff lists them", removed.len() - listed);
                }
            }
            for t in new_text.iter().take(TEXT_LINES) {
                let _ = write!(out, "\ntext: {:?}", short(t, TEXT_CHARS));
            }
            if new_text.len() > TEXT_LINES {
                pending_text.extend(new_text.iter().skip(TEXT_LINES).map(|t| hash(t.as_str())));
                let _ = write!(out, "\n… {} more changed text lines: use read", new_text.len() - TEXT_LINES);
            }
            format!("{}\n{}", out.trim_start_matches('\n'), refs.doc_line())
        }
    } else {
        listed = 0;
        let (lines, spans) = outline(&rows, refs_had_prev, mode == Mode::Interactive && root.is_none());
        let why = if diff_only {
            match reset {
                Some("document_changed") => format!("reset: new document d{} replaces d{}; this is the full outline\n", refs.doc, refs.replaced.unwrap()),
                Some("no_baseline") => "reset: no earlier snapshot of this document; this is the full outline\n".into(),
                Some("mode_changed") => "reset: mode changed since the last snapshot; this is the full outline\n".into(),
                Some("since_stale") => format!("reset: {}; this is the full outline\n", stale.as_deref().unwrap_or_default()),
                _ => String::new(),
            }
        } else {
            String::new()
        };
        // The header and the reset line count against `max`: the whole reply stays within it.
        // An act with no earlier snapshot of the page (`no_baseline`) gets the card too: the outline is one `snapshot` away.
        let card_now = card && mode == Mode::Interactive && root.is_none() && offset == 0
            && (matches!(reset, Some("document_changed" | "no_baseline")) || (!diff_only && refs.rev == 1 && refs.replaced.is_none()));
        let head = if card_now { header(p, refs) } else { header(p, refs) + &why };
        let body = if card_now {
            // The card is the baseline: the agent acts on its refs, and the next diff shows what changed since.
            nav_card(&rows, p.loading())
        } else if lines.is_empty() {
            "(no elements: the page is empty, or it has not rendered yet)".into()
        } else {
            let (body, shown) = budget(lines, max.saturating_sub(head.len()), Some(offset));
            // The rows that `offset` skipped or the cut hid were not delivered. Only a complete outline accounts for removals; a partial one retains them.
            // A folded line delivers the rows that it stands for.
            delivered = vec![false; rows.len()];
            for (span, _) in spans.into_iter().zip(shown).filter(|(_, ok)| *ok) {
                delivered[span].fill(true);
            }
            if frames.any() { open_frames(p, refs, &rows, refs_had_prev, body, mode, max, frames) } else { body }
        };
        if offset == 0 && delivered.iter().all(|shown| *shown) {
            listed = removed.len();
        }
        head + &body
    };
    let changes = summarize.then(|| {
        const MAX_REFS: usize = 20;
        let mut changes = Changes {
            doc: refs.doc, revision: refs.rev, reset, added_refs: Vec::new(), changed_refs: Vec::new(),
            removed_refs: removed.iter().take(MAX_REFS).map(|&(r, _)| r).collect(),
            element_changes: 0, removed_count: removed.len(), text_changes: new_text.len(),
        };
        for row in rows.iter().filter(|r| r.changed) {
            if let Some(node) = row.node {
                changes.element_changes += 1;
                let list = if prev.as_ref().is_some_and(|s| s.els.contains_key(&node)) {
                    &mut changes.changed_refs
                } else {
                    &mut changes.added_refs
                };
                if list.len() < MAX_REFS && let Some(&r) = refs.ids.get(&node) {
                    list.push(r);
                }
            } else {
                changes.text_changes += 1;
            }
        }
        changes
    });
    if full {
        let mut seen = Seen { mode, read: text.iter().map(|t| hash(t.as_str())).filter(|h| !pending_text.contains(h)).collect(), ..Seen::default() };
        for (r, ok) in rows.iter().zip(&delivered) {
            let h = hash(&r.text);
            match r.node {
                Some(n) => {
                    let old = prev.as_ref().and_then(|s| s.els.get(&n)).copied();
                    if let Some(h) = if *ok { Some(h) } else { old } {
                        seen.els.insert(n, h);
                    }
                }
                None if *ok || prev.as_ref().is_some_and(|s| s.text.contains(&h)) => {
                    seen.text.insert(h);
                }
                None => {}
            }
        }
        // A removal that this reply did not list stays in the baseline.
        if let Some(prev) = &prev {
            for &(_, n) in removed.iter().skip(listed) {
                seen.els.insert(n, prev.els[&n]);
            }
        }
        refs.last = Some(seen);
    }
    Ok((out, changes))
}

/// An exact container or a reference from an earlier observation of this document.
pub enum FindScope {
    Ref(u32),
    Semantic { role: String, name: String },
}

pub enum FindError {
    Other(String),
    StaleRef(String),
    Detached(u32),
    MissingScope,
    AmbiguousScope(Vec<u32>),
}

impl From<String> for FindError {
    fn from(text: String) -> Self {
        Self::Other(text)
    }
}

/// What a find with no locator but a query looks in: the controls of the page.
pub const ANY_CONTROL: &str = "a[href],button,input:not([type=hidden]),select,textarea,summary,[role],[tabindex],[contenteditable],[onclick]";

/// How sure a ranked find is of its first match. `status` is `supported`, `ambiguous` or `insufficient_evidence`.
pub struct MatchInfo {
    pub status: &'static str,
    pub top_score: f64,
    /// For `ambiguous`: ref, name and enclosing row, form, dialog or landmark of the leading matches.
    pub candidates: Vec<(u32, String, String)>,
    pub features: Features,
    /// The verdict of the find-confidence model and its score. It does not change `status`. `None` when the model is off.
    pub model: Option<(&'static str, f32)>,
}

/// The inputs of a model that decides the same: kept for each ranked find, shown only on request.
pub struct Features {
    pub role_overlap: f64,
    pub name_overlap: f64,
    pub context_overlap: f64,
    pub margin: f64,
    pub tied_best: usize,
    pub candidates: usize,
    pub coverage: f64,
    pub exact_name: bool,
    pub extra_words: usize,
}

impl Features {
    /// The length of `binned()`.
    pub const BINS: usize = 9;

    /// `scores` are the sorted scores of at most five candidates and `top` is the feature triple, role, name and context of the first.
    /// A single candidate has margin 0.
    fn new(q: &Query, scores: &[f64], top: Option<([f64; 3], &str, &str, &str)>, total: usize) -> Self {
        let Some((f, role, name, context)) = top else {
            return Self { role_overlap: 0.0, name_overlap: 0.0, context_overlap: 0.0, margin: 0.0, tied_best: 0, candidates: total, coverage: 0.0, exact_name: false, extra_words: 0 };
        };
        let (best, button) = (scores[0], role == "button");
        Self {
            role_overlap: f[0], name_overlap: f[1], context_overlap: f[2],
            margin: scores.get(1).map_or(0.0, |s| best - s),
            // `scores` holds at most five: a tie beyond them is not counted.
            tied_best: scores.iter().filter(|s| best - **s < 1e-9).count(),
            candidates: total,
            coverage: q.coverage(&[role, name, context], button),
            exact_name: q.exact(name, button),
            extra_words: q.extra(&[name, context], button),
        }
    }

    /// The vector of the model: each feature in its bin of `ranktext::BIN_EDGES`. It is not part of any reply.
    pub fn binned(&self) -> [u8; Self::BINS] {
        let v = [
            self.role_overlap, self.name_overlap, self.context_overlap, self.margin, self.tied_best as f64, self.candidates as f64, self.coverage,
            self.exact_name as u8 as f64, self.extra_words as f64,
        ];
        std::array::from_fn(|i| query::bin(i, v[i]))
    }
}

struct Cand {
    item: Item,
    node: NodeId,
    features: [f64; 3],
    role: &'static str,
    name: String,
    context: Rc<str>,
    score: f64,
    tie: f64,
    /// For `BARE_FIND_DUMP` and the model only: the `data-fr` mark, the enclosing place and the flags.
    dump: Option<(String, Rc<str>, Vec<String>)>,
    /// The chance of the learned ranker, unless `BARE_FIND_RANKER=off`.
    model: Option<f64>,
}

/// A ranked find scores the candidates with the learned ranker (`findrank.rs`). `BARE_FIND_RANKER=off` turns it off: then the weights score them.
fn ranker_model() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BARE_FIND_RANKER").is_none_or(|v| v != "off"))
}

/// `BARE_FIND_DUMP`: a file that gets one JSON line per ranked find with every candidate, for the ranker lab.
fn dump_path() -> Option<&'static std::path::Path> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| std::env::var_os("BARE_FIND_DUMP").filter(|v| !v.is_empty()).map(Into::into)).as_deref()
}

/// Append every candidate of one ranked find, in document order, to the dump file.
fn dump_candidates(path: &std::path::Path, query: &str, boxes: &[[f32; 4]], candidates: &[Cand]) {
    use std::io::Write as _;
    let list: Vec<serde_json::Value> = boxes
        .iter()
        .zip(candidates)
        .map(|(rect, c)| {
            let (fr, place, flags) = c.dump.clone().unwrap_or_default();
            let mut one = serde_json::json!({"fr": fr, "role": c.role, "name": c.name, "context": &*c.context, "place": &*place, "flags": flags,
                "features": c.features, "score": c.score, "rect": rect});
            if let Some(model) = c.model {
                one["model"] = model.into();
            }
            one
        })
        .collect();
    let line = serde_json::json!({"query": query, "candidates": list});
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

/// The nearest row, form, dialog, landmark or group around a node, with its name.
/// `known`: what this gave for each ancestor in the same find (empty when it has no name). The controls of a page share their ancestors.
fn place(cx: &Cx, node: NodeId, known: &mut HashMap<NodeId, Rc<str>>) -> Rc<str> {
    for a in std::iter::successors(cx.doc.flat_parent(node), |&n| cx.doc.flat_parent(n)).take(12) {
        let role = cx.role(a).or((cx.tag(a) == "article").then_some("article"));
        let Some(role) = role.filter(|r| matches!(*r, "row" | "form" | "dialog" | "alertdialog" | "region" | "group" | "listitem" | "navigation" | "main" | "banner" | "contentinfo" | "complementary" | "search" | "article")) else {
            continue;
        };
        let said = known.entry(a).or_insert_with(|| {
            let name = match cx.name(a) {
                n if n.is_empty() => short(&norm(&cx.text(a)), 60),
                n => short(&n, 60),
            };
            if name.is_empty() { "".into() } else { format!("{role} {name:?}").into() }
        });
        if !said.is_empty() {
            return said.clone();
        }
    }
    "".into()
}

/// The verdict on the sorted candidates: `best` is the top score, `total` the candidates before the cut to five.
fn match_info(p: &mut Page, refs: &mut Refs, q: &Query, sorted: &[Cand], total: usize, best: f64) -> MatchInfo {
    let any_name = sorted.iter().any(|c| c.features[1] > 0.0);
    let margin = sorted.get(1).map(|c| best - c.score);
    let top = sorted.first();
    let scores: Vec<f64> = sorted.iter().map(|c| c.score).collect();
    let features = Features::new(q, &scores, top.map(|c| (c.features, c.role, c.name.as_str(), &*c.context)), total);
    let model_ran = top.is_some_and(|c| c.model.is_some());
    let status = if model_ran {
        findrank::status(best, sorted.get(1).map(|c| c.score))
    } else {
        query::status(any_name, top.is_some_and(|c| c.features[1] > 0.0), margin, features.coverage)
    };
    let lead = if model_ran { findrank::LEAD } else { query::EPSILON };
    let model = (findmodel::mode() == findmodel::Mode::Shadow).then(|| findmodel::verdict(any_name, features.tied_best, &features.binned()));
    let mut candidates = Vec::new();
    if top.is_some() {
        if status == "ambiguous" {
            let leading: Vec<(u32, &Cand)> = sorted.iter().enumerate().filter(|(i, c)| *i < 2 || best - c.score < lead).map(|(_, c)| (refs.mint(p, c.node), c)).collect();
            let places = p.inspect(|d, frame| {
                let cx = Cx::new(d, &frame.styles);
                let mut known = HashMap::new();
                leading.iter().map(|(_, c)| place(&cx, c.node, &mut known)).collect::<Vec<_>>()
            });
            candidates = leading.iter().zip(places.unwrap_or_default().into_iter().chain(std::iter::repeat("".into()))).map(|((r, c), place)| (*r, short(&c.name, 60), place.to_string())).collect();
        }
    }
    MatchInfo { status, top_score: if sorted.is_empty() { 0.0 } else { best }, candidates, features, model }
}

/// The elements that `loc` matches, as snapshot lines with refs.
pub fn find(p: &mut Page, refs: &mut Refs, loc: &crate::locate::Locator, css_scope: Option<&str>, scope: Option<&FindScope>, max: usize, rank: Option<(&str, [f64; 3])>) -> Result<(String, Vec<(u32, [f64; 3])>, Option<MatchInfo>), FindError> {
    let query = rank.map(|(query, _)| Query::new(query));
    settle(p);
    let doc = p.generation();
    refs.sync(doc);
    let root = match scope {
        None => None,
        Some(FindScope::Ref(r)) => {
            let h = refs.get(*r, doc).map_err(FindError::StaleRef)?;
            if !p.connected(h) {
                return Err(FindError::Detached(*r));
            }
            Some(h.node)
        }
        Some(FindScope::Semantic { role, name }) => {
            let nodes = crate::locate::scope_nodes(p, role, name)?;
            match nodes.as_slice() {
                [] => return Err(FindError::MissingScope),
                [n] => Some(*n),
                _ => return Err(FindError::AmbiguousScope(nodes.into_iter().map(|n| refs.mint(p, n)).collect())),
            }
        }
    };
    let mut found = crate::locate::find_in(p, loc, css_scope, root)?;
    // The matches with a box of a size first: a field that is in the tree but has no size is not what an agent looks for.
    let dump = rank.and(dump_path());
    let model = rank.is_some() && ranker_model();
    let mut boxes = Vec::new();
    let (seen, flat): (Vec<Handle>, Vec<Handle>) = found.shown.iter().partition(|&&h| match p.visible_box(h) {
        Ok(r) if dump.is_some() || model => {
            boxes.push([r.x, r.y, r.w, r.h]);
            true
        }
        r => r.is_ok(),
    });
    found.shown = if rank.is_some() { seen } else { seen.into_iter().chain(flat).collect() };
    let clicks = p.browser().map(|b| b.listened(CLICKS)).unwrap_or_default();
    let mut candidates = Vec::new();
    p.inspect(|d, frame| {
        let cx = Cx::new(d, &frame.styles);
        // The candidates of a page share their roles, their contexts and their ancestors: each is read and compared once.
        let mut contexts: HashMap<NodeId, Rc<str>> = HashMap::new();
        let (mut places, mut roles, mut compared) = (HashMap::new(), HashMap::new(), HashMap::new());
        for h in &found.shown {
            let role = role_of(&cx, h.node, &clicks).unwrap_or("generic");
            let name = match cx.name(h.node) {
                n if n.is_empty() => norm(&cx.text(h.node)),
                n => n,
            };
            let flags = flags(&cx, h.node, role, true);
            let mut features = [0.0; 3];
            let mut context: Rc<str> = "".into();
            if let Some(q) = &query {
                let ancestors = std::iter::successors(d.flat_parent(h.node), |&node| d.flat_parent(node)).take(8);
                let mut near = None;
                for node in ancestors {
                    if !matches!(cx.role(node), Some("row" | "listitem" | "group" | "region" | "form")) && cx.tag(node) != "article" {
                        continue;
                    }
                    let text = contexts.entry(node).or_insert_with(|| short(&norm(&cx.text(node)), 240).into());
                    if text.is_empty() || **text == *name {
                        continue;
                    }
                    near = Some(node);
                    break;
                }
                let title = cx.attr(h.node, "title").map(norm).filter(|title| !title.is_empty() && title != &name);
                let nearby = near.and_then(|node| contexts.get(&node));
                context = match (title.as_deref(), nearby) {
                    (Some(title), Some(nearby)) => short(&format!("{title} | {nearby}"), 240).into(),
                    (Some(title), None) => short(title, 240).into(),
                    (None, Some(nearby)) => nearby.clone(),
                    (None, None) => "".into(),
                };
                let button = role == "button";
                features = [
                    *roles.entry(role).or_insert_with(|| q.overlap(role, false)),
                    q.overlap(&name, button),
                    *compared.entry((context.clone(), button)).or_insert_with(|| q.overlap(&context, button)),
                ];
            }
            let dump = (dump.is_some() || model).then(|| (cx.attr(h.node, "data-fr").unwrap_or_default().to_string(), place(&cx, h.node, &mut places), flags.clone()));
            let item = Item::El(Line { depth: 0, node: h.node, role, name: short(&name, 200), flags, cells: Vec::new() });
            candidates.push(Cand { item, node: h.node, features, role, name, context, score: 0.0, tie: 0.0, dump, model: None });
        }
    });
    let total = candidates.len();
    let mut info = None;
    let feedback = if let (Some((_, weights)), Some(q)) = (rank, &query) {
        // Weighted scores are sums of a few fixed values: close scores are equal. Probabilities are not: only equal ones tie.
        let same = if model { 0.0 } else { 1e-9 };
        for c in &mut candidates {
            c.score = c.features.iter().zip(weights).map(|(x, w)| x * w).sum();
        }
        if let (true, Some((text, _))) = (model, rank) {
            let inputs: Vec<_> = candidates
                .iter()
                .zip(&boxes)
                .map(|(c, &rect)| {
                    let (place, flags) = c.dump.as_ref().map_or(("", &[][..]), |(_, p, l)| (&**p, l.as_slice()));
                    findrank::Input { role: c.role, name: &c.name, context: &c.context, place, flags, rect, bare: c.features }
                })
                .collect();
            let chances = findrank::probabilities(text, &inputs);
            for (c, chance) in candidates.iter_mut().zip(chances) {
                c.model = Some(chance);
            }
        }
        if let (Some(path), Some((text, _))) = (dump, rank) {
            dump_candidates(path, text, &boxes, &candidates);
        }
        for c in &mut candidates {
            c.score = c.model.unwrap_or(c.score);
        }
        let best = candidates.iter().map(|c| c.score).fold(f64::NEG_INFINITY, f64::max);
        // Among the best scores only, the character trigrams of the query break a tie.
        for c in candidates.iter_mut().filter(|c| if model { c.score >= best } else { best - c.score < same }) {
            c.tie = q.similarity(&format!("{} {}", c.name, c.context));
        }
        let by = |a: f64, b: f64| if (a - b).abs() < same { std::cmp::Ordering::Equal } else { b.total_cmp(&a) };
        candidates.sort_by(|a, b| by(a.score, b.score).then(by(a.tie, b.tie)));
        candidates.truncate(5);
        info = Some(match_info(p, refs, q, &candidates, total, best));
        candidates.iter().map(|c| (refs.mint(p, c.node), c.features)).collect()
    } else {
        Vec::new()
    };
    let items: Vec<_> = candidates
        .into_iter()
        .map(|mut c| {
            if let (Item::El(line), false) = (&mut c.item, c.context.is_empty()) {
                line.flags.push(format!("context={:?}", c.context));
            }
            c.item
        })
        .collect();
    let what = if matches!(loc, crate::locate::Locator::Css(s) if s == ANY_CONTROL) { "controls".to_string() } else { loc.to_string() };
    let mut out = format!("{total} match(es) for {what}");
    if rank.is_some() && total > items.len() {
        let _ = write!(out, ", showing top {}", items.len());
    }
    if let Some(sel) = css_scope {
        let _ = write!(out, " in css={sel:?}");
    }
    if let Some(node) = root {
        let _ = write!(out, " in scope e{}", refs.mint(p, node));
    }
    if found.hidden > 0 {
        let _ = write!(out, ", {} more not rendered", found.hidden);
    }
    if let Some(m) = &info {
        let _ = write!(out, ", match_status={} top_score={:.2}", m.status, m.top_score);
    }
    let lines: Vec<String> = format(p, refs, items, None).iter().map(|r| r.render(false)).collect();
    if !lines.is_empty() {
        out.push('\n');
        out.push_str(&budget(lines, max, None).0);
    }
    if let Some(m) = info.as_ref().filter(|m| !m.candidates.is_empty()) {
        let list: Vec<String> = m.candidates.iter().map(|(r, name, place)| format!("e{r} {name:?}{}", if place.is_empty() { String::new() } else { format!(" in {place}") })).collect();
        let _ = write!(out, "\nambiguous between: {}", list.join("; "));
    }
    Ok((out, feedback, info))
}

/// The rendered text of the page or of one element, with a line break at each block. `offset` and `max` page through it.
pub fn read(p: &mut Page, refs: &mut Refs, root: Option<u32>, offset: usize, max: usize) -> Result<String, String> {
    settle(p);
    let doc = p.generation();
    refs.sync(doc);
    let start = root.map(|r| refs.get(r, doc)).transpose()?;
    let mut items = Vec::new();
    p.inspect(|d, frame| {
        let cx = Cx::new(d, &frame.styles);
        walk_text(&cx, start.map_or(d.root(), |h| h.node), &mut items);
    })
    .ok_or_else(|| p.errors.last().cloned().unwrap_or_else(|| "the page has no document or no layout yet".into()))?;
    let text = items.join("\n");
    let total = text.chars().count();
    // The whole reply fits in `max`: the header, the count line and the more line (each with the widest numbers) come off it.
    let head = header(p, refs);
    let room = max.saturating_sub(head.chars().count() + format!("chars {offset}-{total} of {total}\n").chars().count());
    let room = if total.saturating_sub(offset) <= room { room } else { room.saturating_sub(format!("\n… {total} more characters: read again with offset={total}").chars().count()) };
    let page: String = text.chars().skip(offset).take(room).collect();
    // A limit that the header fills gives no text, and the next offset would be the same: say what limit works.
    if page.is_empty() && offset < total {
        return Err(format!("max_chars {max} leaves no room for text after the header: pass at least {}", max - room + 100));
    }
    let end = offset + page.chars().count();
    let more = if end < total { format!("\n… {} more characters: read again with offset={end}", total - end) } else { String::new() };
    Ok(format!("{head}chars {offset}-{end} of {total}\n{page}{more}"))
}

/// Text only: a line for each run of text between block boundaries.
fn walk_text(cx: &Cx, root: NodeId, out: &mut Vec<String>) {
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<String>| {
        let t = norm(text);
        text.clear();
        if !t.is_empty() {
            out.push(t);
        }
    };
    let mut stack = vec![(root, false)];
    while let Some((n, leaving)) = stack.pop() {
        if leaving {
            flush(&mut text, out);
            continue;
        }
        match cx.doc.data(n) {
            NodeData::Text(span) => {
                text.push_str(cx.doc.text(*span));
                text.push(' ');
                continue;
            }
            NodeData::Element { .. } => {
                if !cx.boxed(n) || matches!(cx.tag(n), "head" | "script" | "style" | "template" | "noscript") {
                    continue;
                }
                if matches!(cx.styles.style(n).map(|s| s.get(Property::Visibility)), Some(Css::Keyword(Keyword::Hidden | Keyword::Collapse))) {
                    continue;
                }
                if cx.tag(n) == "img"
                    && let Some(a) = cx.attr(n, "alt").filter(|a| !a.trim().is_empty())
                {
                    text.push_str(&format!("[image: {a}] "));
                }
                if cx.tag(n) == "br" {
                    flush(&mut text, out);
                }
                if !inline(cx, n) {
                    flush(&mut text, out);
                    stack.push((n, true));
                }
                if cx.tag(n) == "details" && cx.attr(n, "open").is_none() {
                    for c in cx.doc.children(n).filter(|&c| cx.tag(c) == "summary").collect::<Vec<_>>().into_iter().rev() {
                        stack.push((c, false));
                    }
                    continue;
                }
            }
            NodeData::Document | NodeData::ShadowRoot => {}
            _ => continue,
        }
        let first = stack.len();
        stack.extend(cx.doc.flat_children(n).map(|c| (c, false)));
        stack[first..].reverse();
    }
    flush(&mut text, out);
}

/// The landmark roles that `links` names.
const LANDMARKS: &[&str] = &["navigation", "banner", "contentinfo", "main", "complementary", "search", "region", "form"];

/// Does `n` sit in an article, aside, main, nav or section? A `header` or `footer` there is no banner or contentinfo.
fn sectioned(cx: &Cx, n: NodeId) -> bool {
    let mut up = cx.doc.parent_or_host(n);
    while let Some(a) = up {
        if matches!(cx.tag(a), "article" | "aside" | "main" | "nav" | "section") {
            return true;
        }
        up = cx.doc.parent_or_host(a);
    }
    false
}

/// The nearest landmark above `n`: its role and its name (empty when it has none). A `form` needs a name to be a landmark.
fn landmark(cx: &Cx, n: NodeId) -> Option<(&'static str, String)> {
    let mut up = cx.doc.parent_or_host(n);
    while let Some(a) = up {
        up = cx.doc.parent_or_host(a);
        let Some(r) = role_of(cx, a, &HashSet::new()).filter(|r| LANDMARKS.contains(r)) else { continue };
        let name = cx.name(a);
        let scoped = matches!(cx.tag(a), "header" | "footer") && cx.attr(a, "role").is_none() && sectioned(cx, a);
        if scoped || (r == "form" && name.is_empty()) {
            continue;
        }
        return Some((r, name));
    }
    None
}

/// The rendered links: ref, text and absolute URL.
/// Filters: `text` (in the text or the URL, any case), `root` (a ref: the links inside it, or the link itself) and `external` (only links to another origin).
pub fn links(p: &mut Page, refs: &mut Refs, max: usize, text: Option<&str>, root: Option<u32>, external: bool) -> Result<String, String> {
    settle(p);
    let doc = p.generation();
    refs.sync(doc);
    let start = root.map(|r| refs.get(r, doc)).transpose()?;
    let needle = text.map(str::to_lowercase);
    let base = p.url().and_then(|u| bare_url::Url::parse(&u).ok());
    let origin = base.as_ref().map(|b| b.to_string()).and_then(|u| u.find("://").map(|i| u[..u[i + 3..].find('/').map_or(u.len(), |j| i + 3 + j)].to_string())).unwrap_or_default();
    let mut found = Vec::new();
    p.inspect(|d, frame| {
        let cx = Cx::new(d, &frame.styles);
        let mut items = Vec::new();
        walk(&cx, start.map_or(d.root(), |h| h.node), Mode::Interactive, &HashSet::new(), &mut items);
        for it in items {
            if let Item::El(l) = it
                && l.role == "link"
                && let Some(h) = cx.attr(l.node, "href")
            {
                found.push((l.node, l.name, h.to_string(), landmark(&cx, l.node)));
            }
        }
    })
    .ok_or_else(|| p.errors.last().cloned().unwrap_or_else(|| "the page has no document or no layout yet".into()))?;
    let mut lines = Vec::with_capacity(found.len());
    for (n, name, href, lm) in found {
        let abs = base.as_ref().and_then(|b| b.join(&href).ok()).map_or(href, |u| u.to_string());
        // A URL of this origin is the origin, then nothing or a path, a query or a fragment.
        let own = abs.strip_prefix(&origin).is_some_and(|r| r.is_empty() || r.starts_with(['/', '?', '#']));
        if external && (own || !abs.contains("://")) {
            continue;
        }
        if let Some(t) = &needle
            && !name.to_lowercase().contains(t.as_str())
            && !abs.to_lowercase().contains(t.as_str())
        {
            continue;
        }
        // A link of this origin gives its path: the origin is in the header, and it costs tokens in each line. A `text` or `root`
        // filter keeps few lines, so they give the full URL: a model asked for a URL copies it as it is.
        let filtered = needle.is_some() || start.is_some();
        let shown = clean_url(if filtered { &abs } else { abs.strip_prefix(&origin).filter(|r| r.starts_with('/')).unwrap_or(&abs) });
        let name = if name.is_empty() { String::new() } else { format!(" {name:?}") };
        // The nearest landmark, with its name when it has one.
        let lm = lm.map_or(String::new(), |(r, ln)| if ln.is_empty() { format!(" ({r})") } else { format!(" ({r} {:?})", short(&ln, 80)) });
        lines.push(format!("[e{}]{name} -> {shown}{lm}", refs.mint(p, n)));
    }
    if lines.is_empty() && (text.is_some() || root.is_some() || external) {
        return Ok(format!("{}no link matches the filters", header(p, refs)));
    }
    // The header and the count line count in `max` too.
    let head = format!("{}{} link(s)\n", header(p, refs), lines.len());
    let room = max.saturating_sub(head.len());
    let out = head + &budget(lines, room, None).0;
    if out.chars().count() > max {
        return Err(format!("max_chars {max} is too small for the header and the cut line: pass at least {}", out.chars().count() + 100));
    }
    Ok(out)
}

/// How big the page is: its DOM nodes, and the snapshot lines of a walk that shows text (none: the page shows no text and no control).
pub fn size(p: &mut Page) -> Option<(usize, usize)> {
    p.inspect(|d, frame| {
        let cx = Cx::new(d, &frame.styles);
        let mut items = Vec::new();
        walk(&cx, d.root(), Mode::All, &HashSet::new(), &mut items);
        (d.len(), items.len())
    })
}

#[cfg(test)]
#[path = "snap_outline_tests.rs"]
mod outline_tests;

#[cfg(test)]
#[path = "snap_diff_tests.rs"]
mod diff_tests;

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: [f64; 3] = [0.0, 0.5, 1.0];

    #[test]
    fn features_of_no_candidate_are_zero() {
        let f = Features::new(&Query::new("save"), &[], None, 0);
        assert_eq!((f.margin, f.tied_best, f.candidates, f.coverage, f.exact_name), (0.0, 0, 0, 0.0, false));
        assert_eq!((f.extra_words, f.binned()), (0, [0; 9]));
    }

    #[test]
    fn a_singleton_has_margin_zero_and_one_tied() {
        let f = Features::new(&Query::new("save draft"), &[3.0], Some((TOP, "button", "Save draft", "form Billing")), 1);
        assert_eq!((f.role_overlap, f.name_overlap, f.context_overlap), (0.0, 0.5, 1.0));
        assert_eq!((f.margin, f.tied_best, f.candidates), (0.0, 1, 1));
        assert!(f.exact_name);
        assert_eq!(f.coverage, 1.0);
        assert_eq!(f.extra_words, 2);
        assert_eq!(f.binned(), [0, 5, 10, 0, 0, 0, 6, 1, 2]);
    }

    #[test]
    fn a_tie_counts_the_best_scores_and_has_margin_zero() {
        let f = Features::new(&Query::new("save"), &[2.0, 2.0, 2.0, 1.0], Some((TOP, "button", "Save", "")), 12);
        assert_eq!((f.margin, f.tied_best, f.candidates), (0.0, 3, 12));
        assert_eq!(f.binned()[3..6], [0, 0, 0]);
    }

    #[test]
    fn margin_is_the_gap_to_the_second_and_coverage_spans_role_name_and_context() {
        let f = Features::new(&Query::new("reserve red atlas"), &[3.5, 2.75, 1.0], Some(([0.0, 1.0 / 3.0, 1.0], "button", "Reserve", "group Red Atlas")), 3);
        assert_eq!((f.margin, f.tied_best), (0.75, 1));
        assert_eq!(f.coverage, 1.0);
        assert!(!f.exact_name);
        assert_eq!(f.extra_words, 1);
        assert_eq!(f.binned(), [0, 3, 10, 1, 0, 0, 6, 0, 1]);
    }

    #[test]
    fn a_qualifier_in_the_context_counts_as_an_extra_word() {
        let q = Query::new("reserve red atlas");
        let top = |context| Features::new(&q, &[3.5, 2.75], Some(([0.0, 1.0 / 3.0, 1.0], "button", "Reserve", context)), 2);
        assert_eq!(top("Red Atlas Reserve").extra_words, 0);
        assert_eq!(top("Red Atlas Annex Reserve").extra_words, 1);
        assert_eq!(top("Red Atlas Annex Deluxe Reserve").extra_words, 2);
        // The same words in another order, or with a stem ending, are not extra.
        assert_eq!(top("Atlas Red Reserve").extra_words, 0);
        assert_eq!(top("Atlas Red Reserved").extra_words, 0);
    }

    #[test]
    fn the_extra_words_bin_has_ten_levels() {
        let bins: Vec<u8> = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 8.0, 40.0].iter().map(|&v| query::bin(8, v)).collect();
        assert_eq!(bins, [0, 1, 2, 3, 4, 4, 5, 5, 9]);
    }

    #[test]
    fn bins_are_few_and_never_decrease() {
        for (i, edges) in query::BIN_EDGES.iter().enumerate() {
            assert!(edges.len() <= 10, "feature {i} has more than 11 bins");
            assert!(edges.windows(2).all(|w| w[0] < w[1]), "feature {i}");
            let bins: Vec<u8> = (0..=800).map(|v| query::bin(i, v as f64 / 10.0)).collect();
            assert!(bins.windows(2).all(|w| w[0] <= w[1]) && bins[0] == 0 && bins[800] as usize == edges.len(), "feature {i}");
        }
    }

    /// A `Refs` that gave `n` refs to document `generation`, without a page.
    fn refs_with(generation: usize, n: u32) -> Refs {
        let mut r = Refs::default();
        r.sync(generation);
        let node = bare_html::dom::Document::new().root();
        for _ in 0..n {
            let id = NEXT_REF.fetch_add(1, Relaxed);
            r.nodes.insert(id, node);
            r.span = Some((r.span.map_or(id, |s| s.0), id));
        }
        r
    }

    #[test]
    fn two_sessions_never_share_a_ref_and_a_new_document_refuses_the_old_ones() {
        let (mut a, b) = (refs_with(1, 2), refs_with(1, 2));
        let (ra, rb) = (*a.nodes.keys().min().unwrap(), *b.nodes.keys().min().unwrap());
        assert_ne!(ra, rb);
        assert!(a.get(ra, 1).is_ok() && b.get(ra, 1).is_err() && a.get(rb, 1).is_err());
        let doc = a.doc;
        // Before the sync of the new document, and after it, the old ref is old, and the new document has other ids and refs.
        assert!(a.get(ra, 2).unwrap_err().contains("older page"));
        a.sync(2);
        assert_ne!(a.doc, doc);
        assert!(a.get(ra, 2).unwrap_err().contains("older page"));
    }
}
