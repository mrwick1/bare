//! The local control interface (S5): a test driver acts on a [`Page`] through the paths of the window, and nothing else.
//!
//! - Navigation: `Page::open_with` (a new session: a new profile, or the storage of an earlier one), `Page::open_in` (a new session that
//!   shares the connections and the HTTP cache of a client), `navigate` (the address bar) and
//!   `navigate(None)` (reload). They use the session loader of `--run` and `--window`.
//! - Queries: `query_all` (CSS selectors, the native matcher of `querySelectorAll`), `inspect` (read the DOM and the frame of the
//!   window), and the state reads `connected`, `disabled`, `value`, `checked`, `focused`. A driver uses them to find elements and to
//!   check them. They change nothing.
//! - Actions: `click`, `type_text`, `press` and `wheel` make `bare_window::Event`s and give them to `Page::handle`, as the Wayland loop
//!   does. A click hit-tests the point on the frame of the window (`bare_paint::hit`), so the events go to the element on top there,
//!   and focus, default actions, `fetch` calls and navigations follow from the events. No action writes the DOM, a value, the focus or
//!   the storage directly.
//! - Time: `Page::tick` runs the tasks that are due (timers, frames, the `fetch` calls they start). A driver calls it while it waits.
//! - Pixels: `capture` paints the frame that the window would show.
//!
//! Before an action, the target must be actionable, else the action is refused and nothing is sent ([`Refusal`]): the handle is from the
//! document of now and the node is connected; the element has a box with a size, and not `visibility: hidden`; it is not disabled
//! (HTML `disabled`, also by a `fieldset`, or `aria-disabled="true"`); after a scroll into view (only if needed, as Chrome's
//! `DOM.scrollIntoViewIfNeeded`), the center of the part of its border box that is in the window hits the element or one of its
//! descendants. A hit in a shadow tree counts for its host. Playwright checks the same before a click (visible, stable, enabled, receives
//! events). `type_text` also needs an editable text `<input>` or `<textarea>`, and the field must have the focus after the click.
//!
//! Transport: the API is in-process. A driver that runs headless owns the `Page` and calls it on its thread (a thread with a big stack:
//! the VM recurses). A driver that wants a real Wayland surface uses [`Remote`]: the page and its window run on their own thread, and
//! each call is a job that the window loop runs in `App::tick`, between input events. `docs/internal/decisions.md` ("S5 control interface")
//! has the reasons.
//!
//! Gaps: no right button, no modifier keys on a click; `type_text` sends one key for each character (no IME, no
//! paste); the viewport of a new document is the one of `open_with` (a resize of a real window is not given to the next document).

use crate::eng::{Eng, Ops};
use crate::browser_any::AnyFault;
use crate::eng::Fault;
use crate::browser::Browser;
use crate::browser_navigation::WebStorage;
use crate::browser_scroll::Align;
use crate::browser_session::SessionStop;
use crate::browser_ui::Frame;
use crate::page::{Page, Source};
use bare_css::values::{Keyword, Property, Value as Css};
use bare_html::dom::{Document, NodeId};
use bare_paint::canvas::Canvas;
use bare_window::{App, Control, Event, Mods};
use std::sync::mpsc;
use std::time::Instant;

/// An element of one document of the page. A handle of an older document is `Detached`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Handle {
    pub doc: usize,
    pub node: NodeId,
}

/// Why an action was not done. Nothing was sent to the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The node left the document, or the page has loaded another document since.
    Detached,
    /// No box with a size (`display: none`, an empty box), `visibility: hidden`, or none of it is in the window after the scroll.
    Hidden(&'static str),
    Disabled,
    /// Another element is on top at the point: its `tag#id.class`, the element (`None`: nothing takes the pointer there), and the point in
    /// window pixels.
    Covered { by: String, top: Option<Handle>, at: (i32, i32) },
    /// `type_text` needs an editable text `<input>` or `<textarea>`.
    NotEditable,
    /// The field did not have the focus after the click (a listener canceled it).
    NoFocus,
    /// The page has no document, or it cannot be laid out (the error of the render).
    NoPage(String),
    /// The element is not the kind that the action needs, or the action did not give the state: a fixed label for the kind, and why.
    Wrong(&'static str, String),
}

/// One line of the diagnostics of a page: `level` is `log`, `warn` or `error` (the console), `exception` (a listener threw), `page` (a
/// fatal stop or a render error) or `fetch` (a request that was blocked or failed; fixed labels and the origin only).
#[derive(Clone, Debug)]
pub struct Log {
    pub level: &'static str,
    pub text: String,
}

const LETTERS: [&str; 26] = ["KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL", "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ"];
const DIGITS: [&str; 10] = ["Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9"];

/// The DOM `code` of the key that types `c` on a US keyboard, `""` for a character with no key.
fn code_of(c: char) -> &'static str {
    match c {
        'a'..='z' => LETTERS[(c as u8 - b'a') as usize],
        'A'..='Z' => LETTERS[(c as u8 - b'A') as usize],
        '0'..='9' => DIGITS[(c as u8 - b'0') as usize],
        ' ' => "Space",
        '-' | '_' => "Minus",
        '=' | '+' => "Equal",
        '.' | '>' => "Period",
        ',' | '<' => "Comma",
        '/' | '?' => "Slash",
        ';' | ':' => "Semicolon",
        '\'' | '"' => "Quote",
        '[' | '{' => "BracketLeft",
        ']' | '}' => "BracketRight",
        '\\' | '|' => "Backslash",
        '`' | '~' => "Backquote",
        _ => "",
    }
}

/// The events of a key spec (`Enter`, `a`, `Shift+Tab`, `Control+a`): the modifier keys go down, the key goes down and up, the modifier
/// keys go up in the reverse order. The text of a key is what the window gives: typed text only, none with Control, Alt or Meta held.
pub fn key_events(spec: &str) -> Option<Vec<Event>> {
    let (mods, last) = match spec.rfind('+') {
        Some(i) if i + 1 < spec.len() => (&spec[..i], &spec[i + 1..]),
        _ => ("", spec),
    };
    let key = |key: &str, code, pressed, text: Option<&str>, mods| Event::Key { key: key.into(), code, pressed, repeat: false, text: text.map(Into::into), mods };
    let (mut held, mut down, mut up) = (Mods::default(), Vec::new(), Vec::new());
    for m in mods.split('+').filter(|m| !m.is_empty()) {
        let (name, code, flag) = match m {
            "Shift" => ("Shift", "ShiftLeft", &mut held.shift),
            "Control" | "Ctrl" => ("Control", "ControlLeft", &mut held.ctrl),
            "Alt" => ("Alt", "AltLeft", &mut held.alt),
            "Meta" => ("Meta", "MetaLeft", &mut held.meta),
            _ => return None,
        };
        *flag = true;
        down.push(key(name, code, true, None, held));
        up.push((name, code));
    }
    let (name, code, text): (&str, &'static str, Option<&str>) = match last {
        "Space" | " " => (" ", "Space", Some(" ")),
        "Esc" | "Escape" => ("Escape", "Escape", None),
        "Enter" => ("Enter", "Enter", None),
        "Tab" => ("Tab", "Tab", None),
        "Backspace" => ("Backspace", "Backspace", None),
        "Delete" => ("Delete", "Delete", None),
        "Home" => ("Home", "Home", None),
        "End" => ("End", "End", None),
        "PageUp" => ("PageUp", "PageUp", None),
        "PageDown" => ("PageDown", "PageDown", None),
        "ArrowUp" => ("ArrowUp", "ArrowUp", None),
        "ArrowDown" => ("ArrowDown", "ArrowDown", None),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft", None),
        "ArrowRight" => ("ArrowRight", "ArrowRight", None),
        _ if last.chars().count() == 1 => (last, code_of(last.chars().next()?), Some(last)),
        _ => return None,
    };
    let text = text.filter(|_| !(held.ctrl || held.alt || held.meta));
    down.push(key(name, code, true, text, held));
    down.push(key(name, code, false, None, held));
    for (name, code) in up.into_iter().rev() {
        match name {
            "Shift" => held.shift = false,
            "Control" => held.ctrl = false,
            "Alt" => held.alt = false,
            _ => held.meta = false,
        }
        down.push(key(name, code, false, None, held));
    }
    Some(down)
}

impl<E: Eng> Browser<E> {
    /// Every element in tree order that matches `selector` (the native matcher of `querySelectorAll`; JS does not run).
    pub fn query_all(&mut self, selector: &str) -> crate::browser::R<E, Vec<NodeId>> {
        let dom = self.dom.clone();
        self.it.host_scope_o(|it| {
            let root = dom.doc.borrow().root();
            dom.query(it, root, selector, true)
        })
    }
}

impl<E: Eng> Browser<E> {
    /// `query_all` that also looks into the shadow trees (open and closed: an agent sees what a snapshot shows). The list is in tree order,
    /// where the shadow tree of a host comes before its light children. A page without shadow roots gives the plain answer.
    pub fn query_all_deep(&mut self, selector: &str) -> crate::browser::R<E, Vec<NodeId>> {
        let dom = self.dom.clone();
        self.it.host_scope_o(|it| {
            let root = dom.doc.borrow().root();
            if !dom.doc.borrow().has_shadow_roots() {
                return dom.query(it, root, selector, true);
            }
            let (mut roots, mut order) = (Vec::new(), std::collections::HashMap::new());
            {
                let doc = dom.doc.borrow();
                let mut stack = vec![root];
                while let Some(n) = stack.pop() {
                    order.insert(n, order.len());
                    let at = stack.len();
                    stack.extend(doc.children(n));
                    stack[at..].reverse();
                    // The shadow tree is popped first: it comes before the light children of its host.
                    if let Some(r) = doc.shadow_root(n) {
                        roots.push(r);
                        stack.push(r);
                    }
                }
            }
            let mut all = dom.query(it, root, selector, true)?;
            for r in roots {
                all.extend(dom.query(it, r, selector, true)?);
            }
            all.sort_by_key(|n| order.get(n).copied().unwrap_or(usize::MAX));
            all.dedup();
            Ok(all)
        })
    }
}

impl Page {
    /// The size of the window in pixels.
    pub fn size(&self) -> (u32, u32) {
        self.viewport()
    }

    /// The number of the document of now. A handle of another number is detached.
    pub fn generation(&mut self) -> usize {
        self.doc_id()
    }

    /// Keep the tree of `node` for the life of the document. A driver that keeps a `Handle` across calls pins its node: the page frees
    /// the nodes of trees that nothing names, and a new node takes the slot.
    pub fn pin(&mut self, node: NodeId) {
        if let Some(b) = self.browser() {
            b.pin(node);
        }
    }

    /// The URL of the document, with its query and fragment. Give it to a person only through a redacting filter.
    pub fn url(&mut self) -> Option<String> {
        self.browser().and_then(|b| b.document_url())
    }

    /// The storage of the session (it lives through every document), for a new session of the same profile.
    pub fn storage(&self) -> Option<WebStorage> {
        match &self.source {
            Source::Session(s) => Some(s.storage()),
            Source::Browser(_) => None,
        }
    }

    /// Load `url` as the address bar does, or the current document again (`None`). It returns at once: the old document ends, the ticks
    /// load the next one, and the window shows the old pixels until then. A `url` that is the document URL with a fragment stays in the
    /// document (`Browser::navigate_same_document`). `Err`: the page has no session.
    pub fn navigate(&mut self, url: Option<&str>) -> Result<(), String> {
        if !matches!(self.source, Source::Session(_)) {
            return Err("a page without a session cannot navigate".into());
        }
        // A navigation ends the idle period (`Browser::note_input`); a new document starts its own.
        if let Some(b) = self.browser() {
            b.note_input();
        }
        // Only the fragment differs: the same document goes on, as in Chrome.
        if let (Some(u), Some(b)) = (url, self.browser())
            && b.navigate_same_document(u).map_err(|e| format!("the page stopped: {e:?}"))?
        {
            self.touched();
            return Ok(());
        }
        // The old document ends in `Session::navigate`: its frame goes first, the pixels stay.
        self.release_frame();
        let Source::Session(s) = &mut self.source else { unreachable!("checked") };
        let stop = s.navigate(url).stop;
        self.touched();
        match stop {
            SessionStop::LoadFailed(why) => Err(format!("the document did not load: {why}")),
            SessionStop::Page(crate::Stop::Fatal(f)) => Err(format!("the page stopped: {f:?}")),
            _ => Ok(()),
        }
    }

    /// Go back (`-1`) or forward (`1`) in the history, as the mouse buttons of the window do. It returns at once, as `navigate` does.
    pub fn go(&mut self, delta: i32) -> Result<(), String> {
        if self.history_go(delta) { Ok(()) } else { Err("no history to go to".into()) }
    }

    /// The elements that match `selector` now, in the document and in its shadow trees (a locator reaches into components).
    pub fn query_all(&mut self, selector: &str) -> Result<Vec<Handle>, String> {
        let doc = self.doc_id();
        if self.browser().is_none() {
            return Err(self.no_document());
        }
        let b = self.browser().expect("checked");
        match b.query_all_deep(selector) {
            Ok(list) => Ok(list.into_iter().map(|node| Handle { doc, node }).collect()),
            Err(AnyFault::New(Fault::Throw(_))) => Err(format!("the selector is not valid: {selector}")),
            Err(e) => Err(format!("the query failed: {e:?}")),
        }
    }

    /// Read the document and the frame of the window (made now if the page changed). `None`: no document, or the page cannot be laid
    /// out (the reason is the last of `errors`).
    #[track_caller]
    pub fn inspect<R>(&mut self, f: impl FnOnce(&Document, &Frame) -> R) -> Option<R> {
        self.frame_now()?;
        let Page { source, frame, .. } = self;
        let doc = source.browser()?.document();
        let doc = doc.borrow();
        Some(f(&doc, frame.as_ref()?))
    }

    /// Is the handle from the document of now, and is its node connected?
    pub fn connected(&mut self, h: Handle) -> bool {
        if h.doc != self.doc_id() {
            return false;
        }
        let Some(b) = self.browser() else { return false };
        let doc = b.document();
        let doc = doc.borrow();
        let mut cur = Some(h.node);
        while let Some(c) = cur {
            if c == doc.root() {
                return true;
            }
            cur = doc.parent_or_host(c);
        }
        false
    }

    /// `tag#id.class` of the element, at most 80 characters.
    pub fn describe(&mut self, h: Handle) -> String {
        self.browser().map_or_else(String::new, |b| b.describe(h.node))
    }

    /// Is the element disabled: HTML `disabled` (also by a `fieldset`), or `aria-disabled="true"` on it or an ancestor?
    pub fn disabled(&mut self, h: Handle) -> bool {
        if self.disabled_control(h) {
            return true;
        }
        let Some(b) = self.browser() else { return false };
        let doc = b.document();
        let doc = doc.borrow();
        let aria = doc.find_atom("aria-disabled");
        let mut cur = Some(h.node);
        while let Some(c) = cur {
            if aria.and_then(|a| doc.attr(c, a)).is_some_and(|v| v.eq_ignore_ascii_case("true")) {
                return true;
            }
            cur = doc.parent_or_host(c);
        }
        false
    }

    /// Is the element a disabled control: HTML `disabled`, also by a `fieldset`? It gets no click, so `force_aria` does not apply.
    pub fn disabled_control(&mut self, h: Handle) -> bool {
        self.browser().is_some_and(|b| b.is_disabled_control(h.node))
    }

    /// The disabled check of `actionable` and `focus`: with `force_aria`, only a disabled control is refused.
    fn refused_disabled(&mut self, h: Handle) -> bool {
        if self.force_aria { self.disabled_control(h) } else { self.disabled(h) }
    }

    /// The value of an `<input>` or `<textarea>`.
    pub fn value(&mut self, h: Handle) -> Option<String> {
        self.browser().and_then(|b| b.input_value(h.node))
    }

    /// The labels of the selected options of a `<select>`, or `None` for another element.
    pub fn selected_labels(&mut self, h: Handle) -> Option<Vec<String>> {
        self.browser().and_then(|b| b.selected_labels(h.node))
    }

    /// The checked state of a native checkbox or radio, else `aria-checked="true"` of an ARIA checkable widget (a switch, say).
    pub fn checked(&mut self, h: Handle) -> bool {
        match self.aria_checked(h) {
            Some(on) => on,
            None => self.browser().is_some_and(|b| b.input_checked(h.node)),
        }
    }

    /// For an element that is not an `<input>` and has a checkable ARIA role: is its `aria-checked` "true"? Else `None`.
    fn aria_checked(&mut self, h: Handle) -> Option<bool> {
        let b = self.browser()?;
        let doc = b.document();
        let doc = doc.borrow();
        let get = |name| doc.find_atom(name).and_then(|a| doc.attr(h.node, a));
        let role = get("role")?.split_whitespace().next()?;
        let checkable = matches!(role, "checkbox" | "radio" | "switch" | "menuitemcheckbox" | "menuitemradio");
        (checkable && !doc.is_html(h.node, "input")).then(|| get("aria-checked").is_some_and(|v| v.trim() == "true"))
    }

    pub fn focused(&mut self, h: Handle) -> bool {
        h.doc == self.doc_id() && self.browser().and_then(|b| b.active_element().ok().flatten()) == Some(h.node)
    }

    /// Is it a password `<input>`? A driver redacts what it types there.
    pub fn is_password(&mut self, h: Handle) -> bool {
        let Some(b) = self.browser() else { return false };
        let doc = b.document();
        let doc = doc.borrow();
        doc.is_html(h.node, "input") && crate::browser_dom::input_kind(&doc, h.node) == "password"
    }

    /// The border box of the element in window pixels (what `getBoundingClientRect` gives on the frame of the window), when it is
    /// rendered: a box with a size, and not `visibility: hidden`. Else why it is hidden.
    #[track_caller]
    pub fn visible_box(&mut self, h: Handle) -> Result<bare_layout::fragment::Rect, Refusal> {
        if !self.connected(h) {
            return Err(Refusal::Detached);
        }
        if self.frame_now().is_none() {
            return Err(Refusal::NoPage(self.errors.last().cloned().unwrap_or_else(|| "no layout".into())));
        }
        let (mut hidden, mut rect) = (false, None);
        self.scroll_with(|g, s| {
            hidden = matches!(g.styles.style(h.node).map(|st| st.get(Property::Visibility)), Some(Css::Keyword(Keyword::Hidden | Keyword::Collapse)));
            rect = g.client_rect(s, h.node);
            false
        });
        // A plain inline element has no box fragment, only text fragments: use its first line rectangle (as `getClientRects` does).
        if rect.is_none() && !hidden {
            rect = self.browser().and_then(|b| b.inline_rects(h.node).into_iter().find(|r| r.w > 0.0 && r.h > 0.0));
        }
        match rect {
            _ if hidden => Err(Refusal::Hidden("visibility: hidden")),
            Some(r) if r.w > 0.0 && r.h > 0.0 => Ok(r),
            Some(_) => Err(Refusal::Hidden("its box has no size")),
            None => Err(Refusal::Hidden("it has no box (display: none, or not rendered)")),
        }
    }

    /// The nodes among `nodes` whose box lies outside the window (a box with no layout is not listed). One pass, no scroll.
    pub fn offscreen(&mut self, nodes: &[NodeId]) -> std::collections::HashSet<NodeId> {
        let mut out = std::collections::HashSet::new();
        if nodes.is_empty() {
            return out;
        }
        self.scroll_with(|g, s| {
            let (w, h) = g.window;
            for &n in nodes {
                if let Some(r) = g.client_rect(s, n).filter(|r| r.w > 0.0 && r.h > 0.0)
                    && (r.x + r.w <= 0.0 || r.y + r.h <= 0.0 || r.x >= w || r.y >= h)
                {
                    out.insert(n);
                }
            }
            false
        });
        out
    }

    /// The point where a user clicks the element, after the checks of the header; scrolls it into view if needed.
    pub fn actionable(&mut self, h: Handle) -> Result<(f64, f64), Refusal> {
        self.visible_box(h)?;
        if self.refused_disabled(h) {
            return Err(Refusal::Disabled);
        }
        self.reveal(h, Align::IfNeeded);
        match self.click_point(h) {
            // A sticky or fixed bar covers it: center it, as a user scrolls it clear of the bar, and look again.
            Err(Refusal::Covered { .. }) if self.reveal(h, Align::Center) => self.click_point(h),
            r => r,
        }
    }

    /// The center of the part of `h` in the window, if `h` is topmost there.
    fn click_point(&mut self, h: Handle) -> Result<(f64, f64), Refusal> {
        let r = self.visible_box(h)?;
        let mut view = (0.0, 0.0);
        self.scroll_with(|g, _| {
            view = g.view();
            false
        });
        let (x0, y0, x1, y1) = (r.x.max(0.0), r.y.max(0.0), (r.x + r.w).min(view.0), (r.y + r.h).min(view.1));
        if x0 >= x1 || y0 >= y1 {
            return Err(Refusal::Hidden("no part of it is in the window (a clip or an overflow hides it)"));
        }
        let (x, y) = (((x0 + x1) / 2.0) as f64, ((y0 + y1) / 2.0) as f64);
        self.cover_check(h, x, y)?;
        Ok((x, y))
    }

    /// Bring `h`, or its nearest ancestor with a box when it is an inline element, into view with `align` on both axes. True: it moved.
    fn reveal(&mut self, h: Handle, align: Align) -> bool {
        let moved = self.scroll_with(|g, s| {
            let mut n = h.node;
            while g.client_rect(s, n).is_none() && let Some(p) = g.doc.parent_or_host(n) {
                n = p;
            }
            g.reveal(s, n, align, align)
        });
        if moved {
            self.send_scroll_events();
            self.rehover();
        }
        moved
    }

    /// Is the topmost element at the point `(x, y)` the element `h` or inside it? Else `Covered`.
    fn cover_check(&mut self, h: Handle, x: f64, y: f64) -> Result<(), Refusal> {
        let top = self.hit(x, y);
        let doc = self.browser().map(|b| b.document()).ok_or(Refusal::Detached)?;
        let inside = {
            let doc = doc.borrow();
            let mut cur = top;
            while let Some(c) = cur.filter(|&c| c != h.node) {
                cur = doc.parent_or_host(c);
            }
            cur.is_some()
        };
        if !inside {
            let by = top.map_or_else(|| "nothing (pointer-events: none)".to_string(), |t| self.describe(Handle { doc: h.doc, node: t }));
            return Err(Refusal::Covered { by, top: top.map(|node| Handle { doc: h.doc, node }), at: (x.round() as i32, y.round() as i32) });
        }
        Ok(())
    }

    /// The layout that puts `top` over `h`, for the text of a `covered` failure: `layout: ` and the chain of `h`, then ` | ` and the chain
    /// of `top`. A chain goes from the element up to the first element that holds both, at most 4 elements. Each element gives its border
    /// box in window pixels, its `display`, and its `position`, offsets, margins, translation and `z-index` when they are set. A report
    /// that keeps only the error text can then rebuild the page.
    pub fn cover_layout(&mut self, h: Handle, top: Handle) -> String {
        let Some(b) = self.browser() else { return String::new() };
        let nodes: [Vec<NodeId>; 2] = {
            let doc = b.document();
            let doc = doc.borrow();
            let up = |n: NodeId| std::iter::successors(Some(n), |&c| doc.parent_or_host(c)).collect::<Vec<_>>();
            let (a, t) = (up(h.node), up(top.node));
            let cut = |c: &[NodeId], other: &[NodeId]| c.iter().position(|n| other.contains(n)).map_or(c.len(), |i| i + 1).min(4);
            [a[..cut(&a, &t)].to_vec(), t[..cut(&t, &a)].to_vec()]
        };
        let mut chains = nodes.map(|c| c.into_iter().map(|n| (n, b.describe(n))).collect::<Vec<_>>());
        let init = bare_css::cascade::ComputedStyle::initial();
        self.scroll_with(|g, s| {
            for (n, text) in chains.iter_mut().flatten() {
                if let Some(r) = g.client_rect(s, *n) {
                    text.push_str(&format!(" {},{} {}x{}", r.x.round(), r.y.round(), r.w.round(), r.h.round()));
                }
                let Some(st) = g.styles.style(*n) else { continue };
                let word = |v: Css| match v {
                    Css::Keyword(k) => k.name().to_string(),
                    Css::Length(bare_css::values::Length::Px(px)) => format!("{px}px"),
                    Css::Number(x) => format!("{x}"),
                    v => format!("{v:?}"),
                };
                text.push(' ');
                text.push_str(&word(st.get(Property::Display)));
                for p in [Property::Position, Property::Top, Property::Bottom, Property::MarginTop, Property::MarginBottom, Property::TranslateX, Property::TranslateY, Property::ZIndex] {
                    let v = st.get(p);
                    if v != init.get(p) && !matches!(v, Css::Length(bare_css::values::Length::Px(0.0))) {
                        text.push_str(&format!(" {} {}", p.name(), word(v)));
                    }
                }
            }
            false
        });
        let [a, t] = chains.map(|c| c.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join(" < "));
        format!("layout: {a} | {t}")
    }

    /// For a pointer action on an element of a frame: the point `pt` of the page of the frame, as it falls in this page through the
    /// iframe `h`. The iframe scrolls into view first. It fails like an element of this page does: `Hidden` when the point is outside the
    /// window or the box of the iframe, `Covered` when something else than the iframe is topmost there. The page of the frame does not see it.
    pub fn through_frame(&mut self, h: Handle, pt: (f64, f64)) -> Result<(f64, f64), Refusal> {
        self.visible_box(h)?;
        self.reveal(h, Align::IfNeeded);
        let r = self.visible_box(h)?;
        let (mut view, mut edge) = ((0.0, 0.0), (0.0, 0.0));
        self.scroll_with(|g, _| {
            view = g.view();
            // The page of the frame starts inside the border and the padding.
            let px = |a, b| g.styles.style(h.node).map_or(0.0, |s| s.px(a).max(0.0) + s.px(b).max(0.0));
            edge = (px(Property::BorderLeftWidth, Property::PaddingLeft), px(Property::BorderTopWidth, Property::PaddingTop));
            false
        });
        let (x, y) = ((r.x + edge.0) as f64 + pt.0, (r.y + edge.1) as f64 + pt.1);
        if x < 0.0 || y < 0.0 || x >= (r.x + r.w).min(view.0) as f64 || y >= (r.y + r.h).min(view.1) as f64 {
            return Err(Refusal::Hidden("the point of the target is outside the window or the box of its frame (a clip or an overflow hides it)"));
        }
        self.cover_check(h, x, y)?;
        Ok((x, y))
    }

    /// Settle what a frame of the window settles: the hover of a still pointer after the boxes moved under it (Chrome's fake mouse move).
    /// The window does it before each frame; a driver with no window does it after each action.
    pub fn after_action(&mut self) {
        self.patience.acts += 1;
        if let Some(b) = self.browser() {
            b.judge_fast();
        }
        self.rehover();
    }

    /// A user click on the element: the pointer moves to the point of `actionable`, the left button goes down and up. Gives the point.
    pub fn click(&mut self, h: Handle) -> Result<(f64, f64), Refusal> {
        let (mut x, mut y) = self.actionable(h)?;
        // A driver click is one click: two driver clicks at one point are not a double click (as the CDP click of Playwright).
        if let Some(b) = self.browser() {
            b.forget_pointer();
        }
        let mods = Mods::default();
        // A page with touch gets a tap: no pointer move first, so nothing can move the element before the finger lands.
        if self.browser().is_some_and(|b| b.has_touch()) {
            self.tap(x, y, 1, mods);
            self.after_action();
            return Ok((x, y));
        }
        self.handle(Event::PointerMove { x, y, buttons: 0, mods });
        // The move lets the page run (a fetch that fills a list, a `pointermove` listener): it may have moved the element. When it is not under
        // the pointer any more, aim again, so that the button does not go down on the place where it was. When it cannot be aimed at any more,
        // the first point stays. The hit test below is the one that the button makes next, so it costs nothing more.
        self.frame_now();
        let top = self.hit(x, y);
        let under = self.browser().is_some_and(|b| {
            let doc = b.document();
            let doc = doc.borrow();
            let mut cur = top;
            while let Some(c) = cur.filter(|&c| c != h.node) {
                cur = doc.parent_or_host(c);
            }
            cur.is_some()
        });
        if !under
            && let Ok(point) = self.actionable(h)
        {
            (x, y) = point;
            self.handle(Event::PointerMove { x, y, buttons: 0, mods });
        }
        self.handle(Event::PointerButton { x, y, button: 0, buttons: 1, pressed: true, mods });
        self.handle(Event::PointerButton { x, y, button: 0, buttons: 0, pressed: false, mods });
        self.after_action();
        Ok((x, y))
    }

    /// A double click: the pointer moves to the point of `actionable`, the left button goes down and up twice at once (`dblclick` fires).
    pub fn dblclick(&mut self, h: Handle) -> Result<(f64, f64), Refusal> {
        let (x, y) = self.actionable(h)?;
        if let Some(b) = self.browser() {
            b.forget_pointer();
        }
        let mods = Mods::default();
        if self.browser().is_some_and(|b| b.has_touch()) {
            self.tap(x, y, 1, mods);
            self.tap(x, y, 2, mods);
            self.after_action();
            return Ok((x, y));
        }
        self.handle(Event::PointerMove { x, y, buttons: 0, mods });
        for _ in 0..2 {
            self.handle(Event::PointerButton { x, y, button: 0, buttons: 1, pressed: true, mods });
            self.handle(Event::PointerButton { x, y, button: 0, buttons: 0, pressed: false, mods });
        }
        self.after_action();
        Ok((x, y))
    }

    /// Drag `from` onto `to`: the pointer moves to the center of `from`, the left button goes down, the pointer moves in 8 steps to the
    /// center of `to`, and the button goes up there. Pointer and mouse events reach the page on the way. When the press fell on a draggable
    /// element (`draggable`, a link, an image) and the pointer moved 4px, the HTML drag runs instead (`browser_ui/drag.rs`): `dragstart`,
    /// `drag`, `dragenter`, `dragover`, `drop` and `dragend`. Gives the point of `to`.
    pub fn drag(&mut self, from: Handle, to: Handle) -> Result<(f64, f64), Refusal> {
        const STEPS: u32 = 8;
        let (x0, y0) = self.actionable(from)?;
        if let Some(b) = self.browser() {
            b.forget_pointer();
        }
        let mods = Mods::default();
        self.handle(Event::PointerMove { x: x0, y: y0, buttons: 0, mods });
        self.frame_now();
        let mut src = self.hit(x0, y0).and_then(|t| self.browser().and_then(|b| b.drag_source(t)));
        self.handle(Event::PointerButton { x: x0, y: y0, button: 0, buttons: 1, pressed: true, mods });
        let (x1, y1) = match self.actionable(to) {
            Ok(p) => p,
            Err(r) => {
                self.handle(Event::PointerButton { x: x0, y: y0, button: 0, buttons: 0, pressed: false, mods });
                return Err(r);
            }
        };
        let mut dragging = false;
        for i in 1..=STEPS {
            let t = f64::from(i) / f64::from(STEPS);
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            if let Some(s) = src.filter(|_| !dragging && (x - x0).hypot(y - y0) >= 4.0) {
                dragging = self.drag_start(s, x, y);
                // A listener canceled `dragstart`: the press goes on as a plain pointer drag.
                src = src.filter(|_| dragging);
            }
            if dragging {
                self.drag_over(x, y);
            } else {
                self.handle(Event::PointerMove { x, y, buttons: 1, mods });
            }
            self.frame_now();
        }
        if dragging {
            self.drag_end(x1, y1);
            self.handle(Event::PointerMove { x: x1, y: y1, buttons: 0, mods });
        } else {
            self.handle(Event::PointerButton { x: x1, y: y1, button: 0, buttons: 0, pressed: false, mods });
        }
        self.after_action();
        Ok((x1, y1))
    }

    /// Move the pointer over the element (the point of `actionable`): `:hover` rules apply and `pointerover`, `mouseover`, `pointerenter`
    /// and `mouseenter` fire. No button goes down.
    pub fn hover(&mut self, h: Handle) -> Result<(f64, f64), Refusal> {
        let (x, y) = self.actionable(h)?;
        // A phone has no hover: a page with touch gets no pointer event and no mouse event.
        if !self.browser().is_some_and(|b| b.has_touch()) {
            self.handle(Event::PointerMove { x, y, buttons: 0, mods: Mods::default() });
        }
        self.after_action();
        Ok((x, y))
    }

    /// Put a checkbox, a radio or an ARIA checkable widget (a switch, say) in the state `on`: a click only when the state differs, then a
    /// check of the state.
    pub fn set_checked(&mut self, h: Handle, on: bool) -> Result<(), Refusal> {
        let kind = self.browser().and_then(|b| {
            let doc = b.document();
            let doc = doc.borrow();
            doc.is_html(h.node, "input").then(|| crate::browser_dom::input_kind(&doc, h.node))
        });
        if !matches!(kind, Some("checkbox" | "radio")) && self.aria_checked(h).is_none() {
            return Err(Refusal::Wrong("not_checkable", format!("{} is not a checkbox or a radio", self.describe(h))));
        }
        if self.checked(h) != on {
            self.click(h)?;
            if self.checked(h) != on {
                return Err(Refusal::Wrong("not_checked", format!("{} did not become {}checked after the click", self.describe(h), if on { "" } else { "un" })));
            }
        }
        Ok(())
    }

    /// Pick the options of a `<select>` by label, else value, and fire `input` and `change` (when the selection changed). The select
    /// must be rendered and enabled; no pointer moves, as a native list is not drawn by the page.
    pub fn select(&mut self, h: Handle, wanted: &[String]) -> Result<(), Refusal> {
        self.visible_box(h)?;
        if self.disabled(h) {
            return Err(Refusal::Disabled);
        }
        let is_select = self.browser().is_some_and(|b| b.document().borrow().is_html(h.node, "select"));
        if !is_select {
            return Err(Refusal::Wrong("not_select", format!("{} is not a select", self.describe(h))));
        }
        let r = self.browser().map(|b| b.drive_select(h.node, wanted));
        let Some(r) = r else { return Err(Refusal::NoPage("no document".into())) };
        let r = match r {
            Ok(Ok(out)) => Ok(out),
            Ok(Err(why)) => return Err(Refusal::Wrong("no_option", why)),
            Err(e) => Err(e),
        };
        self.after(r);
        self.after_action();
        Ok(())
    }

    /// Set the files of an `<input type=file>` from local paths and fire `input` and `change`. The input may be hidden (a page often hides
    /// it behind a button). A file over 100 MiB, or one that is not a regular file, is refused. The bytes are read when the page or a
    /// submit asks for them.
    pub fn upload(&mut self, h: Handle, paths: &[String]) -> Result<(), Refusal> {
        if !self.connected(h) {
            return Err(Refusal::Detached);
        }
        if self.disabled(h) {
            return Err(Refusal::Disabled);
        }
        let (kind, multiple) = self.browser().map_or((None, false), |b| {
            let doc = b.document();
            let doc = doc.borrow();
            let k = doc.is_html(h.node, "input").then(|| crate::browser_dom::input_kind(&doc, h.node));
            (k, doc.find_atom("multiple").is_some_and(|a| doc.attr(h.node, a).is_some()))
        });
        if kind != Some("file") {
            return Err(Refusal::Wrong("not_file_input", format!("{} is not a file input", self.describe(h))));
        }
        if paths.is_empty() || (paths.len() > 1 && !multiple) {
            return Err(Refusal::Wrong("one_file", format!("{} takes {}", self.describe(h), if paths.is_empty() { "at least one file" } else { "one file (it has no multiple attribute)" })));
        }
        let mut files = Vec::new();
        for p in paths {
            let bad = |why: String| Refusal::Wrong("bad_file", format!("{p}: {why}"));
            let meta = std::fs::metadata(p).map_err(|e| bad(e.to_string()))?;
            if !meta.is_file() {
                return Err(bad("not a regular file".into()));
            }
            if meta.len() > crate::browser_web::MAX_UPLOAD {
                return Err(bad(format!("{} bytes is over the {} MiB limit", meta.len(), crate::browser_web::MAX_UPLOAD >> 20)));
            }
            let path = bare_os::ipc::absolute(std::path::Path::new(p));
            let name = path.file_name().map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned());
            let modified_ms = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_millis() as f64);
            files.push(crate::browser::FileRef { path, name, modified_ms });
        }
        let r = self.browser().map(|b| b.drive_files(h.node, files));
        let Some(r) = r else { return Err(Refusal::NoPage("no document".into())) };
        self.after(r);
        self.after_action();
        Ok(())
    }

    /// Type `text` into a field as a user does: click it, select its text with Control+A (so the new text replaces it), then press one key
    /// for each character (a line feed is Enter). Empty text clears the field with Backspace.
    pub fn type_text(&mut self, h: Handle, text: &str) -> Result<(), Refusal> {
        if self.is_date_input(h) {
            return self.fill_date(h, text).map(drop);
        }
        self.type_start(h, text.is_empty())?;
        for c in text.chars() {
            self.type_char(c);
        }
        self.after_action();
        Ok(())
    }

    /// Fill a field as Playwright `fill` does: `type_start` (the checks, the click, the select all; empty text clears), then the whole text as
    /// one edit (`insert_text`). The page sees one `beforeinput` and one `input` and no key events, so it renders once and not once for each
    /// character. `last_key`: the last character is a typed key (`type_char`), so a widget that waits for a key (autocomplete) sees one.
    /// Gives the field that has the focus (see `type_start`).
    pub fn fill_text(&mut self, h: Handle, text: &str, last_key: bool) -> Result<Handle, Refusal> {
        if self.is_date_input(h) {
            return self.fill_date(h, text);
        }
        let h = self.type_start(h, text.is_empty())?;
        let (head, last) = match text.char_indices().last() {
            Some((i, c)) if last_key => (&text[..i], Some(c)),
            _ => (text, None),
        };
        if !head.is_empty() {
            self.insert_text(head);
        }
        if let Some(c) = last {
            self.type_char(c);
        }
        self.after_action();
        Ok(h)
    }

    /// Is `h` a date or time `<input>` that the user can edit? It takes no keys: `fill_date` fills it.
    pub fn is_date_input(&mut self, h: Handle) -> bool {
        self.browser().is_some_and(|b| b.date_kind(h.node).is_some())
    }

    /// Fill a date or time `<input>` as Playwright `fill` does: the trimmed `text` must be a value that the field keeps as it is (2026-11-18,
    /// 2026-11, 2026-W47, 10:30, 2026-11-18T10:30; empty clears). Focus the field, set the value, then `input` and `change` fire. No key
    /// events: a person picks the date in a widget.
    pub fn fill_date(&mut self, h: Handle, text: &str) -> Result<Handle, Refusal> {
        self.visible_box(h)?;
        if self.disabled(h) {
            return Err(Refusal::Disabled);
        }
        let Some(kind) = self.browser().and_then(|b| b.date_kind(h.node)) else { return Err(Refusal::NotEditable) };
        let v = text.trim();
        if crate::browser_controls::sanitize(kind, false, v) != v {
            let like = match kind {
                "date" => "2026-11-18",
                "month" => "2026-11",
                "week" => "2026-W47",
                "time" => "10:30",
                _ => "2026-11-18T10:30",
            };
            return Err(Refusal::Wrong("malformed_value", format!("{} is a {kind} field: it takes a value such as {like}, not {v:?}", self.describe(h))));
        }
        self.focus(h)?;
        let r = self.browser().map(|b| b.drive_value(h.node, v.to_string()));
        if let Some(r) = r {
            self.after(r);
        }
        self.after_action();
        Ok(h)
    }

    /// Insert `text` at the focused element as one edit, as Chrome's `Input.insertText` (`Browser::ui_insert_text`).
    pub fn insert_text(&mut self, text: &str) {
        let r = self.browser().map(|b| b.ui_insert_text(text));
        if let Some(r) = r {
            self.after(r);
        }
    }

    /// The start of `type_text`: the checks, the click and the select all. `clear` also deletes the old text. A driver then sends one
    /// `type_char` in each tick, as a person types. Gives the field that has the focus: `h`, or the text field that a page script put in its
    /// place on the click (the Vue search of Wikipedia removes its input on focus and focuses a new one). The keys of a person go there too.
    pub fn type_start(&mut self, h: Handle, clear: bool) -> Result<Handle, Refusal> {
        self.visible_box(h)?;
        if self.disabled(h) {
            return Err(Refusal::Disabled);
        }
        let host = self.browser().is_some_and(|b| b.is_editing_host(h.node));
        if !host && !self.browser().is_some_and(|b| b.is_text_input(h.node)) {
            return Err(Refusal::NotEditable);
        }
        self.click(h)?;
        let h = if self.focused(h) { h } else { self.replaced(h).ok_or(Refusal::NoFocus)? };
        // An editing host has no value: it has content when it has a child.
        let filled = if host { self.browser().is_some_and(|b| b.has_children(h.node)) } else { self.value(h).is_some_and(|v| !v.is_empty()) };
        if filled {
            self.press("Control+a").expect("a known key");
            if clear {
                self.press("Backspace").expect("a known key");
            }
        }
        Ok(h)
    }

    /// The text field that has the focus when `h` left the document: a page script put it in the place of `h` (the Vue search of Wikipedia
    /// does this on focus). The keys of a person go to it, so a driver types on there. `None` while `h` is connected.
    pub fn replaced(&mut self, h: Handle) -> Option<Handle> {
        if self.connected(h) {
            return None;
        }
        let a = self.active()?;
        self.browser().is_some_and(|b| b.is_text_input(a.node)).then_some(a)
    }

    /// Give the element the focus, as `el.focus()` does, so that a key goes to it. Fails when it is hidden or disabled, or when it takes no focus.
    pub fn focus(&mut self, h: Handle) -> Result<(), Refusal> {
        self.visible_box(h)?;
        if self.refused_disabled(h) {
            return Err(Refusal::Disabled);
        }
        if !self.focused(h) {
            if let Some(b) = self.browser() {
                let _ = b.focus(h.node);
            }
            self.after_action();
        }
        if self.focused(h) { Ok(()) } else { Err(Refusal::NoFocus) }
    }

    /// The focused element, if any.
    pub fn active(&mut self) -> Option<Handle> {
        let doc = self.doc_id();
        self.browser().and_then(|b| b.active_element().ok().flatten()).map(|node| Handle { doc, node })
    }

    /// The count of the changes of the document (its `revision`): a driver compares two to tell that a key did something.
    pub fn revision(&mut self) -> u64 {
        self.browser().map_or(0, |b| b.document().borrow().revision())
    }

    /// What a search by text, role or label reads, as a key: which document, its tree and its text, and all that its styles come from
    /// (`Browser::render_key`). Two searches with the same key find the same. `None`: no document. It makes no frame.
    pub fn search_key(&mut self) -> Option<(usize, String, [u64; 8])> {
        let window = self.moving;
        let b = self.browser()?;
        // As `frame_now` does: what an animation shows now is a change of the page.
        let moved = b.motion_step(window);
        let key = b.render_key();
        self.stale |= moved;
        Some((self.doc_id(), self.kid.1.clone(), key))
    }

    /// The count of the edits of the text of the document (its `text_revision`). A key that types in an editing host moves it and not `revision`.
    pub fn text_revision(&mut self) -> u64 {
        self.browser().map_or(0, |b| b.document().borrow().text_revision())
    }

    /// The key events of one character at the focused element (a line feed is Enter).
    pub fn type_char(&mut self, c: char) {
        let mut buf = [0u8; 4];
        let spec = if c == '\n' { "Enter" } else { c.encode_utf8(&mut buf) };
        for e in key_events(spec).expect("one character is a key") {
            self.handle(e);
        }
    }

    /// Press a key at the focused element (see `key_events` for the spec). `Err` for a name that is not a key.
    pub fn press(&mut self, spec: &str) -> Result<(), String> {
        let events = key_events(spec).ok_or_else(|| format!("not a key: {spec}"))?;
        for e in events {
            self.handle(e);
        }
        self.after_action();
        Ok(())
    }

    /// Turn the wheel over the element (the center of its part in the window) or over the middle of the window: the pointer moves there
    /// first. `dx` and `dy` are CSS pixels, positive to the right and down. Gives whether something scrolled.
    pub fn wheel(&mut self, over: Option<Handle>, dx: f64, dy: f64) -> Result<bool, Refusal> {
        let (w, h) = self.size();
        let (x, y) = match over {
            Some(t) => {
                let r = self.visible_box(t)?;
                let (x0, y0, x1, y1) = (r.x.max(0.0), r.y.max(0.0), (r.x + r.w).min(w as f32), (r.y + r.h).min(h as f32));
                if x0 >= x1 || y0 >= y1 {
                    return Err(Refusal::Hidden("no part of it is in the window"));
                }
                (((x0 + x1) / 2.0) as f64, ((y0 + y1) / 2.0) as f64)
            }
            None => (w as f64 / 2.0, h as f64 / 2.0),
        };
        let mods = Mods::default();
        self.handle(Event::PointerMove { x, y, buttons: 0, mods });
        let moved = self.handle(Event::Wheel { x, y, dx, dy, mods }).redraw;
        self.after_action();
        Ok(moved)
    }

    /// The pixels of the frame that the window shows now.
    pub fn capture(&mut self) -> Canvas<'static> {
        let (w, h) = self.size();
        let pixels = self.paint().to_vec();
        if self.windowed {
            // A window page draws into the buffers of the window: it keeps no canvas of its own after the capture.
            self.canvas = Canvas::new(0, 0);
        }
        Canvas::from_vec(w, h, pixels)
    }

    /// A picture as wide as the window and `height` pixels tall, painted from layout without a scroll: from the top of the page
    /// (`top`), or from where the window is scrolled to (then a window box lies at the same place in the picture). `None`: no frame.
    pub fn capture_tall(&mut self, height: u32, top: bool) -> Option<Canvas<'static>> {
        self.frame_now()?;
        let mut canvas = Canvas::new(self.size().0, height.max(1));
        self.paint_at(&mut canvas, top).then_some(canvas)
    }

    /// The height of the whole page in pixels (at least the window), and how far it is scrolled down.
    pub fn page_height(&mut self) -> (u32, f32) {
        let win = self.size().1;
        let y = self.browser().map_or(0.0, |b| b.scroll().y);
        let page = self.frame_now().map_or(0.0, |f| f.areas.page.1);
        (win.max(page.ceil() as u32), y)
    }

    /// The console calls, listener errors, page errors and failed requests since the last call. The engine prints none of them.
    pub fn take_logs(&mut self) -> Vec<Log> {
        let mut out: Vec<Log> = self.errors.drain(..).map(|text| Log { level: if text.starts_with("listener") { "exception" } else { "page" }, text }).collect();
        if let Some(b) = self.browser() {
            for (level, text) in b.take_console() {
                out.push(Log { level, text });
            }
            for text in b.take_fetch_diagnostics() {
                out.push(Log { level: "fetch", text });
            }
            for r in b.take_reports() {
                out.push(Log { level: "exception", text: format!("listener of {}: {}", r.event_type, r.message) });
            }
        }
        out
    }
}

type Job = Box<dyn FnOnce(&mut Page) + Send>;
/// The way to send jobs to the window thread: the queue and the waker of its loop.
type Jobs = (mpsc::Sender<Job>, bare_window::Waker);

/// A page in a real Wayland window, on its own thread (with the big stack of the VM). A driver sends it jobs; the window loop runs each
/// one in `App::tick`, between input events, and draws a frame after it. Dropping the `Remote` closes the window.
pub struct Remote {
    tx: Option<mpsc::Sender<Job>>,
    waker: bare_window::Waker,
    thread: Option<std::thread::JoinHandle<()>>,
    ran: Ran,
}

/// How many rounds of the window loop ran a task of the page (`Page::tick`), and a signal for each.
type Ran = std::sync::Arc<(std::sync::Mutex<u64>, std::sync::Condvar)>;

/// The long rounds of a loop: how many, the longest, and how many took more than 16 ms (a missed frame at 60 Hz) and 50 ms (a long task).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ticks {
    pub n: u32,
    pub max: std::time::Duration,
    pub over_16: u32,
    pub over_50: u32,
}

impl Ticks {
    pub fn add(&mut self, d: std::time::Duration) {
        self.n += 1;
        self.max = self.max.max(d);
        self.over_16 += (d.as_micros() > 16_000) as u32;
        self.over_50 += (d.as_micros() > 50_000) as u32;
    }

    pub fn merge(&mut self, o: Ticks) {
        self.n += o.n;
        self.max = self.max.max(o.max);
        self.over_16 += o.over_16;
        self.over_50 += o.over_50;
    }
}

struct Hosted {
    page: Page,
    rx: mpsc::Receiver<Job>,
    /// Told once, when the first frame is drawn.
    ready: Option<mpsc::Sender<Result<Jobs, String>>>,
    jobs: Option<Jobs>,
    ran: Ran,
}

impl App for Hosted {
    fn scale(&mut self, scale: f32) {
        self.page.scale(scale);
    }
    fn resize(&mut self, w: u32, h: u32) {
        self.page.resize(w, h);
    }
    fn frame(&mut self, ctl: &mut Control, out: &mut [u32]) -> bool {
        if let (Some(r), Some(j)) = (self.ready.take(), self.jobs.take()) {
            let _ = r.send(Ok(j));
        }
        self.page.frame(ctl, out)
    }
    fn event(&mut self, event: Event, ctl: &mut Control) {
        self.page.event(event, ctl);
    }
    fn tick(&mut self, ctl: &mut Control) -> Option<Instant> {
        // One job in a round, so that each job, with its draw, is one tick (`round`). A job ran: the next round comes at once, for the
        // next job.
        let mut ran = false;
        if self.ready.is_none() {
            match self.rx.try_recv() {
                Ok(job) => {
                    job(&mut self.page);
                    ctl.redraw();
                    ran = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    ctl.close();
                    return None;
                }
            }
        }
        let (work, next) = self.page.tick();
        if work {
            ctl.redraw();
            *self.ran.0.lock().unwrap() += 1;
            self.ran.1.notify_all();
        }
        if ran { Some(Instant::now()) } else { [next, self.page.idle_wake()].into_iter().flatten().min() }
    }
    /// Each round of the window loop is one tick of `page.ticks`; a job takes them with `std::mem::take`.
    fn round(&mut self, busy: std::time::Duration) {
        self.page.ticks.add(busy);
    }
}

impl Remote {
    /// Load `url` in a new session with empty storage and show it in a window of `size`. The session shares the connections and the HTTP
    /// cache of `net` (`Page::open_in`): a job that opens another page with `Page::open_in(url, page.viewport(), &net)` on the window
    /// thread keeps them. Returns when the first frame is drawn. The storage is not `Send`: a job opens a page of the same profile with
    /// `Page::open_with(url, size, page.storage())` on the window thread.
    pub fn open(url: &str, size: (u32, u32), net: &bare_net::http::Client) -> Result<Remote, String> {
        Remote::open_with(url, size, net, None, None, None, None)
    }

    /// `open` that starts from a saved state (`None`: empty storage), and saves to `profile` (`Page::open_in_with`).
    #[allow(clippy::too_many_arguments)]
    pub fn open_with(url: &str, size: (u32, u32), net: &bare_net::http::Client, state: Option<crate::page::StorageState>, downloads: Option<crate::Downloads>, profile: Option<crate::profile::Profile>, emulation: Option<crate::emulation::Emulation>) -> Result<Remote, String> {
        let observe_ids = bare_observe::process::context();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (url, net) = (url.to_string(), net.fork());
        let ran = Ran::default();
        let ran2 = ran.clone();
        let stack = if cfg!(debug_assertions) { 64 << 20 } else { 8 << 20 };
        let thread = std::thread::Builder::new()
            .stack_size(stack)
            .spawn(move || {
                let _context = bare_observe::process::enter(observe_ids);
                let fail = |e: String, r: &mpsc::Sender<Result<_, String>>| drop(r.send(Err(e)));
                let t = Instant::now();
                let mut page = match Page::open_in_with(&url, size, &net, state.as_ref(), downloads, profile, emulation) {
                    Ok(p) => p,
                    Err(e) => return fail(e, &ready_tx),
                };
                // The load runs on the window thread before the loop: the first tick.
                page.ticks.add(t.elapsed());
                page.quiet = true;
                let config = bare_window::Config { title: "bare (driven)".into(), app_id: "bare".into(), size };
                let window = match bare_window::Window::open(&config) {
                    Ok(w) => w,
                    Err(e) => return fail(format!("window: {e}"), &ready_tx),
                };
                let (tx, rx) = mpsc::channel();
                let waker = window.waker();
                page.wake_on_done(move || waker.wake());
                let mut host = Hosted { page, rx, ready: Some(ready_tx.clone()), jobs: Some((tx, window.waker())), ran: ran2 };
                if let Err(e) = window.run(&mut host) {
                    fail(format!("window: {e}"), &ready_tx);
                }
            })
            .map_err(|e| format!("thread: {e}"))?;
        match ready_rx.recv() {
            Ok(Ok((tx, waker))) => Ok(Remote { tx: Some(tx), waker, thread: Some(thread), ran }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the window thread ended".into()),
        }
    }

    /// How many rounds of the window loop have run a task of the page.
    pub fn work_count(&self) -> u64 {
        *self.ran.0.lock().unwrap()
    }

    /// Sleep until `until`, or until the window loop runs a task of the page after `seen` (a value of `work_count`). The loop runs a
    /// reply as soon as it is in (`Page::wake_on_done`), so a driver that waits here sees it at once: `Page::tick` then asks for a
    /// call only each second.
    pub fn wait_work(&self, seen: u64, until: Instant) {
        let mut n = self.ran.0.lock().unwrap();
        while *n == seen {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            n = self.ran.1.wait_timeout(n, left).unwrap().0;
        }
    }

    /// Run `f` on the page, in the window loop, and give its result.
    pub fn call<R: Send + 'static>(&self, f: impl FnOnce(&mut Page) -> R + Send + 'static) -> Result<R, String> {
        let (tx, rx) = mpsc::sync_channel(1);
        let ids = bare_observe::process::context();
        self.tx.as_ref().ok_or("the window closed")?.send(Box::new(move |p| { let _context = bare_observe::process::enter(ids); drop(tx.send(f(p))) })).map_err(|_| "the window closed".to_string())?;
        self.waker.wake();
        rx.recv().map_err(|_| "the window closed".to_string())
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.tx = None;
        self.waker.wake();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
