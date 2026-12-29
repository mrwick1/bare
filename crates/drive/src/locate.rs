//! Locators: find an element as a user names it. `css="..."` is a CSS selector. `role=button name="Sign in"`, `label="Email"`,
//! `text="Overview"` and `placeholder~"search"` use what a user sees, as Playwright's `getByRole`, `getByLabel`, `getByText` and
//! `getByPlaceholder` do. `=` matches the whole text after whitespace is collapsed; `~` matches a part of it, in any case.
//!
//! - Role: the `role` attribute (its first word), else the implicit role of the element (HTML-AAM, the subset in `implicit_role`).
//! - Accessible name (accname 1.2, the steps that the controls of a form, links, buttons, menus and headings use): `aria-labelledby`,
//!   `aria-label`, the native label (`<label>`, the value of an `<input type=submit>`, `alt`, `<legend>`, `<caption>`), the content
//!   for the roles that take their name from it, `title`, `placeholder`.
//! - Label: the text of `aria-labelledby`, `aria-label`, or the `<label>` elements of a control.
//! - Text: the smallest elements whose rendered text matches (an element that matches and has a child element that matches is skipped).
//!
//! Role, label, text and placeholder locators skip elements that are not rendered (`display: none`, `visibility: hidden`, under
//! `aria-hidden="true"`); `Found::hidden` counts them, so a failure can say "it is there, but hidden". A CSS locator keeps them: the
//! action then refuses them as hidden.
//!
//! Shadow trees: every locator looks into them (open and closed, as a snapshot does), a CSS selector too (`Page::query_all`), and the text of a
//! shadow tree counts for its host. A `<label for>` finds its control in the tree of the control.
//!
//! Gaps: no `aria-owns`, no CSS `content`; `aria-labelledby` ids are looked up in the document tree only.

use bare::control::Handle;
use bare::page::Page;
use bare_css::cascade::Styles;
use bare_css::values::{Keyword, Property, Value as Css};
use bare_html::dom::{Atom, Document, NodeData, NodeId};
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// How a text must match.
#[derive(Clone, Debug, PartialEq)]
pub enum Text {
    /// The whole text, after whitespace is collapsed (`=`).
    Is(String),
    /// A part of the text, in any case (`~`).
    Has(String),
}

impl Text {
    pub fn matches(&self, s: &str) -> bool {
        match self {
            Text::Is(t) => s.split_whitespace().eq(t.split_whitespace()),
            Text::Has(t) => norm(s).to_lowercase().contains(&norm(t).to_lowercase()),
        }
    }

    /// Can a part of `s` match, where white space or an end is on both sides of the part?
    fn within(&self, s: &str) -> bool {
        match self {
            Text::Is(t) => norm(s).contains(&norm(t)),
            Text::Has(_) => self.matches(s),
        }
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Text::Is(t) => write!(f, "={t:?}"),
            Text::Has(t) => write!(f, "~{t:?}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Locator {
    Css(String),
    Role(String, Option<Text>),
    Label(Text),
    Text(Text),
    Placeholder(Text),
    /// A ref from a snapshot (`ref=e7`): the run resolves it, not `find`.
    Ref(u32),
    /// The rendered match number N (from 0, in tree order) of a locator: `css="a.title" nth=0`.
    Nth(Box<Locator>, usize),
    /// A locator in a frame (`frame=f1 label="Email"`): the frame path (`snap::parse_path`), then the locator in that frame's page. The run
    /// takes the frame off before it looks (`run::attempt`); `find` on one page never sees it.
    Frame(Vec<u32>, Box<Locator>),
}

impl std::fmt::Display for Locator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Locator::Css(s) => write!(f, "css={s:?}"),
            Locator::Role(r, None) => write!(f, "role={r}"),
            Locator::Role(r, Some(n)) => write!(f, "role={r} name{n}"),
            Locator::Label(t) => write!(f, "label{t}"),
            Locator::Text(t) => write!(f, "text{t}"),
            Locator::Placeholder(t) => write!(f, "placeholder{t}"),
            Locator::Ref(r) => write!(f, "ref=e{r}"),
            Locator::Nth(l, n) => write!(f, "{l} nth={n}"),
            Locator::Frame(path, l) => write!(f, "frame={} {l}", path.iter().map(|n| format!("f{}", n + 1)).collect::<Vec<_>>().join(">")),
        }
    }
}

/// The matches of a locator: the rendered ones in tree order, and how many more matched but are not rendered.
pub struct Found {
    pub shown: Vec<Handle>,
    pub hidden: usize,
}

/// Collapse whitespace and trim.
pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The elements that `loc` names in the document of now.
pub fn find(page: &mut Page, loc: &Locator) -> Result<Found, String> {
    find_in(page, loc, None, None)
}

/// Find within the intersection of a CSS scope and a resolved scope, when supplied.
pub(crate) fn find_in(page: &mut Page, loc: &Locator, css_scope: Option<&str>, root: Option<NodeId>) -> Result<Found, String> {
    if let Locator::Nth(l, n) = loc {
        let f = find_in(page, l, css_scope, root)?;
        return Ok(Found { shown: f.shown.get(*n).copied().into_iter().collect(), hidden: f.hidden });
    }
    if let Locator::Ref(r) = loc {
        return Err(format!("ref=e{r} needs a live session with a snapshot"));
    }
    if let Locator::Frame(..) = loc {
        return Err(format!("{loc}: a frame needs a live session"));
    }
    let css = if let Locator::Css(sel) = loc { Some(sel.as_str()) } else { None };
    if let Some(sel) = css.filter(|_| css_scope.is_none() && root.is_none()) {
        return Ok(Found { shown: page.query_all(sel)?, hidden: 0 });
    }
    let roots: Option<HashSet<NodeId>> = css_scope.map(|sel| page.query_all(sel).map(|hits| hits.into_iter().map(|h| h.node).collect())).transpose()?;
    #[cfg(test)]
    FINDS.with(|n| n.set(n.get() + 1));
    let all = page.query_all(css.unwrap_or("*"))?;
    let list = page
        .inspect(|doc, frame| {
            let cx = Cx::new(doc, &frame.styles);
            let inside = |n: NodeId| {
                if roots.is_none() && root.is_none() {
                    return true;
                }
                let mut in_css = roots.is_none();
                let mut in_root = root.is_none();
                let mut up = Some(n);
                while let Some(x) = up {
                    if roots.as_ref().is_some_and(|roots| roots.contains(&x)) {
                        in_css = true;
                    }
                    if root == Some(x) {
                        in_root = true;
                    }
                    if in_css && in_root {
                        return true;
                    }
                    up = doc.parent_or_host(x);
                }
                false
            };
            // The elements that are in the text of an element that no part of matches: they cannot match, and their text is not made again.
            let (mut missed, mut read) = (Vec::new(), Vec::new());
            let mut wanted = |n: NodeId| {
                let Locator::Text(t) = loc else { return cx.wanted(n, loc) };
                if missed.get(n.index()) == Some(&true) || cx.in_head(n) {
                    return false;
                }
                read.clear();
                let text = cx.text_of(n, &mut read);
                if t.matches(&text) {
                    return true;
                }
                if !read.is_empty() && !t.within(&text) {
                    for i in read.iter().map(|n| n.index()) {
                        if missed.len() <= i {
                            missed.resize(i + 1, false);
                        }
                        missed[i] = true;
                    }
                }
                false
            };
            let hits: Vec<(Handle, bool)> = all.iter().filter(|h| inside(h.node) && wanted(h.node)).map(|&h| (h, css.is_some() || cx.rendered(h.node))).collect();
            if !matches!(loc, Locator::Text(_)) {
                return hits;
            }
            // The smallest elements only: drop each match that has a match inside it.
            let mut outer = HashSet::new();
            for (h, _) in &hits {
                let mut up = doc.parent_or_host(h.node);
                while let Some(p) = up.filter(|p| outer.insert(*p)) {
                    up = doc.parent_or_host(p);
                }
            }
            hits.into_iter().filter(|(h, _)| !outer.contains(&h.node)).collect()
        })
        .ok_or_else(|| page.errors.last().cloned().unwrap_or_else(|| "the page has no document or no layout".into()))?;
    let hidden = list.iter().filter(|(_, shown)| !shown).count();
    Ok(Found { shown: list.into_iter().filter(|(_, shown)| *shown).map(|(h, _)| h).collect(), hidden })
}

/// Up to five rendered containers with this exact accessible name, in document order.
pub(crate) fn scope_nodes(page: &mut Page, role: &str, name: &str) -> Result<Vec<NodeId>, String> {
    let name = norm(name);
    let all = page.query_all("*")?;
    page.inspect(|doc, frame| {
        let cx = Cx::new(doc, &frame.styles);
        all.iter().map(|h| h.node).filter(|&n| {
            let matches_role = match cx.role(n) {
                Some(r) => r.eq_ignore_ascii_case(role),
                None => role == "region" && !name.is_empty() && cx.tag(n) == "section",
            };
            matches_role && cx.rendered(n) && cx.name(n) == name
        }).take(5).collect()
    }).ok_or_else(|| "the page has no document or no layout".into())
}

/// What nearly matches `loc` when it matches nothing, for a `not_found` message. An exact text (`=`) gives up to 3 names that hold the
/// text in any case, as `near: "Issues (5k+)", "Issues closed"`, and true when one of them is rendered: then `loc` is most likely wrong,
/// not early. A role name with no near name gives how many elements have the role, and false. `None` when nothing is near.
pub fn near(page: &mut Page, loc: &Locator) -> Option<(String, bool)> {
    let some = near_names(page, loc);
    match loc {
        Locator::Role(r, Some(_)) if some.is_none() => {
            let n = find(page, &Locator::Role(r.clone(), None)).ok()?.shown.len();
            (n > 0).then(|| (format!("{n} element(s) with role={r}, none with that name"), false))
        }
        _ => some,
    }
}

/// The names that hold the exact text of `loc` in any case: see `near`.
fn near_names(page: &mut Page, loc: &Locator) -> Option<(String, bool)> {
    let loose = match loc {
        Locator::Role(r, Some(Text::Is(t))) => Locator::Role(r.clone(), Some(Text::Has(t.clone()))),
        Locator::Label(Text::Is(t)) => Locator::Label(Text::Has(t.clone())),
        Locator::Text(Text::Is(t)) => Locator::Text(Text::Has(t.clone())),
        Locator::Placeholder(Text::Is(t)) => Locator::Placeholder(Text::Has(t.clone())),
        _ => return None,
    };
    let found = find(page, &loose).ok().filter(|f| !f.shown.is_empty())?;
    let all = page.inspect(|doc, frame| {
        let cx = Cx::new(doc, &frame.styles);
        let name = |n: NodeId| match &loose {
            Locator::Placeholder(_) => cx.attr(n, "placeholder").map(norm).unwrap_or_default(),
            Locator::Text(_) => norm(&cx.text(n)),
            _ => norm(&cx.name(n)),
        };
        found.shown.iter().map(|h| name(h.node).chars().take(60).collect::<String>()).collect::<Vec<_>>()
    })?;
    let mut names: Vec<String> = Vec::new();
    for name in all {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let more = if names.len() > 3 { ", …" } else { "" };
    let list: Vec<String> = names.iter().take(3).map(|n| format!("{n:?}")).collect();
    Some((format!("near: {}{more}", list.join(", ")), true))
}

/// The role and the accessible name of an element (for a failure message and for tests).
pub fn role_and_name(page: &mut Page, h: Handle) -> Option<(String, String)> {
    page.inspect(|doc, frame| {
        let cx = Cx::new(doc, &frame.styles);
        (cx.role(h.node).unwrap_or("").to_string(), cx.name(h.node))
    })
}

/// The element that covers `h` at a point where `top` takes the pointer, for a failure message: of the ancestors of `top` that do not hold
/// `h`, the outermost with a role and a name (a cookie dialog, not the paragraph in it), else the outermost. Gives `tag#id.class`, and
/// `(role "name")` when it has them.
pub fn cover(page: &mut Page, h: Handle, top: Handle) -> Option<String> {
    let found = page.inspect(|doc, frame| {
        let cx = Cx::new(doc, &frame.styles);
        let holds = |n: NodeId| {
            let mut c = Some(h.node);
            while let Some(x) = c.filter(|&x| x != n) {
                c = doc.parent_or_host(x);
            }
            c.is_some()
        };
        let (mut outer, mut named) = (top.node, None);
        let mut cur = Some(top.node);
        while let Some(n) = cur.filter(|&n| matches!(doc.data(n), NodeData::Element { .. }) && !holds(n)) {
            let (role, name) = (cx.role(n).unwrap_or(""), norm(&cx.name(n)));
            if !role.is_empty() && !name.is_empty() {
                named = Some((n, format!(" ({role} {name:?})")));
            }
            outer = n;
            cur = doc.parent_or_host(n);
        }
        named.unwrap_or((outer, String::new()))
    })?;
    let (n, said) = found;
    Some(format!("{}{said}", page.describe(Handle { doc: top.doc, node: n })))
}

/// The rendered text of an element (`text=` and `expect LOC text=` read it).
pub fn text(page: &mut Page, h: Handle) -> Option<String> {
    page.inspect(|doc, frame| norm(&Cx::new(doc, &frame.styles).text(h.node)))
}

/// `document.title`: the text of the first `<title>` element, or what a script set. Empty when the page has none.
pub fn title(page: &mut Page) -> Option<String> {
    let b = page.browser()?;
    let title = match b.script_text("document.title") {
        Ok((true, s)) => Some(s),
        _ => None,
    };
    page.touched();
    title
}

/// The calls of `Cx::walk` on this thread: a test counts them to see that a name does not walk the document again.
#[cfg(test)]
thread_local!(pub(crate) static WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
/// The searches of the page on this thread.
#[cfg(test)]
thread_local!(pub(crate) static FINDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// The elements whose text was read on this thread, each time it was read.
#[cfg(test)]
thread_local!(pub(crate) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

pub(crate) struct Cx<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) styles: &'a Styles,
    /// The first element of each id, from the document root. Built at the first `aria-labelledby`.
    ids: OnceCell<HashMap<&'a str, NodeId>>,
    /// The `<label for>` elements of each tree root, by `for`, in tree order. Built per root at the first labelled control in it.
    fors: RefCell<HashMap<NodeId, Rc<HashMap<&'a str, Vec<NodeId>>>>>,
    /// The attribute names that were asked for, with their atoms: a search asks each element for the same few names.
    atoms: RefCell<Vec<(&'static str, Option<Atom>)>>,
}

/// The roles that take their name from the content (accname 1.2, "name from: contents").
const FROM_CONTENT: &[&str] = &[
    "button", "cell", "checkbox", "columnheader", "gridcell", "heading", "link", "menuitem", "menuitemcheckbox", "menuitemradio", "option", "radio",
    "row", "rowheader", "switch", "tab", "tooltip", "treeitem",
];

impl<'a> Cx<'a> {
    pub(crate) fn new(doc: &'a Document, styles: &'a Styles) -> Self {
        Cx { doc, styles, ids: OnceCell::new(), fors: RefCell::default(), atoms: RefCell::default() }
    }

    pub(crate) fn attr(&self, n: NodeId, name: &'static str) -> Option<&'a str> {
        let mut atoms = self.atoms.borrow_mut();
        let atom = match atoms.iter().find(|(k, _)| std::ptr::eq(*k, name)) {
            Some(&(_, atom)) => atom,
            None => {
                let atom = self.doc.find_atom(name);
                atoms.push((name, atom));
                atom
            }
        };
        self.doc.attr(n, atom?)
    }

    pub(crate) fn tag(&self, n: NodeId) -> &'a str {
        if self.doc.is_foreign(n) { "" } else { self.doc.element_name(n) }
    }

    /// The `type` of an `<input>`, in lowercase (`text` when absent).
    pub(crate) fn input_type(&self, n: NodeId) -> String {
        self.attr(n, "type").map_or_else(|| "text".into(), |t| t.trim().to_ascii_lowercase())
    }

    /// Does the element have a box, not `visibility: hidden`, and no `aria-hidden="true"` on it or above it?
    pub(crate) fn rendered(&self, n: NodeId) -> bool {
        let Some(st) = self.styles.style(n) else { return false };
        if matches!(st.get(Property::Visibility), Css::Keyword(Keyword::Hidden | Keyword::Collapse)) {
            return false;
        }
        let mut cur = Some(n);
        while let Some(c) = cur {
            if !self.boxed(c) || self.attr(c, "aria-hidden").is_some_and(|v| v.trim().eq_ignore_ascii_case("true")) {
                return false;
            }
            cur = self.doc.parent_or_host(c);
        }
        true
    }

    /// Can this node have a box: not an element, or an element with a style that is not `display: none`? (The cascade can keep a
    /// style for an element under `display: none`, for `getComputedStyle`.)
    pub(crate) fn boxed(&self, n: NodeId) -> bool {
        !matches!(self.doc.data(n), NodeData::Element { .. }) || self.styles.style(n).is_some_and(|s| !matches!(s.get(Property::Display), Css::Keyword(Keyword::None)))
    }

    fn wanted(&self, n: NodeId, loc: &Locator) -> bool {
        match loc {
            Locator::Css(_) => true,
            Locator::Nth(l, _) => self.wanted(n, l),
            Locator::Role(r, name) => self.role(n).is_some_and(|x| x.eq_ignore_ascii_case(r)) && name.as_ref().is_none_or(|t| t.matches(&self.name(n))),
            Locator::Label(t) => self.label(n).is_some_and(|l| t.matches(&l)),
            Locator::Placeholder(t) => matches!(self.tag(n), "input" | "textarea") && self.attr(n, "placeholder").is_some_and(|p| t.matches(p)),
            Locator::Text(t) => !self.in_head(n) && t.matches(&self.text(n)),
            Locator::Ref(_) | Locator::Frame(..) => false,
        }
    }

    pub(crate) fn in_head(&self, n: NodeId) -> bool {
        let mut cur = Some(n);
        while let Some(c) = cur {
            if self.head_tag(c) {
                return true;
            }
            cur = self.doc.parent(c);
        }
        false
    }

    fn head_tag(&self, n: NodeId) -> bool {
        matches!(self.tag(n), "head" | "script" | "style" | "template" | "noscript")
    }

    /// The role of the element: its `role` attribute (the first word), else its implicit role.
    pub(crate) fn role(&self, n: NodeId) -> Option<&'a str> {
        if let Some(r) = self.attr(n, "role").and_then(|r| r.split_whitespace().next()) {
            return Some(r);
        }
        let has = |a| self.attr(n, a).is_some();
        Some(match self.tag(n) {
            "a" | "area" if has("href") => "link",
            "button" => "button",
            "input" => match self.input_type(n).as_str() {
                "button" | "submit" | "reset" | "image" => "button",
                "checkbox" => "checkbox",
                "radio" => "radio",
                "range" => "slider",
                "number" => "spinbutton",
                "search" => "searchbox",
                "hidden" | "file" | "color" => return None,
                _ => "textbox",
            },
            "textarea" => "textbox",
            "select" if has("multiple") || self.attr(n, "size").and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(|s| s > 1) => "listbox",
            "select" => "combobox",
            "option" => "option",
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
            "img" if self.attr(n, "alt") == Some("") => "presentation",
            "img" => "img",
            "ul" | "ol" | "menu" => "list",
            "li" => "listitem",
            "nav" => "navigation",
            "main" => "main",
            "aside" => "complementary",
            "header" => "banner",
            "footer" => "contentinfo",
            "form" => "form",
            "dialog" => "dialog",
            "table" => "table",
            "tr" => "row",
            "td" => "cell",
            "th" => "columnheader",
            "hr" => "separator",
            "p" => "paragraph",
            "fieldset" | "details" => "group",
            "article" => "article",
            "progress" => "progressbar",
            _ => return None,
        })
    }

    /// The accessible name of the element.
    pub(crate) fn name(&self, n: NodeId) -> String {
        let name = norm(&self.alt(n, false, 0));
        if name.is_empty() { self.field_name(n) } else { name }
    }

    /// A name for a form control that has none: the text of the table cell before its own, else the text just before it in the same
    /// block (a text node or an inline element), else its `name` attribute. Only the siblings are read: no scan of the tree.
    fn field_name(&self, n: NodeId) -> String {
        let field = match self.tag(n) {
            "input" => !matches!(self.input_type(n).as_str(), "hidden" | "button" | "submit" | "reset" | "image"),
            "textarea" | "select" => true,
            _ => false,
        };
        if !field {
            return String::new();
        }
        let cell = |c: NodeId| matches!(self.tag(c), "td" | "th");
        let mut up = self.doc.parent(n);
        for _ in 0..3 {
            let Some(c) = up.filter(|&c| !matches!(self.tag(c), "tr" | "table" | "form" | "body")) else { break };
            if cell(c) {
                let before = std::iter::successors(self.doc.prev_sibling(c), |&s| self.doc.prev_sibling(s)).find(|&s| cell(s));
                let text = before.map(|b| norm(&self.text(b))).unwrap_or_default();
                if !text.is_empty() {
                    return text;
                }
                break;
            }
            up = self.doc.parent(c);
        }
        let mut prev = self.doc.prev_sibling(n);
        while let Some(s) = prev {
            let text = match self.doc.data(s) {
                NodeData::Text(span) => norm(self.doc.text(*span)),
                NodeData::Element { .. } if self.boxed(s) && self.styles.style(s).is_some_and(|st| matches!(st.get(Property::Display), Css::Keyword(Keyword::Inline))) && self.role(s).is_none_or(|r| r == "link") => norm(&self.text(s)),
                _ => break,
            };
            if !text.is_empty() {
                return text;
            }
            prev = self.doc.prev_sibling(s);
        }
        self.attr(n, "name").map(norm).unwrap_or_default()
    }

    /// The text alternative of a node (accname 1.2, step 2), without the parts that the controls here do not use.
    fn alt(&self, n: NodeId, in_ref: bool, depth: u8) -> String {
        // A referenced element is shown even when hidden, so `in_ref` skips the check for that one node.
        if depth > 0 && !in_ref && !self.rendered(n) || depth > 32 {
            return String::new();
        }
        if !in_ref && let Some(ids) = self.attr(n, "aria-labelledby") {
            // The reference carries the depth on: a loop of references (an element inside the element that labels it) ends at the limit (#580).
            let text: Vec<String> = ids.split_whitespace().filter_map(|id| self.by_id(id)).map(|r| self.alt(r, true, depth + 1)).collect();
            if text.iter().any(|t| !t.trim().is_empty()) {
                return text.join(" ");
            }
        }
        if let Some(l) = self.attr(n, "aria-label").filter(|l| !l.trim().is_empty()) {
            return l.to_string();
        }
        let tag = self.tag(n);
        let ty = if tag == "input" { self.input_type(n) } else { String::new() };
        let native = match (tag, ty.as_str()) {
            ("input", "button" | "submit" | "reset") => {
                Some(self.attr(n, "value").map(str::to_string).unwrap_or_else(|| match ty.as_str() { "submit" => "Submit".into(), "reset" => "Reset".into(), _ => String::new() }))
            }
            ("input", "image") | ("img" | "area", _) => self.attr(n, "alt").map(str::to_string),
            ("input" | "textarea" | "select", _) => Some(self.labels(n).iter().map(|&l| self.content(l, depth + 1, Some(n))).collect::<Vec<_>>().join(" ")),
            ("fieldset", _) => self.child(n, "legend").map(|c| self.content(c, depth + 1, None)),
            ("table", _) => self.child(n, "caption").map(|c| self.content(c, depth + 1, None)),
            _ => None,
        };
        if let Some(t) = native.filter(|t| !t.trim().is_empty()) {
            return t;
        }
        let from_content = in_ref || depth > 0 || self.role(n).is_some_and(|r| FROM_CONTENT.contains(&r));
        if from_content && !matches!(tag, "input" | "textarea" | "select") {
            let t = self.content(n, depth + 1, None);
            if !t.trim().is_empty() {
                return t;
            }
        }
        self.attr(n, "title").or_else(|| matches!(tag, "input" | "textarea").then(|| self.attr(n, "placeholder")).flatten()).unwrap_or("").to_string()
    }

    /// The text of the children of `n`, each element through `alt` (a block box is set off by spaces). `skip`: a control inside its label.
    fn content(&self, n: NodeId, depth: u8, skip: Option<NodeId>) -> String {
        let mut out = String::new();
        for c in self.doc.flat_children(n) {
            match self.doc.data(c) {
                NodeData::Text(span) => out.push_str(self.doc.text(*span)),
                NodeData::Element { .. } if Some(c) != skip => {
                    let block = self.styles.style(c).is_some_and(|s| !matches!(s.get(Property::Display), Css::Keyword(Keyword::Inline)));
                    let t = self.alt(c, false, depth);
                    if block {
                        out.push(' ');
                    }
                    out.push_str(&t);
                    if block {
                        out.push(' ');
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The rendered text of an element (`innerText` without its line rules), or the value of a button `<input>`.
    pub(crate) fn text(&self, n: NodeId) -> String {
        self.text_of(n, &mut Vec::new())
    }

    /// `text`, and the elements in `n` whose own text is a part of it go to `read`.
    fn text_of(&self, n: NodeId, read: &mut Vec<NodeId>) -> String {
        if self.tag(n) == "input" {
            return match self.input_type(n).as_str() {
                "button" | "submit" | "reset" => self.attr(n, "value").unwrap_or("").to_string(),
                _ => String::new(),
            };
        }
        let mut out = String::new();
        self.text_into(n, self.in_head(n), &mut out, read);
        out
    }

    /// `head`: `in_head(n)`.
    fn text_into(&self, n: NodeId, head: bool, out: &mut String, read: &mut Vec<NodeId>) {
        #[cfg(test)]
        READS.with(|r| r.set(r.get() + 1));
        // The parent of a child of the flat tree is another node when the child is in a slot or in a shadow tree.
        let in_head = |c| self.head_tag(c) || self.doc.parent(c).is_some_and(|p| if p == n { head } else { self.in_head(p) });
        for c in self.doc.flat_children(n) {
            match self.doc.data(c) {
                NodeData::Text(span) => out.push_str(self.doc.text(*span)),
                NodeData::Element { .. } if self.boxed(c) && !in_head(c) => {
                    out.push(' ');
                    self.text_into(c, false, out, read);
                    out.push(' ');
                    // The text of a button `<input>` is its value.
                    if self.tag(c) != "input" {
                        read.push(c);
                    }
                }
                _ => {}
            }
        }
    }

    /// The label text of a control: `aria-labelledby`, `aria-label`, or its `<label>` elements.
    pub(crate) fn label(&self, n: NodeId) -> Option<String> {
        if let Some(ids) = self.attr(n, "aria-labelledby") {
            return Some(ids.split_whitespace().filter_map(|id| self.by_id(id)).map(|r| self.alt(r, true, 0)).collect::<Vec<_>>().join(" "));
        }
        if let Some(l) = self.attr(n, "aria-label") {
            return Some(l.to_string());
        }
        if !self.labelable(n) {
            return None;
        }
        let labels = self.labels(n);
        (!labels.is_empty()).then(|| labels.iter().map(|&l| self.content(l, 1, Some(n))).collect::<Vec<_>>().join(" "))
    }

    /// Can a `<label>` name this element (the labelable elements of HTML)?
    fn labelable(&self, n: NodeId) -> bool {
        match self.tag(n) {
            "input" => self.input_type(n) != "hidden",
            "button" | "meter" | "output" | "progress" | "select" | "textarea" => true,
            _ => false,
        }
    }

    /// The `<label>` elements of a control: the ones with `for` = its id, and the one around it when the control is the first labelable
    /// element in it.
    fn labels(&self, n: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        if let Some(id) = self.attr(n, "id").filter(|id| !id.is_empty()) {
            let root = self.doc.tree_root(n);
            let cached = self.fors.borrow().get(&root).cloned();
            let map = cached.unwrap_or_else(|| {
                let mut m: HashMap<&str, Vec<NodeId>> = HashMap::new();
                self.walk(root, &mut |c| {
                    if self.tag(c) == "label" && let Some(f) = self.attr(c, "for") {
                        m.entry(f).or_default().push(c);
                    }
                    false
                });
                let m = Rc::new(m);
                self.fors.borrow_mut().insert(root, m.clone());
                m
            });
            if let Some(v) = map.get(id) {
                out.extend_from_slice(v);
            }
        }
        let mut up = self.doc.parent(n);
        while let Some(p) = up {
            if self.tag(p) == "label" {
                let mut first = None;
                self.walk(p, &mut |c| {
                    let hit = self.labelable(c);
                    if hit {
                        first = Some(c);
                    }
                    hit
                });
                if !out.contains(&p) && self.attr(p, "for").is_none_or(|f| Some(f) == self.attr(n, "id")) && first == Some(n) {
                    out.push(p);
                }
                break;
            }
            up = self.doc.parent(p);
        }
        out
    }

    fn child(&self, n: NodeId, tag: &str) -> Option<NodeId> {
        self.doc.children(n).find(|&c| self.tag(c) == tag)
    }

    fn by_id(&self, id: &str) -> Option<NodeId> {
        let ids = self.ids.get_or_init(|| {
            let mut m = HashMap::new();
            self.walk(self.doc.root(), &mut |c| {
                if let Some(i) = self.attr(c, "id") {
                    m.entry(i).or_insert(c);
                }
                false
            });
            m
        });
        ids.get(id).copied()
    }

    /// Visit the elements under `n` in tree order until `f` gives true.
    fn walk(&self, n: NodeId, f: &mut impl FnMut(NodeId) -> bool) -> bool {
        #[cfg(test)]
        WALKS.with(|w| w.set(w.get() + 1));
        for c in self.doc.children(n) {
            if matches!(self.doc.data(c), NodeData::Element { .. }) && (f(c) || self.walk(c, f)) {
                return true;
            }
        }
        false
    }
}
