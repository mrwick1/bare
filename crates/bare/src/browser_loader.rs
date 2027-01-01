//! The page script loader and task driver: it runs the classic scripts of a document in ONE realm, then drives the
//! tasks that those scripts queue (script loads, `fetch`, timers) until the page is quiet or a budget ends.
//!
//! Use: [`Browser::run_page`] with the real document URL, an HTTP client and [`PageLimits`]. It sets the realm's document
//! URL (`Browser::set_document_url`) before the first script, unless the caller set one of the same origin. With
//! `PageConfig::fetch` it also configures `fetch` (the page URL is its origin); with `None` the caller configured it.
//! A new document is a new `Browser`: [`crate::browser_session::Session`] does that (fresh realm, same `WebStorage`,
//! verified network load) and consumes [`Stop::Navigate`]. `run_page` alone never loads a second document.
//!
//! The document is pre-parsed (the whole DOM exists before the first script runs). So this is NOT the parser-blocking
//! model of HTML: a script cannot see a half-built DOM, a script that a blocking script writes with `document.write` runs after it (not
//! inside the call; one that another script writes never runs), and a script that removes a later
//! `<script>` does not stop it. The scheduling that is kept:
//! 0. Active style sheets are loaded first (`sheets.rs`).
//! 1. Blocking classic scripts (inline, and external with no `async`/`defer`) run one by one in document order. An external
//!    one is fetched at its turn. A microtask checkpoint follows each script (and each `error`/`load` event listener).
//! 2. `readyState` becomes `interactive` (`readystatechange`). Defer scripts run in document order.
//! 3. `DOMContentLoaded` is dispatched at the document (bubbles to the window).
//! 4. Async scripts run as separate tasks, in document order. In a split document each one runs when it is in, also while the
//!    parser waits for a script. Then rounds of tasks: queued scripts, `fetch` requests, timers, each category at most `batch` tasks per
//!    round, so a zero-delay timer loop cannot starve the network or scripts. When no script is queued, `readyState`
//!    becomes `complete` and `load` is dispatched at the window (it does not wait for timers or `fetch`).
//! 5. The page is settled when nothing is queued and no task that blocks is within `quiet`. A quiet recurring timer or frame
//!    loop does not block (the rule is in the header of `browser_session.rs`; the code is `Browser::blocks_settle`).
//!
//! Same-document traversal and fragment tasks (`popstate`, `hashchange`) are a fourth task category of each round.
//! A navigation request (`location.assign/replace/reload`, `history.go(0)`) ends the run before the next script, event,
//! task or checkpoint: [`Stop::Navigate`]. The task that asked finishes (its microtask checkpoint too). A fatal error in
//! that task wins. No old callback runs after it.
//!
//!
//! KNOWN LIMITATION (kept on purpose): scheduling follows a pre-parsed DOM, not the arrival times of a real browser.
//! Blocking, then defer, then async scripts run in document order (split documents: async scripts by arrival). A real browser runs
//! async scripts in the order of arrival, and may run them before the parser ends. A page that depends on that order (a runtime chunk that must run
//! before or after others) can behave differently here.
//!
//! Scripts
//! - A `type=module` script runs as a module (`browser_loader/modules.rs`: deferred, `async`, `import`, import maps, `import()`).
//!   A `nomodule` classic script is skipped (`resources::discover`). Other `type` values are data. Every `<script>` element runs separately, even
//!   when two elements name one URL (the bytes are fetched once: they are kept for the repeats and freed after the last).
//! - A response is used only as `resources::fetch` allows: 2xx, a JavaScript `Content-Type` (a 404 or HTML page never runs),
//!   no `Content-Encoding` that `bare_net` cannot undo (it undoes gzip, deflate and br), size caps. A failed external script is never run. It gets an `error` event, a successful one
//!   a `load` event (also when the script threw). Inline scripts get no event. Events go through the DOM dispatch: listeners
//!   and `onload`/`onerror` handlers run as normal listeners.
//! - `document.currentScript` is the element while its script runs (inline, external, dynamic) and through the microtask checkpoint
//!   that follows it, else `null`. It is cleared when the script throws too (after the checkpoint). A module script never sets it. `document.readyState` is `loading`, `interactive` or `complete`.
//! - A script that throws is reported (`Browser::take_reports`, event type `error`) and loading goes on. `window.onerror` and
//!   `ErrorEvent` are absent. Diagnostics hold only the error name.
//! - A script budget (`Limit` of steps, call depth, nesting depth, statement frames, jobs of one checkpoint) ends only the task that
//!   hit it (`Browser::survive`): one console error, the DOM as it is, the run goes on. Aborts have no limit.
//! - Fatal: any `Unsupported`, any other `Limit` (host caps, heap, memory) or heap fault. The run stops at once
//!   and no JS runs and no I/O starts after that (a second `run_page` returns the same stop).
//!
//! Dynamic scripts (`document.createElement('script')`)
//! - `HTMLScriptElement` has `src`, `type`, `async`, `defer`, `text`, `onload`, `onerror`. Inserting a connected classic
//!   script (or a subtree that holds one), and setting `src` on a connected script that has not started, "prepares" it once.
//!   The element is marked started, so removing and inserting it again runs nothing. `src`, `type` and the inline text are
//!   read at that moment. An empty `src` or one that does not resolve to http(s) queues an `error` event.
//! - External dynamic scripts are tasks. Each runs when its download is in, so a slow one holds no other (of those that are in, the first
//!   inserted runs first). Scripts with `async = false` run in the order of insertion. The `async` property gives only the attribute.
//!   Inline dynamic scripts cannot run inside `appendChild` (the engine does not nest scripts). They run before the next
//!   microtask job (`Host::between_jobs`), so a promise continuation of the inserting code sees what they define. Code after
//!   `appendChild` in the same job still runs first. A script that throws is reported and the run goes on.
//! - The URL base is the document base (`<base href>` or the page URL). A pending script element is a GC root until it has run.
//!
//! Budgets (`PageLimits`): tasks, rounds, wall time, fetches and bytes (`resources::Limits`), pending dynamic scripts and their
//! inline bytes, kept diagnostics. A blocking socket call is not interrupted: one read can pass `max_time` by the client timeout.
//! Style sheets: the driver fetches the active static and added sheets and supplies them to `getComputedStyle` before the next script
//! (`browser_loader/sheets.rs` has the rules, the order and the caps). Their downloads share the fetch and byte budgets above. A
//! sheet that a script adds and that has not loaded adds no rules to a read in the same task (Chrome does the same).
//! Preload links: a connected `<link rel=preload>` that a script added is fetched by its `as` and gets `load` or `error` as a task
//! (`browser_loader/preload.rs`).
//! Not here: `window.onload`, `DOMContentLoaded` for scripts that were added late, `defer` on dynamic scripts,
//! `integrity`, `crossorigin`, `nonce`, CSP, `<noscript>`, a service worker.

use crate::eng::{Eng, Fault, Ops, Val};
use crate::browser_sources::Roots;
use crate::browser::{Browser, Dom, IdHash, Listener, R, Survive, Target as EvTarget};
use crate::browser_scoped::*;
use crate::browser_dom as nd;
use crate::browser_fetch::{FetchConfig, FetchLimits};
use crate::browser_navigation::NavigationRequest;
use crate::resources::{self, Expect, JS_TYPES, Kind, Limits, LoadError, Source, Timing, WS};
use bare_html::dom::{NodeData, NodeId};
use bare_js_api::{Args, Local};
use bare_net::http::Client;
use bare_net::parallel::Task;
use bare_url::Url;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

mod modules;
mod preload;
#[cfg(test)]
#[path = "browser_loader/diagnostic_tests.rs"]
mod diagnostic_tests;
#[cfg(test)]
mod preload_tests;
#[cfg(test)]
mod parallel_tests;
#[cfg(test)]
mod module_size_tests;
#[cfg(test)]
mod module_too_big_tests;
#[cfg(test)]
#[cfg(test)]
mod close_tests;
mod scan;
mod sheets;
#[cfg(test)]
mod sheets_tests;
pub use preload::PreloadStats;
pub use sheets::CssStats;
pub(crate) use scan::Scan;

// ---------------------------------------------------------------------------------------------- public types

/// Bounds of one `run_page`. Each is checked before the thing grows or starts.
#[derive(Clone, Debug)]
pub struct PageLimits {
    /// References, distinct URLs, one resource, all kept text. `max_time` here is not used: see `max_time` below.
    pub resources: Limits,
    /// All tasks together: scripts, network tasks, timers, messages.
    pub max_tasks: usize,
    /// Loop rounds after the page is parsed.
    pub max_rounds: usize,
    /// Wall time of the whole run.
    pub max_time: Duration,
    /// Tasks of one kind in one round.
    pub batch: usize,
    /// Stop when nothing is queued and the next timer is further away than this.
    pub quiet: Duration,
    /// The bytes of the inline text of the dynamic scripts that wait to run. Their count needs no cap: each script element waits once,
    /// and the DOM caps the elements.
    pub max_pending_script_bytes: usize,
    /// Collect the heap every this many rounds, besides the collections that `Browser::collect_due` asks for. 0: only those.
    pub collect_every: usize,
    /// Kept diagnostics. More are counted, not kept.
    pub max_diagnostics: usize,
    /// Live: the most work that one turn does before it gives the thread back (`SLICE`).
    pub slice: Duration,
    /// Fill `PageResult::idle_timers`, `idle_frames` and `idle_callbacks` at a settled stop. Off: a settled turn walks no task.
    pub report_idle: bool,
}

impl Default for PageLimits {
    fn default() -> Self {
        PageLimits {
            resources: Limits::default(),
            max_tasks: 100_000,
            max_rounds: 100_000,
            max_time: Duration::from_secs(60),
            batch: 8,
            quiet: Duration::from_secs(1),
            max_pending_script_bytes: 8 << 20,
            collect_every: 0,
            max_diagnostics: 64,
            slice: SLICE,
            report_idle: false,
        }
    }
}

pub struct PageConfig {
    /// The real document URL (http or https). Relative script URLs resolve against it (or against `<base href>`).
    pub url: String,
    /// The client that downloads scripts. `Client::new()` trusts the OS roots; a test passes `Client::with_roots`.
    pub client: Client,
    pub limits: PageLimits,
    /// The client and limits of `fetch` for this page. `Some` makes `run_page` configure `fetch` with the page URL as its
    /// origin (so a page URL and a `fetch` origin cannot differ). `None` keeps what the caller configured.
    pub fetch: Option<(Client, FetchLimits)>,
}

/// Why a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Nothing is queued and no timer is near.
    Settled,
    TaskBudget,
    RoundBudget,
    TimeBudget,
    /// A script asked for a new document (`location.assign`, `replace`, `reload`, `history.go(0)`, a changed `location.href`
    /// or `search`). The run ended at once: no old timer, event, script or `fetch` runs after it. Only a driver that loads
    /// documents ([`crate::browser_session::Session`]) acts on it. A fatal error in the same task wins over it.
    Navigate(NavStop),
    Fatal(Fatal),
    /// Only from [`crate::browser_session::Session::resume`]: step `n` found no element (or its selector was bad). Nothing
    /// after that step ran. The page is intact and the session is not ended.
    NoTarget(usize),
}

/// One input of [`crate::browser_session::Session::resume`]: a selector (first match, as `querySelector`) and what to do with
/// the element. `Click`, `Type` and `Key` act like a user (`browser_drive.rs`): the events, the focus changes and the default
/// actions of Chrome, so a React or Radix page sees what it sees in a browser. `Submit` stays the dispatch-only call of `browser.rs`.
#[derive(Clone, Copy, Debug)]
pub enum Input<'a> {
    /// Scroll the element into view if needed, move the pointer to the center of its visible part, press the left button and release it. The
    /// events go to the top element at that point, as for a user. When that is not the element or a child of it, the click is listed in
    /// [`PageResult::intercepted`].
    Click(&'a str),
    /// A text `<input>` or a `<textarea>` and the text: focus it, replace its text, one key press for each character.
    /// Another element is `Fatal::Unsupported`.
    Type(&'a str, &'a str),
    /// `submit` at a form, dispatch only.
    Submit(&'a str),
    /// A key (`Enter`, `Shift+Tab`, `a`, ...) pressed and released. The selector `""` or `"-"` means the focused element,
    /// any other selector is focused first.
    Key(&'a str, &'a str),
}

/// The request of [`Stop::Navigate`]. `Debug` prints the kind and `origin + path` only: a query, a fragment or a
/// credential in the URL never reaches a log.
#[derive(Clone, PartialEq, Eq)]
pub struct NavStop(pub NavigationRequest);

impl std::fmt::Debug for NavStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let to = crate::browser_doc_url::label_of(&self.0.url).unwrap_or_else(|| "bad url".into());
        write!(f, "{:?} {to}", self.0.kind)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fatal {
    /// The engine or the host does not do this yet (a label, never source).
    Unsupported(&'static str),
    /// A hard cap of the evaluator or the host. The name of the cap.
    Limit(String),
    /// The heap variant name, without its payload.
    Heap(&'static str),
    /// A microtask job failed in a way that cannot be undone, or a checkpoint threw.
    Poisoned,
    /// The URL or the page could not be set up.
    Setup(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageResult {
    pub stop: Stop,
    /// `loading`, `interactive` or `complete`.
    pub ready_state: &'static str,
    /// Script runs (a repeated element counts each time).
    pub scripts_run: usize,
    /// Scripts that threw (reported, loading went on).
    pub script_throws: usize,
    /// External scripts that did not load and were not run.
    pub load_errors: usize,
    pub tasks: usize,
    pub rounds: usize,
    pub fetches: usize,
    /// Bytes of script and style sheet text downloaded.
    pub bytes: usize,
    /// Style sheet loading (see `browser_loader/sheets.rs`). Its fetches and bytes are also in `fetches` and `bytes`.
    pub css: CssStats,
    /// `<link rel=preload>` loading (see `browser_loader/preload.rs`). Its fetches and bytes are also in `fetches` and `bytes`.
    pub preload: PreloadStats,
    /// Short sanitized lines (origin and path of a script, an error name, a label): never source, headers, bodies or queries.
    pub diagnostics: Vec<String>,
    pub dropped_diagnostics: usize,
    /// Only when `stop` is `Settled`: the period in ms of each recurring timer that the settle rule skipped, in due order.
    pub idle_timers: Vec<u32>,
    /// Only when `stop` is `Settled`: a quiet `requestAnimationFrame` loop was left running.
    pub idle_frames: bool,
    /// Only when `stop` is `Settled`: live `requestIdleCallback` callbacks of a quiet idle chain that the settle rule skipped.
    pub idle_callbacks: usize,
    /// The `Input::Click` steps that did not reach the selected element: another element was on top at the center of it.
    pub intercepted: Vec<Intercept>,
    /// Tasks in this run that a script budget aborted (`Browser::survive`). The page went on after each.
    pub aborted: usize,
}

/// A click that a user would make on another element than the selected one (an overlay, a modal, a `pointer-events: none` page).
/// The events went to that element, as in Chrome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intercept {
    /// The index of the step in the `resume` call.
    pub step: usize,
    /// The selector of the step.
    pub target: String,
    /// The element that got the click: `tag#id.class`, at most 80 characters.
    pub hit: String,
    /// The point of the click, in window pixels.
    pub at: (i32, i32),
}

// ---------------------------------------------------------------------------------------------- host state

enum Ext {
    /// With its key in `Net::started`.
    Fetch(NodeId, resources::Target, String),
    /// `src` is empty or does not resolve: an `error` event.
    Fail(NodeId),
    /// `src` is a `blob:` URL of the Blob URL store: its text, or the reason it cannot be read. It runs in its turn, with no download.
    Text(NodeId, Result<String, String>),
}

/// The state that the DOM host needs: script elements, the lifecycle, the queues of dynamic scripts.
#[derive(Default)]
pub(crate) struct Scripts<E: Eng> {
    enabled: Cell<bool>,
    pub(crate) proto: OnceCell<<E as Eng>::Obj>,
    fixed: RefCell<Vec<<E as Eng>::Obj>>,
    /// 0 `loading`, 1 `interactive`, 2 `complete`.
    ready: Cell<u8>,
    current: Cell<Option<NodeId>>,
    write_open: Cell<bool>,
    write_anchor: Cell<Option<(NodeId, Option<NodeId>, Option<NodeId>)>>,
    /// The script whose `document.write` runs, and the scripts that such writes made: (the writer, the new script). See `Run::take_written`.
    writing: Cell<Option<NodeId>>,
    written: RefCell<Vec<(NodeId, NodeId)>>,
    pub(crate) base: RefCell<Option<String>>,
    started: RefCell<HashSet<NodeId>>,
    inline: RefCell<VecDeque<(NodeId, String)>>,
    /// With `true`: a script with `async = false`. Such scripts run in the order of insertion. Any other one runs when it is in.
    external: RefCell<VecDeque<(Ext, bool)>>,
    /// The scripts whose `async` a script set to false: the "force async" flag of the element is off.
    unforced: RefCell<HashSet<NodeId>>,
    pending_bytes: Cell<usize>,
    /// The most bytes of pending inline text (`PageLimits::max_pending_script_bytes`).
    caps: Cell<usize>,
    /// `(element, is_error)` to the id of its `onload` / `onerror` listener.
    handlers: RefCell<HashMap<(NodeId, bool), u64>>,
    fatal: RefCell<Option<Fatal>>,
    /// Script downloads and bytes so far, kept between runs so that a resume cannot reset the fetch budget.
    used: Cell<(usize, usize)>,
    page_caps: Cell<(usize, usize, Duration)>,
    page_spent: Cell<(usize, usize, Duration)>,
    /// Style sheets that the driver fetched and supplied to `getComputedStyle`. Lives as long as the document.
    sheets: RefCell<sheets::Sheets>,
    /// `<link rel=preload>` results and the preloaded script texts. Lives as long as the document.
    preloads: RefCell<preload::Preloads>,
    /// Module scripts: the graph cache, the import map and the `import()` state. Lives as long as the document.
    modules: RefCell<modules::Modules>,
    /// Live: the downloads of the page, kept from one turn to the next (a script that is not in yet waits here).
    net: RefCell<Option<Box<Net>>>,
    /// Live: a document that a page navigation loaded in the background. Its scripts run across turns, and the page takes input between
    /// them (`Run::split`).
    pub(crate) split: Cell<bool>,
    /// Live: where the scripts of a split document stopped, kept for the next turn. `None` once `load` ran.
    parse: RefCell<Option<Box<Parse>>>,
}

impl<E: Eng> Scripts<E> {
    /// The place in `external` of the script that can run now: the first one whose download is in (`net` has the downloads), but no
    /// `async = false` script before an earlier one. The first one of the queue also when its download has not started: it starts then.
    fn next_external(&self, net: Option<&Net>) -> Option<usize> {
        let mut held = false;
        self.external.borrow().iter().enumerate().position(|(i, (e, ordered))| {
            if *ordered && std::mem::replace(&mut held, true) {
                return false;
            }
            match e {
                Ext::Fail(_) | Ext::Text(..) => true,
                Ext::Fetch(_, t, key) => match net.and_then(|n| n.started.get(key)) {
                    Some(t) => t.done(),
                    None => i == 0 || self.preloads.borrow().has_script(&t.url),
                },
            }
        })
    }
}

impl<E: Eng> Dom<E> {
    /// Scripts that wait to run (inline and external dynamic scripts).
    pub(crate) fn scripts_queued(&self) -> usize {
        self.scripts.inline.borrow().len() + self.scripts.external.borrow().len()
    }

    pub(crate) fn scripts_roots(&self, out: &mut Roots<'_, '_, E>) {
        let s = &self.scripts;
        out.extend(s.fixed.borrow().iter().map(|&o| E::obj_raw(o)));
        let st = self.st.borrow();
        let mut keep = |n: &NodeId| out.extend(st.wrapper(*n).map(E::obj_raw));
        s.inline.borrow().iter().for_each(|(n, _)| keep(n));
        s.external.borrow().iter().for_each(|(e, _)| match e {
            Ext::Fetch(n, ..) | Ext::Fail(n) | Ext::Text(n, _) => keep(n),
        });
        s.current.get().iter().for_each(keep);
    }

    /// The "already started" flag of a script element that the fragment parser made (HTML Standard, 4.12.1.1): it never runs, wherever it goes.
    pub(crate) fn copy_script_started(&self, source: NodeId, copy: NodeId) {
        let mut started = self.scripts.started.borrow_mut();
        if started.contains(&source) { started.insert(copy); }
    }

    pub(crate) fn mark_started(&self, el: NodeId) {
        self.scripts.started.borrow_mut().insert(el);
        if let Some(writer) = self.scripts.writing.get() {
            self.pin(el);
            self.scripts.written.borrow_mut().push((writer, el));
        }
    }

    /// A node went into the tree. Every classic `<script>` of it (it may be a subtree) is prepared.
    pub(crate) fn script_inserted(&self, it: &mut E::Vm, node: NodeId) -> R<E, ()> {
        if !self.scripts.enabled.get() || !self.is_element(node) {
            return Ok(());
        }
        let found = {
            let doc = self.doc.borrow();
            // Shadow-including: a node of a shadow tree is connected when its host is. A script of a shadow tree never runs; an iframe of one loads.
            let (mut up, mut shadow) = (node, false);
            while let Some(p) = doc.parent_or_host(up) {
                it.charge_o(1)?;
                shadow |= doc.parent(up).is_none();
                up = p;
            }
            if up != doc.root() {
                return Ok(());
            }
            let (script, template, iframe, img) = (doc.find_atom("script"), doc.find_atom("template"), doc.find_atom("iframe"), doc.find_atom("img"));
            let mut found = Vec::new();
            let mut stack = vec![(node, shadow)];
            while let Some((n, shadow)) = stack.pop() {
                it.charge_o(1)?;
                if let NodeData::Element { name, .. } = *doc.data(n) {
                    if (Some(name) == script && !shadow || Some(name) == iframe || Some(name) == img) && !doc.is_foreign(n) {
                        found.push(n);
                    }
                    if Some(name) == template && !doc.is_foreign(n) {
                        continue;
                    }
                }
                stack.extend(doc.shadow_root(n).map(|r| (r, true)));
                let mut c = doc.last_child(n);
                while let Some(k) = c {
                    stack.push((k, shadow));
                    c = doc.prev_sibling(k);
                }
            }
            found
        };
        for s in found {
            if self.doc.borrow().is_html(s, "iframe") {
                self.frame_src(it, s);
            } else if self.doc.borrow().is_html(s, "img") {
                crate::browser_img::added(self, s);
            } else {
                self.prepare_script(it, s)?;
            }
        }
        Ok(())
    }

    /// `src` was set on `node`.
    pub(crate) fn script_src_changed(&self, it: &mut E::Vm, node: NodeId) -> R<E, ()> {
        let is_script = {
            let doc = self.doc.borrow();
            doc.is_html(node, "script")
        };
        if self.scripts.enabled.get() && is_script {
            // Only a script in the tree is prepared (`script_inserted` checks it and walks one node).
            self.script_inserted(it, node)?;
        }
        self.frame_src(it, node);
        Ok(())
    }

    /// The text of the script at the `blob:` URL `raw`, at most `max` bytes.
    #[cold]
    #[inline(never)]
    fn blob_script(&self, raw: &str, max: usize) -> Result<String, String> {
        match crate::browser_web::blob_url_read(self, raw) {
            Some((b, _)) if b.len() <= max => Ok(String::from_utf8_lossy(&b).into_owned()),
            Some(_) => Err("blob script over the pending byte cap".into()),
            None => Err("blob URL not found".into()),
        }
    }

    /// Between two microtask jobs: the queued inline classic scripts run now, so that the next job sees what they define (the HTML
    /// "execute the script element" step of an inserted inline script, at the first point where the engine can nest a script; Ladybird
    /// `HTMLScriptElement::prepare_script` runs it inside the insertion). A throw is reported and ends only that script. A module
    /// script, or a pending navigation, stops the run: the driver handles them. The driver counts none of these runs.
    pub(crate) fn run_inline_scripts(&self, it: &mut E::Vm) -> R<E, ()> {
        let s = &self.scripts;
        while self.nav.s.borrow().requests.is_empty() {
            let next = {
                let mut q = s.inline.borrow_mut();
                match q.front() {
                    Some((n, _)) if !s.modules.borrow().nodes.contains(n) => q.pop_front(),
                    _ => None,
                }
            };
            let Some((node, text)) = next else { break };
            s.pending_bytes.set(s.pending_bytes.get().saturating_sub(text.len()));
            it.host_scope_o(|it| crate::browser_frames::activate(self, it))?;
            let was = s.current.replace(Some(node));
            // An inline script: Chrome names its stack frames with the document URL.
            let doc = self.cur_rec().map(|r| r.href()).unwrap_or_default();
            let r = it.run_script_named_o(&text, doc.split('#').next().unwrap_or(""));
            s.current.set(was);
            match r {
                Ok(_) => {}
                Err(Fault::Throw(v)) => self.report(it, v, "error", EvTarget::Window),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// The "prepare the script element" steps for a classic script that is in the document.
    fn prepare_script(&self, _it: &mut E::Vm, el: NodeId) -> R<E, ()> {
        let s = &self.scripts;
        if s.started.borrow().contains(&el) {
            return Ok(());
        }
        let mut is_module = false;
        let (src, text, has_async) = {
            let doc = self.doc.borrow();
            let attr = |n: &str| doc.find_atom(n).and_then(|a| doc.attr(el, a));
            match attr("type").map(|t| t.trim_matches(WS)) {
                None | Some("") => {}
                Some(t) if t.eq_ignore_ascii_case("module") => is_module = true,
                Some(t) if JS_TYPES.iter().any(|j| t.eq_ignore_ascii_case(j)) => {}
                Some(_) => return Ok(()),
            }
            if !is_module && attr("nomodule").is_some() {
                return Ok(());
            }
            match attr("src") {
                Some(src) => (Some(src.to_string()), String::new(), attr("async").is_some()),
                None => (None, resources::inline_source(&doc, el).into_owned(), false),
            }
        };
        if is_module {
            s.modules.borrow_mut().nodes.insert(el);
        }
        let max_bytes = s.caps.get();
        match src {
            Some(src) => {
                s.started.borrow_mut().insert(el);
                let ordered = !has_async && s.unforced.borrow().contains(&el);
                let raw = src.trim_matches(WS);
                if crate::browser_web::is_blob_url(raw) {
                    s.external.borrow_mut().push_back((if is_module { Ext::Fail(el) } else { Ext::Text(el, self.blob_script(raw, max_bytes)) }, ordered));
                    return Ok(());
                }
                let url = crate::browser_elements::base(self).filter(|_| !raw.is_empty()).and_then(|b| b.u.join(raw).ok());
                let ext = match url {
                    Some(url) => {
                        let expect = if is_module { Expect::Module } else { Expect::Script };
                        let key = Net::key(expect, &url);
                        Ext::Fetch(el, resources::Target { expect, url }, key)
                    }
                    None => Ext::Fail(el),
                };
                s.external.borrow_mut().push_back((ext, ordered));
            }
            None if text.is_empty() => {}
            None => {
                if s.pending_bytes.get() + text.len() > max_bytes {
                    return Err(self.lim("pending-script-bytes"));
                }
                s.started.borrow_mut().insert(el);
                s.pending_bytes.set(s.pending_bytes.get() + text.len());
                s.inline.borrow_mut().push_back((el, text));
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------- JS surface

/// The IDL value of a URL attribute: the resolved URL when it resolves against the document base, else the text.
fn url_attr_s<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, n: NodeId, name: &str) -> Res<'s, Local<'s>> {
    let raw = {
        let doc = d.doc.borrow();
        doc.find_atom(name).and_then(|a| doc.attr(n, a)).unwrap_or("").to_string()
    };
    let resolved = crate::browser_elements::base(d).filter(|_| !raw.trim_matches(WS).is_empty()).and_then(|b| b.u.join(raw.trim_matches(WS)).ok());
    d.js_str_s(s, &resolved.map_or(raw, |u| u.to_string()))
}

fn script_src<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    url_attr_s(d, s, n, "src")
}

pub(crate) fn link_href<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let n = nd::link_el_s(d, s, this)?;
    url_attr_s(d, s, n, "href")
}

pub(crate) fn set_link_href<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let n = nd::link_el_s(d, s, this)?;
    let text = d.arg_str_s(s, a, 0)?;
    nd::attr_set_s(d, s, n, "href", &text)?;
    Ok(s.undefined())
}

fn set_script_src<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let text = d.arg_str_s(s, a, 0)?;
    nd::attr_set_s(d, s, n, "src", &text)?;
    script_src_changed_s(d, s, n)?;
    Ok(s.undefined())
}

fn script_type<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let text = {
        let doc = d.doc.borrow();
        doc.find_atom("type").and_then(|a| doc.attr(n, a)).unwrap_or("").to_string()
    };
    d.js_str_s(s, &text)
}

fn set_script_type<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let text = d.arg_str_s(s, a, 0)?;
    nd::attr_set_s(d, s, n, "type", &text)?;
    Ok(s.undefined())
}

pub(crate) fn flag<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, name: &str) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let on = {
        let doc = d.doc.borrow();
        doc.find_atom(name).and_then(|a| doc.attr(n, a)).is_some()
    };
    Ok(s.boolean(on))
}

pub(crate) fn set_flag<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>, name: &str) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let v = arg_s::<E>(s, a, 0);
    if s.to_boolean(v) {
        nd::attr_set_s(d, s, n, name, "")?;
    } else {
        d.doc.borrow_mut().remove_attr(n, name);
    }
    Ok(s.undefined())
}

fn script_async<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    flag(d, s, this, "async")
}

fn set_script_async<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let on = arg_s::<E>(s, a, 0);
    if !s.to_boolean(on) {
        d.scripts.unforced.borrow_mut().insert(n);
    }
    set_flag(d, s, this, a, "async")
}

fn script_defer<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    flag(d, s, this, "defer")
}

fn set_script_defer<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    set_flag(d, s, this, a, "defer")
}

/// The listener of an `on...` handler: one per element and event, kept in the normal listener list.
fn handler_get<'s, const ERR: bool, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let Some(id) = d.scripts.handlers.borrow().get(&(n, ERR)).copied() else { return Ok(s.null()) };
    let st = d.st.borrow();
    match st.listeners.get(&EvTarget::Node(n)).and_then(|v| v.iter().find(|l| l.id == id)) {
        Some(l) => Ok(s.traced(&l.cb)),
        None => Ok(s.null()),
    }
}

fn handler_set<'s, const ERR: bool, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let v = arg_s::<E>(s, a, 0);
    let cb = s.is_callable(v).then_some(v);
    let (t, ty) = (EvTarget::Node(n), if ERR { "error" } else { "load" });
    let old = d.scripts.handlers.borrow().get(&(n, ERR)).copied();
    let mut st = d.st.borrow_mut();
    let st = &mut *st;
    let at = old.and_then(|id| st.listeners.get(&t).and_then(|v| v.iter().position(|l| l.id == id)));
    match (at, cb) {
        (Some(i), Some(cb)) => {
            s.store(&mut st.listeners.get_mut(&t).expect("found")[i].cb, cb);
            d.own_listeners(st, s.engine(), t);
        }
        (Some(i), None) => {
            let v = st.listeners.get_mut(&t).expect("found");
            v.remove(i);
            if v.removable() {
                st.listeners.remove(&t);
            }
            st.n_listeners -= 1;
            d.scripts.handlers.borrow_mut().remove(&(n, ERR));
        }
        (None, Some(cb)) => {
            let list = st.listeners.entry(t).or_default();
            st.next_id += 1;
            let id = st.next_id;
            list.push(Listener { id, ty: ty.into(), cb: s.trace_ref(cb), capture: false, once: false, passive: false, handler: false });
            st.n_listeners += 1;
            d.own_listeners(st, s.engine(), t);
            d.scripts.handlers.borrow_mut().insert((n, ERR), id);
        }
        (None, None) => {}
    }
    Ok(s.undefined())
}

fn script_text<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    d.el_s(s, this)?;
    nd::text_content_s(d, s, this, a)
}

fn set_script_text<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    d.el_s(s, this)?;
    nd::set_text_content_s(d, s, this, a)
}

fn doc_ready_state<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    d.nd_s(s, this)?;
    d.js_str_s(s, ["loading", "interactive", "complete"][d.scripts.ready.get() as usize])
}

fn doc_current_script<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    d.nd_s(s, this)?;
    d.wrap_opt_s(s, d.scripts.current.get())
}

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    let proto = d.obj_s(s, d.p().html)?;
    let _ = d.scripts.proto.set(proto);
    for (name, g, st) in [
        ("src", script_src as HS<E>, set_script_src as HS<E>),
        ("type", script_type, set_script_type),
        ("async", script_async, set_script_async),
        ("defer", script_defer, set_script_defer),
        ("noModule", crate::browser_gaps::script_no_module, crate::browser_gaps::set_script_no_module),
        ("text", script_text, set_script_text),
        ("onload", handler_get::<false, _>, handler_set::<false, _>),
        ("onerror", handler_get::<true, _>, handler_set::<true, _>),
    ] {
        d.def_get_at(s, proto, name, g, Some(st))?;
    }
    let document = d.p().document;
    table!(rows1 = [
        Row::get(1, "readyState", doc_ready_state, None),
        Row::get(1, "currentScript", doc_current_script, None),
    ]);
    let targets = [d.obj_local(s, document)];
    d.install_rows(s, &targets, &rows1::T::<E>::V)?;
    let f = crate::browser_custom::interface_ctor_s(d, s, "HTMLScriptElement", false)?;
    let f = d.link_s(s, f, proto, "HTMLScriptElement")?;
    *d.scripts.fixed.borrow_mut() = vec![proto, f];
    Ok(())
}

// ---------------------------------------------------------------------------------------------- the driver

impl<E: Eng> Browser<E> {
    /// The iframes of the parsed document ask for their child pages, in document order.
    fn scan_frames(&mut self) {
        let dom = self.dom.clone();
        let frames: Vec<NodeId> = {
            let doc = dom.doc.borrow();
            let Some(iframe) = doc.find_atom("iframe") else { return };
            let mut out = Vec::new();
            let mut stack = vec![doc.root()];
            while let Some(n) = stack.pop() {
                if let NodeData::Element { name, .. } = *doc.data(n)
                    && name == iframe && !doc.is_foreign(n) {
                    out.push(n);
                }
                let mut c = doc.last_child(n);
                while let Some(k) = c {
                    stack.push(k);
                    c = doc.prev_sibling(k);
                }
            }
            out
        };
        for n in frames {
            dom.frame_src(&mut self.it, n);
        }
    }

    /// Dispatch a new non-cancelable event at `t`. A checkpoint follows each listener (the driver flag).
    fn fire(&mut self, t: EvTarget<E>, ty: &str, bubbles: bool) -> R<E, ()> {
        let dom = self.dom.clone();
        let was = std::mem::replace(&mut dom.st.borrow_mut().driver, true);
        let r = self.it.host_scope_o(|it| {
            let e = dom.new_event(it, ty, bubbles, false, false, None)?;
            dom.dispatch(it, t, e).map(|_| ())
        });
        dom.st.borrow_mut().driver = was;
        r
    }

    /// Run the classic scripts of the page, then its tasks, within `cfg.limits`. See the module comment for the order.
    /// It never panics on page input and never returns an `Err`: the result says why it stopped.
    pub fn run_page(&mut self, mut cfg: PageConfig) -> PageResult {
        let dom = self.dom.clone();
        let mut res = PageResult { stop: Stop::Settled, ready_state: "loading", scripts_run: 0, script_throws: 0, load_errors: 0, tasks: 0, rounds: 0, fetches: 0, bytes: 0, css: CssStats::default(), preload: PreloadStats::default(), diagnostics: Vec::new(), dropped_diagnostics: 0, idle_timers: Vec::new(), idle_frames: false, idle_callbacks: 0, intercepted: Vec::new(), aborted: 0 };
        let prior = dom.scripts.fatal.borrow().clone();
        if let Some(f) = prior {
            res.stop = Stop::Fatal(f);
            return res;
        }
        let setup = |res: &mut PageResult, why: String| {
            res.stop = Stop::Fatal(Fatal::Setup(why));
        };
        if dom.scripts.enabled.replace(true) {
            setup(&mut res, "run_page was already called".into());
            return res;
        }
        let page = match crate::browser_doc_url::doc_url(&cfg.url) {
            Ok(u) => u,
            Err(_) => {
                setup(&mut res, "the page URL is not an http(s) URL".into());
                return res;
            }
        };
        // One jar for the page client, the `fetch` client and `document.cookie`, and the site of this document for `SameSite`.
        let jar = cfg.client.jar();
        cfg.client.set_identity(crate::browser_web::wire_identity(dom.emu.borrow().as_deref()));
        cfg.client.set_site(Some(bare_net::cookie::site_of(&page)));
        match &mut cfg.fetch {
            Some((c, _)) => c.use_jar(jar.clone()),
            None => dom.fetch.client.borrow_mut().use_jar(jar.clone()),
        }
        dom.nav.s.borrow_mut().store.use_jar(jar);
        // The child pages of this document (`browser_child.rs`) load with a fork of this client and these limits.
        dom.kids.configure(dom.lim, cfg.client.fork(), cfg.limits.clone(), cfg.fetch.as_ref().map_or_else(FetchLimits::default, |f| f.1), Some(bare_net::cookie::site_of(&page)));
        if let Some((client, limits)) = cfg.fetch
            && self.configure_fetch(FetchConfig { base_url: Some(cfg.url.clone()), client, limits }).is_err() {
            setup(&mut res, "the fetch origin could not be configured".into());
            return res;
        }
        // The realm knows no URL until now (`Browser::new` has none). A URL that the caller set stays, but it must be
        // the origin of the page: the URL of the page and the origin of `fetch` and storage are one thing.
        match self.document_url().map(|u| crate::browser_doc_url::doc_url(&u)) {
            None => {
                if self.set_document_url(&cfg.url).is_err() {
                    setup(&mut res, "the document URL could not be configured".into());
                    return res;
                }
            }
            Some(Ok(cur)) if cur.same_origin(&page) => {}
            Some(_) => {
                setup(&mut res, "the document URL is not the origin of the page URL".into());
                return res;
            }
        }
        let disc = match resources::discover(&dom.doc.borrow(), &page, &cfg.limits.resources) {
            Ok(d) => d,
            Err(e) => {
                setup(&mut res, e.to_string());
                return res;
            }
        };
        self.scan_frames();
        let s = &dom.scripts;
        *s.base.borrow_mut() = Some(disc.base.clone());
        s.caps.set(cfg.limits.max_pending_script_bytes);
        s.started.borrow_mut().extend(disc.items.iter().map(|i| i.node));
        // The loader runs these scripts across collections: a script that another one removed must not give its slot away.
        disc.items.iter().for_each(|i| dom.pin(i.node));
        let mut refs = vec![0usize; disc.targets.len()];
        let mut items = Vec::new();
        for (n, item) in disc.items.iter().enumerate() {
            if let Kind::Script { module, timing, source } = item.kind {
                if let Source::External(t) = source {
                    refs[t] += 1;
                }
                items.push(Parsed { n, node: item.node, module, timing, source });
            }
        }
        dom.scripts.page_caps.set((cfg.limits.max_tasks, cfg.limits.max_rounds, cfg.limits.max_time));
        let started = Instant::now();
        bare_net::trace::page_start();
        let deadline = deadline_after(cfg.limits.max_time);
        let live = self.live();
        let net = dom.scripts.net.borrow_mut().take().filter(|_| live).map_or_else(|| Net::new(cfg.client, &page), |n| *n);
        let mut run = Run {
            b: self,
            dom: dom.clone(),
            // Live: the downloads that the scan of the document started while the session parsed it (`adopt_scan`).
            net,
            slice: live.then(|| bare_net::vclock::instant() + cfg.limits.slice),
            cursor: 0,
            https_only: page.scheme == bare_url::Scheme::Https,
            lim: cfg.limits,
            deadline,
            cache: (0..disc.targets.len()).map(|_| None).collect(),
            refs,
            retained: 0,
            res,
            disc,
            items,
            async_queue: VecDeque::new(),
            loaded: false,
            probed: false,
            split: live && dom.scripts.split.get(),
            step: 0,
            waiting: false,
            held: false,
        };
        let report_idle = run.lim.report_idle;
        let stop = run.go();
        let mut res = run.park();
        res.css = dom.scripts.sheets.borrow().stats;
        res.preload = dom.scripts.preloads.borrow().stats;
        dom.scripts.page_spent.set((res.tasks, res.rounds, started.elapsed()));
        dom.scripts.used.set((res.fetches, res.bytes));
        if let Stop::Fatal(f) = &stop {
            *dom.scripts.fatal.borrow_mut() = Some(f.clone());
        }
        if stop == Stop::Settled && report_idle {
            (res.idle_timers, res.idle_frames, res.idle_callbacks) = self.idle_left();
        }
        res.stop = stop;
        res.ready_state = ["loading", "interactive", "complete"][dom.scripts.ready.get() as usize];
        res
    }
}

impl<E: Eng> Browser<E> {
    /// Take the inputs of `steps` in order, then run the rounds again on a page that `run_page` settled: the same realm,
    /// DOM, queues and pumps, no reload. A sticky fatal stops it before any JS or I/O. `limits` is what is left of the
    /// session; the fetch budget of the page carries over. A page that did not run, or has no URL, is a `Setup` fatal.
    pub(crate) fn resume_page(&mut self, client: Client, mut limits: PageLimits, steps: &[Input]) -> PageResult {
        let dom = self.dom.clone();
        let (fetches, bytes) = dom.scripts.used.get();
        let spent = dom.scripts.page_spent.get();
        let caps = dom.scripts.page_caps.get();
        limits.max_tasks = limits.max_tasks.min(caps.0.saturating_sub(spent.0));
        limits.max_rounds = limits.max_rounds.min(caps.1.saturating_sub(spent.1));
        limits.max_time = limits.max_time.min(caps.2.saturating_sub(spent.2));
        let started = Instant::now();
        let mut res = PageResult { stop: Stop::Settled, ready_state: "loading", scripts_run: 0, script_throws: 0, load_errors: 0, tasks: 0, rounds: 0, fetches, bytes, css: dom.scripts.sheets.borrow().stats, preload: dom.scripts.preloads.borrow().stats, diagnostics: Vec::new(), dropped_diagnostics: 0, idle_timers: Vec::new(), idle_frames: false, idle_callbacks: 0, intercepted: Vec::new(), aborted: 0 };
        let prior = dom.scripts.fatal.borrow().clone();
        if let Some(f) = prior {
            res.stop = Stop::Fatal(f);
            return res;
        }
        let page = self.document_url().and_then(|u| crate::browser_doc_url::doc_url(&u).ok());
        let Some(page) = page.filter(|_| dom.scripts.enabled.get()) else {
            res.stop = Stop::Fatal(Fatal::Setup("resume needs a page that ran".into()));
            return res;
        };
        let live = self.live();
        let net = if live { dom.scripts.net.borrow_mut().take() } else { None };
        let parse = dom.scripts.parse.borrow_mut().take().map(|p| *p);
        let split = parse.is_some();
        let p = parse.unwrap_or_else(|| Parse {
            disc: resources::Discovery { items: Vec::new(), targets: Vec::new(), hints: Vec::new(), base: String::new() },
            items: Vec::new(),
            cache: Vec::new(),
            refs: Vec::new(),
            retained: 0,
            cursor: 0,
            async_queue: VecDeque::new(),
            step: 0,
            waiting: false,
        });
        let net = net.map_or_else(|| Net::new(client, &page), |n| *n);
        let mut run = Run {
            b: self,
            dom: dom.clone(),
            net,
            slice: live.then(|| bare_net::vclock::instant() + limits.slice),
            cursor: p.cursor,
            https_only: page.scheme == bare_url::Scheme::Https,
            deadline: deadline_after(limits.max_time),
            lim: limits,
            cache: p.cache,
            refs: p.refs,
            retained: p.retained,
            res,
            disc: p.disc,
            items: p.items,
            async_queue: p.async_queue,
            loaded: dom.scripts.ready.get() == 2,
            probed: false,
            split,
            step: p.step,
            waiting: p.waiting,
            held: false,
        };
        let report_idle = run.lim.report_idle;
        let stop = run.resume(steps).err().unwrap_or(Stop::Settled);
        let mut res = run.park();
        res.css = dom.scripts.sheets.borrow().stats;
        res.preload = dom.scripts.preloads.borrow().stats;
        dom.scripts.page_spent.set((spent.0.saturating_add(res.tasks), spent.1.saturating_add(res.rounds), spent.2.saturating_add(started.elapsed())));
        dom.scripts.used.set((res.fetches, res.bytes));
        if let Stop::Fatal(f) = &stop {
            *dom.scripts.fatal.borrow_mut() = Some(f.clone());
        }
        if stop == Stop::Settled && report_idle {
            (res.idle_timers, res.idle_frames, res.idle_callbacks) = self.idle_left();
        }
        res.stop = stop;
        res.ready_state = ["loading", "interactive", "complete"][dom.scripts.ready.get() as usize];
        res
    }
}

/// The most work that one live turn does before it gives the thread back (to the input events and the frame), once the page has loaded.
pub(crate) const SLICE: Duration = Duration::from_millis(8);

impl<E: Eng> Browser<E> {
    /// Is the page live (`Session` with `live`)? Then a turn waits for no reply.
    pub(crate) fn live(&self) -> bool {
        self.dom.fetch.live.get()
    }

    /// How far the document is: 0 parsing, 1 `interactive` (parsed, the blocking scripts ran), 2 `load` ran.
    pub(crate) fn ready_level(&self) -> u8 {
        self.dom.scripts.ready.get()
    }

    /// Has `load` run?
    pub(crate) fn loaded(&self) -> bool {
        self.dom.scripts.ready.get() == 2
    }

    /// Live: can a turn do something now (`Some(true)`: a reply or a script is in, a queued request has not started, a script or a
    /// traversal task waits), or does the page wait for the network only (`Some(false)`)? `None`: nothing waits but the timers.
    pub(crate) fn live_work(&self) -> Option<bool> {
        self.live_work_of(true)
    }

    /// `live_work`; with `streams` false an open event stream is not work: it can stay open for as long as the page lives.
    pub(crate) fn live_work_of(&self, streams: bool) -> Option<bool> {
        if self.dom.popup.pending() || self.dom.storage_pending() {
            return Some(true);
        }
        let s = &self.dom.scripts;
        // A navigation request is work too: a script outside a task (an agent `eval`) can leave one, and only a turn follows it.
        let nav = self.navigation_stats();
        if !s.inline.borrow().is_empty() || nav.pending_tasks > 0 || nav.pending_requests > 0 {
            return Some(true);
        }
        let net = s.net.borrow();
        let script = (!s.external.borrow().is_empty()).then(|| s.next_external(net.as_deref()).is_some());
        // The sheets, preloads and parsed scripts that a turn did not wait for: is one of them in?
        let waits = net.as_ref().filter(|n| !n.waits.is_empty()).map(|n| n.waits.iter().any(|k| n.started.get(k).is_none_or(|t| t.done())));
        // A split document goes on at once, unless it stopped for a download, or ran every task it had (`rounds`: then a download of a
        // dynamic script or a timer is what can change it, and the terms above and `next_scheduled_due` tell).
        let parse = s.parse.borrow().as_ref().map(|p| !p.waiting || waits.unwrap_or(false));
        // A queued request, or an open event stream: is a reply or a chunk in?
        let net = match (self.fetch_ready(), if streams { self.streams_ready() } else { None }) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (None, None) => None,
            _ => Some(false),
        };
        let own = match (net, script, waits, parse) {
            (Some(true), ..) | (_, Some(true), ..) | (.., Some(true), _) | (.., Some(true)) => Some(true),
            (None, None, None, None | Some(false)) => None,
            _ => Some(false),
        };
        // The child pages are part of the page (`browser_child.rs`).
        if !self.dom.kids.any() {
            return own;
        }
        match (own, self.dom.kids.live_work(&self.dom, streams)) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (None, None) => None,
            _ => Some(false),
        }
    }

    /// Add to `out` what the loader waits for (`Page::pending`): each download of a script, a style sheet or a preload that runs, and
    /// the work that holds the page and is not a request (a queued inline script, a navigation task, the parser). A download holds the
    /// page before `load`, and after it when a turn waits for it (`live_work_of`).
    pub(crate) fn waiting_loads(&self, out: &mut Vec<crate::page::Waiting>) {
        let s = &self.dom.scripts;
        let loaded = self.loaded();
        let net = s.net.borrow();
        if let Some(n) = net.as_ref() {
            let external = s.external.borrow();
            let script = |k: &String| external.iter().any(|(e, _)| matches!(e, Ext::Fetch(_, _, key) if key == k));
            for (k, t) in &n.started {
                if t.done() {
                    continue;
                }
                let (what, url) = k.split_once(' ').unwrap_or(("", k));
                let kind = match what {
                    "Script" | "Module" => "script",
                    "Style" => "stylesheet",
                    _ => "preload",
                };
                let holds = n.waits.contains(k) || script(k) || (!loaded && !n.hints.contains(k));
                let age = n.born.get(k).map_or(Duration::ZERO, |b| b.elapsed());
                out.push(crate::page::Waiting { kind, method: "GET", url: url.to_string(), age, holds, state: "" });
            }
        }
        let task = |kind| crate::page::Waiting { kind, method: "", url: String::new(), age: Duration::ZERO, holds: true, state: "" };
        if !s.inline.borrow().is_empty() {
            out.push(task("inline script"));
        }
        if self.navigation_stats().pending_tasks > 0 {
            out.push(task("navigation task"));
        }
        if s.parse.borrow().as_ref().is_some_and(|p| !p.waiting) {
            out.push(task("parser"));
        }
    }
}

#[derive(Clone, Copy)]
struct Parsed {
    /// Index in the discovery items (for labels).
    n: usize,
    node: NodeId,
    module: bool,
    timing: Timing,
    source: Source,
}

/// The client of the page, and the downloads that run on worker threads: started early, taken when the page needs them.
struct Net {
    client: Client,
    /// The origin of the document, for the Fetch Metadata of its requests.
    doc: Arc<Url>,
    /// By the kind and the URL of the target. A download that finished waits here, with its text, until it is taken.
    /// `None`: the job did not download (see `done`), and the page thread does it when it takes the file.
    started: HashMap<String, Task<Option<Result<resources::Resource, LoadError>>>>,
    /// Targets that the page thread fetched itself. `prefetch` does not start them again.
    /// By `Net::tag`. A clash only skips one early start.
    direct: HashSet<u64, std::hash::BuildHasherDefault<IdHash>>,
    /// Bytes of the started downloads that are done and not taken. A job that finds them at the total cap does not download, so the
    /// text that waits stays within the cap, plus the `MAX_WORKERS` bodies that are read at once. The result of a file does not change.
    done: Arc<AtomicUsize>,
    /// Live: the keys in `started` that the last style pass or script step did not wait for (`Run::on_the_way`). A later turn takes them.
    waits: Vec<String>,
    /// When each download of `started` began (its age for `Page::pending`).
    born: HashMap<String, Instant>,
    /// The keys in `started` that only a `<link rel=preload>` of the document asked for (`scan.rs`). They hold the page for nothing until
    /// an element takes the file: a hint that no element uses must not delay `load` or the settle.
    hints: HashSet<String>,
}

/// Downloads that are started and not taken at once. The workers run `MAX_WORKERS` of them at a time (6 for each HTTP/1.1 server, as
/// Chrome), in the order they were started. A file that is done waits here until its element takes it, and does not hold a worker:
/// with a window of 6, a slow first script kept the 5 files after it from being replaced, and the connections stood idle.
const WINDOW: usize = bare_net::parallel::MAX_WORKERS;

impl Net {
    fn new(client: Client, doc: &Url) -> Net {
        let doc = Arc::new(Url { scheme: doc.scheme, host: doc.host.clone(), port: doc.port, path: String::new() });
        Net { client, doc, started: HashMap::new(), direct: HashSet::default(), done: Arc::default(), waits: Vec::new(), born: HashMap::new(), hints: HashSet::new() }
    }

    fn tag(expect: Expect, url: &Url) -> u64 {
        // A multiply hash over the path, 8 bytes at a time. The host is not in it: it costs more than it tells, and a clash only skips one early start.
        let mut h = (expect as u64) << 32 ^ u64::from(url.port) ^ url.host.len() as u64;
        for c in url.path.as_bytes().chunks(8) {
            let mut w = [0u8; 8];
            w[..c.len()].copy_from_slice(c);
            h = (h.rotate_left(5) ^ u64::from_le_bytes(w)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        h
    }

    fn key(expect: Expect, url: &Url) -> String {
        format!("{expect:?} {url}")
    }

    /// Start the download of `url` on a worker thread. Nothing happens when `WINDOW` downloads wait, or this one runs already.
    fn start(&mut self, expect: Expect, url: &Url, lim: &Limits, deadline: Instant, retained: usize) {
        self.start_with(expect, url, lim, deadline, retained);
    }

    fn start_with(&mut self, expect: Expect, url: &Url, lim: &Limits, deadline: Instant, retained: usize) {
        let key = Net::key(expect, url);
        if self.started.len() >= WINDOW || self.started.contains_key(&key) {
            return;
        }
        let url = Url { scheme: url.scheme, host: url.host.clone(), port: url.port, path: url.path.clone() };
        let (target, lim, done, doc) = (resources::Target { expect, url }, lim.clone(), self.done.clone(), self.doc.clone());
        self.born.insert(key.clone(), Instant::now());
        self.started.insert(key, self.client.spawn(move |client| {
            if done.load(Ordering::Relaxed) >= lim.max_total_bytes {
                return None;
            }
            let r = get(client, &target, &lim, deadline, retained, &doc);
            if let Ok(r) = &r {
                // Saturating: `usize::MAX` marks a page that is done (`Drop`).
                let _ = done.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |d| Some(d.saturating_add(r.text.len())));
            }
            Some(r)
        }));
    }

    /// The result for `target`: the download that was started, or a new one that this thread waits for.
    fn fetch(&mut self, target: &resources::Target, lim: &Limits, deadline: Instant, retained: usize) -> Result<resources::Resource, LoadError> {
        self.direct.insert(Net::tag(target.expect, &target.url));
        if self.started.is_empty() {
            return get(&mut self.client, target, lim, deadline, retained, &self.doc);
        }
        let key = Net::key(target.expect, &target.url);
        self.born.remove(&key);
        self.hints.remove(&key);
        match self.started.remove(&key) {
            // The text counts against the total cap now, with what the page keeps now (it was read with the room of the time it started).
            Some(task) => match task.wait() {
                Some(Some(Ok(r))) => {
                    self.done.fetch_sub(r.text.len(), Ordering::Relaxed);
                    if r.text.len() > lim.max_total_bytes.saturating_sub(retained) { Err(LoadError::TotalTooLarge) } else { Ok(r) }
                }
                Some(Some(Err(e))) => Err(e),
                Some(None) => get(&mut self.client, target, lim, deadline, retained, &self.doc),
                None => Err(LoadError::Network("a download thread failed".into())),
            },
            None => get(&mut self.client, target, lim, deadline, retained, &self.doc),
        }
    }
}

/// `resources::fetch` for the document `doc`, except that a `file:` document reads its own files (`browser_doc_file::subresource`).
fn get(client: &mut Client, target: &resources::Target, lim: &Limits, deadline: Instant, retained: usize, doc: &Url) -> Result<resources::Resource, LoadError> {
    crate::browser_doc_file::subresource(doc, target, lim, retained).unwrap_or_else(|| resources::fetch(client, target, lim, deadline, retained, Some(doc)))
}

impl Drop for Net {
    /// The page is done: a job that has not begun does not download (the workers serve the next document of the session).
    fn drop(&mut self) {
        self.done.store(usize::MAX, Ordering::Relaxed);
    }
}

struct Run<'a, E: Eng> {
    b: &'a mut Browser<E>,
    dom: Rc<Dom<E>>,
    net: Net,
    /// Live: when the turn gives the thread back. It counts after `load`, and before it in a split document (`split`).
    slice: Option<Instant>,
    /// The next target of `disc.targets` that `prefetch` looks at.
    cursor: usize,
    https_only: bool,
    lim: PageLimits,
    deadline: Instant,
    /// The text of an external script target that more parsed elements still wait for, or why it failed.
    cache: Vec<Option<Result<String, String>>>,
    refs: Vec<usize>,
    retained: usize,
    res: PageResult,
    disc: resources::Discovery,
    items: Vec<Parsed>,
    async_queue: VecDeque<Parsed>,
    loaded: bool,
    /// `BARE_NET_TRACE` only: the probe of the trace gave true.
    probed: bool,
    /// Live, a document that a page navigation loaded (`Scripts::split`): its scripts stop at the end of a slice, or at a script that is
    /// not downloaded, and go on in a later turn. The page takes input between them.
    split: bool,
    /// How far `go_inner` is: 0 the start, then each blocking script, `interactive`, each defer script and `DOMContentLoaded`.
    step: usize,
    /// The split document stopped for a download (`live_work` then waits for the network).
    waiting: bool,
    /// The rounds run while a parsed script is on its way (`rounds_held`): `load` waits for the parser.
    held: bool,
}

/// What a split document keeps from one turn to the next (the fields of `Run` with the same names).
struct Parse {
    disc: resources::Discovery,
    items: Vec<Parsed>,
    cache: Vec<Option<Result<String, String>>>,
    refs: Vec<usize>,
    retained: usize,
    cursor: usize,
    async_queue: VecDeque<Parsed>,
    step: usize,
    waiting: bool,
}

type Flow = Result<(), Stop>;

/// `now + d` without an overflow panic: a `Duration::MAX` means "about a century".
pub(crate) fn deadline_after(d: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(d).unwrap_or_else(|| now + Duration::from_secs(100 * 365 * 86_400))
}

fn fatal_of<E: Eng>(e: Fault<E>) -> Stop {
    Stop::Fatal(match e {
        Fault::Unsupported(w) => Fatal::Unsupported(w),
        Fault::Limit(l) => Fatal::Limit(format!("{l:?}")),
        Fault::Heap(h) => Fatal::Heap(h),
        Fault::Throw(_) => Fatal::Poisoned,
    })
}

pub(crate) fn label(u: &Url) -> String {
    if u.host == bare_url::FILE_HOST {
        return format!("file://{}", u.path.split('?').next().unwrap_or(""));
    }
    format!("{}://{}:{}{}", u.scheme, u.host, u.port, u.path.split('?').next().unwrap_or(""))
}

fn reason(e: &LoadError) -> String {
    match e {
        // The text of a network error can name a host or an address: a fixed label instead.
        LoadError::Network(_) => "network error".into(),
        LoadError::Mime(_) => "content type is not JavaScript".into(),
        LoadError::Encoding(_) => "content encoding is not supported".into(),
        e => e.to_string(),
    }
}

/// One download, counted. Free function so that the caller can borrow other fields of `Run` at the same time.
fn download(net: &mut Net, https_only: bool, lim: &PageLimits, deadline: Instant, retained: usize, res: &mut PageResult, target: &resources::Target) -> Result<String, String> {
    if https_only && target.url.scheme == bare_url::Scheme::Http { return Err("insecure script URL refused".into()); }
    if res.fetches >= lim.resources.max_fetches {
        return Err("fetch budget used".into());
    }
    res.fetches += 1;
    match bare_net::trace::blocked(|| net.fetch(target, &lim.resources, deadline, retained)) {
        Ok(r) => {
            res.bytes += r.text.len();
            Ok(r.text)
        }
        Err(e) => Err(reason(&e)),
    }
}

impl<E: Eng> Run<'_, E> {
    fn diag(&mut self, line: String) {
        if self.res.diagnostics.len() < self.lim.max_diagnostics {
            self.res.diagnostics.push(line.chars().take(200).collect());
        } else {
            self.res.dropped_diagnostics += 1;
        }
    }

    /// A navigation that a script asked for ends the run. Checked before every task, event and checkpoint.
    fn nav_stop(&self) -> Flow {
        match self.dom.nav.s.borrow().requests.front() {
            Some(r) => Err(Stop::Navigate(NavStop(r.clone()))),
            None => Ok(()),
        }
    }

    fn budget(&self) -> Flow {
        self.nav_stop()?;
        if self.res.tasks >= self.lim.max_tasks {
            return Err(Stop::TaskBudget);
        }
        if Instant::now() >= self.deadline {
            return Err(Stop::TimeBudget);
        }
        Ok(())
    }

    /// A task of `what` ended with `e`. A script budget aborts only that task (it is logged to the console and the run goes on). Any
    /// other error is fatal.
    fn abort(&mut self, e: Fault<E>, what: &str) -> Flow {
        match self.b.survive(e, what) {
            Survive::Aborted => {
                self.res.aborted += 1;
                self.diag(format!("aborted {what}: {e:?}"));
                Ok(())
            }
            Survive::Fatal => Err(self.fatal(e, what)),
        }
    }

    /// `n` tasks ran, or `r` failed and a script budget aborted one: it counts as a task that ran.
    fn tasks_or_abort(&mut self, r: R<E, usize>, what: &str) -> Result<usize, Stop> {
        match r {
            Ok(n) => Ok(n),
            Err(e) => self.abort(e, what).map(|_| 1),
        }
    }

    fn fatal(&mut self, e: Fault<E>, what: &str) -> Stop {
        let stop = fatal_of::<E>(e);
        self.diag(format!("fatal in {what}: {stop:?}"));
        stop
    }

    /// Run one script in the realm with `currentScript` set. A throw is reported and ends only this script. `currentScript` stays
    /// set through the microtask checkpoint of the script (HTML "clean up after running script"), then it is cleared. The dynamic
    /// inline scripts that this script queued run first, as before; they leave `currentScript` to this one for the checkpoint.
    fn run_one(&mut self, node: NodeId, source: &str, what: &str, name: Option<&str>) -> Flow {
        let r = self.exec_one(node, source, what, name).and_then(|_| self.run_queued_inline()).and_then(|_| {
            self.dom.scripts.current.set(Some(node));
            self.checkpoint("microtask checkpoint")
        });
        self.dom.scripts.current.set(None);
        r
    }

    /// `run_one` without the checkpoint. It leaves `currentScript` set. `name`: the URL of an external script; `None` is the document URL
    /// (an inline script), as in Chrome stack frames.
    fn exec_one(&mut self, node: NodeId, source: &str, what: &str, name: Option<&str>) -> Flow {
        self.budget()?;
        let dom = self.dom.clone();
        if let Err(e) = self.b.it.host_scope_o(|it| crate::browser_frames::activate(&dom, it)) { return self.abort(e, what); }
        self.dom.scripts.current.set(Some(node));
        let t = bare_net::trace::on().then(Instant::now);
        let doc_url;
        let name = match name {
            Some(n) => n,
            None => {
                doc_url = self.dom.cur_rec().map(|r| r.href()).unwrap_or_default();
                doc_url.split('#').next().unwrap_or("")
            }
        };
        let r = self.b.run_script_named(source, name);
        if let Some(t) = t {
            bare_net::trace::mark(|| format!("script {what}"), t.elapsed().as_micros() as u64);
        }
        self.res.scripts_run += 1;
        self.res.tasks += 1;
        match r {
            Ok(_) => Ok(()),
            Err(Fault::Throw(v)) => {
                self.script_threw(v, what);
                Ok(())
            }
            Err(e) => self.abort(e, what),
        }
    }

    /// A script or module threw `v`: report it to `window` and count it.
    fn script_threw(&mut self, v: E::Raw, what: &str) {
        self.dom.report(&mut self.b.it, v, "error", EvTarget::Window);
        self.res.script_throws += 1;
        let name = if matches!(E::kind(v), Val::Object(_)) {
            let reports = self.dom.st.borrow();
            match reports.reports.back().and_then(|r| r.message.split(':').next()) {
                Some(n @ ("Error" | "TypeError" | "ReferenceError" | "SyntaxError" | "RangeError" | "URIError" | "EvalError" | "AggregateError" | "SecurityError" | "QuotaExceededError" | "InvalidStateError")) => n.to_string(),
                _ => "Error".into(),
            }
        } else { "non-error value".into() };
        self.diag(format!("script threw {name}: {what}"));
    }

    /// The dynamic inline scripts that a script or task queued run now (no checkpoint between them).
    fn run_queued_inline(&mut self) -> Flow {
        loop {
            if !self.dom.nav.s.borrow().requests.is_empty() { break; }
            let next = self.dom.scripts.inline.borrow_mut().pop_front();
            let Some((node, text)) = next else { break };
            let pending = &self.dom.scripts.pending_bytes;
            pending.set(pending.get().saturating_sub(text.len()));
            if self.dom.scripts.modules.borrow().nodes.contains(&node) {
                if let Some(base) = self.doc_base() {
                    self.finish_module(node, "dynamic module script", &base, Ok(text), false)?;
                }
                continue;
            }
            let r = self.exec_one(node, &text, "dynamic inline script", None);
            self.dom.scripts.current.set(None);
            r?;
        }
        Ok(())
    }

    /// After a script or task: dynamic inline scripts that it queued run now, then the microtask checkpoint.
    fn after_js(&mut self) -> Flow {
        self.run_queued_inline()?;
        // Each pass answers the `import()` calls of the one before, until none is left.
        loop {
            self.checkpoint("microtask checkpoint")?;
            self.settle_evals();
            if !self.serve_imports()? {
                break;
            }
        }
        self.nav_stop()
    }

    /// The microtask checkpoint. A job that ends on a script budget is aborted and the jobs behind it still run.
    fn checkpoint(&mut self, what: &str) -> Flow {
        while let Err(e) = self.b.drain() {
            self.abort(e, what)?;
        }
        Ok(())
    }

    fn fire(&mut self, t: EvTarget<E>, ty: &str, bubbles: bool) -> Flow {
        self.nav_stop()?;
        match self.b.fire(t, ty, bubbles) {
            Ok(()) => Ok(()),
            Err(e) => self.abort(e, &format!("{ty} event")),
        }
    }

    fn set_ready(&mut self, state: u8) -> Flow {
        self.dom.scripts.ready.set(state);
        let root = self.dom.doc.borrow().root();
        self.fire(EvTarget::Node(root), "readystatechange", false)?;
        self.after_js()
    }

    /// An external script has its result: run it and send `load`, or send `error`. Nothing failed is ever run.
    /// `name`: the URL of the script for its stack frames.
    fn finish_external(&mut self, node: NodeId, what: &str, name: &str, text: Result<String, String>) -> Flow {
        match text {
            Ok(text) => {
                self.run_one(node, &text, what, Some(name))?;
                self.after_js()?;
                self.fire(EvTarget::Node::<E>(node), "load", false)?;
            }
            Err(why) => {
                self.res.tasks += 1;
                self.res.load_errors += 1;
                self.diag(format!("script failed: {what}: {why}"));
                self.fire(EvTarget::Node(node), "error", false)?;
            }
        }
        self.after_js()
    }

    /// The parser reaches the script `upto` (`None`: its end): upgrade the custom elements that wait for it (`Dom::ce_release`).
    fn release_elements(&mut self, upto: Option<NodeId>) -> Flow {
        match self.dom.ce_release(&mut self.b.it, upto) {
            Ok(()) => Ok(()),
            Err(e) => self.abort(e, "custom element upgrade"),
        }
    }

    /// The text of the external script target `t`: a preload result, else its download.
    fn script_text(&mut self, t: usize, module: bool) -> Result<String, String> {
        let preloaded = if module && self.net.client.has_embedder_policy() { None }
            else { self.dom.scripts.preloads.borrow_mut().take_script(&self.disc.targets[t].url) };
        if let Some(r) = preloaded {
            return r;
        }
        let kept = self.kept();
        let r = download(&mut self.net, self.https_only, &self.lim, self.deadline, kept, &mut self.res, &self.disc.targets[t]);
        self.prefetch();
        r
    }

    /// Run one script element that was in the page when it was parsed.
    fn run_parsed(&mut self, p: Parsed) -> Flow {
        self.budget()?;
        self.feed_if_ran()?;
        match p.source {
            Source::Inline => {
                let text = resources::inline_source(&self.dom.doc.borrow(), p.node).into_owned();
                if p.module {
                    let Some(base) = self.doc_base() else { return Ok(()) };
                    self.plan_scripts(p.node)?;
                    self.finish_module(p.node, &modules::inline_label(p.n), &base, Ok(text), false)?;
                    return self.after_js();
                }
                self.run_one(p.node, &text, &format!("inline script #{}", p.n), None)?;
                self.after_js()
            }
            Source::Data => {
                // Fetch's "data: URL processor": the body as UTF-8. A classic script does not check the MIME type here.
                let src = { let doc = self.dom.doc.borrow(); doc.find_atom("src").and_then(|a| doc.attr(p.node, a)).unwrap_or_default().trim_matches(|c: char| c.is_ascii_whitespace()).to_string() };
                let text = crate::images::data_url(&src).map(|b| String::from_utf8_lossy(&b).into_owned()).ok_or_else(|| "a data: URL that does not decode".to_string());
                self.finish_external(p.node, &format!("data: script #{}", p.n), &src, text)
            }
            Source::External(t) => {
                let what = label(&self.disc.targets[t].url);
                let text = match self.cache[t].take() {
                    Some(Ok(text)) => {
                        self.retained -= text.len();
                        Ok(text)
                    }
                    Some(Err(why)) => Err(why),
                    None => self.script_text(t, p.module),
                };
                self.refs[t] -= 1;
                // Keep what a later element still needs: the text, or the reason (a failure is not retried).
                let keep = if self.refs[t] == 0 {
                    None
                } else {
                    match &text {
                        Ok(t) => Some(Ok(t.clone())),
                        Err(why) => Some(Err(why.clone())),
                    }
                };
                if let Some(k) = keep {
                    if let Ok(t) = &k {
                        self.retained += t.len();
                    }
                    self.cache[t] = Some(k);
                }
                if p.module {
                    let url = Url { scheme: self.disc.targets[t].url.scheme, host: self.disc.targets[t].url.host.clone(), port: self.disc.targets[t].url.port, path: self.disc.targets[t].url.path.clone() };
                    self.plan_scripts(p.node)?;
                    self.finish_module(p.node, &what, &url, text, true)?;
                    return self.after_js();
                }
                let name = self.disc.targets[t].url.to_string();
                self.finish_external(p.node, &what, &name, text)
            }
        }
    }

    /// One queued dynamic external script. Gives false when none is queued.
    fn run_dynamic(&mut self) -> Result<bool, Stop> {
        self.prefetch();
        let live = self.live_now();
        if live {
            self.start_dynamic();
        }
        let at = match self.dom.scripts.next_external(Some(&self.net)) {
            Some(i) => i,
            // It waits in the queue for a later turn.
            None if live => return Ok(false),
            None => 0,
        };
        let next = self.dom.scripts.external.borrow_mut().remove(at);
        let Some((next, _)) = next else { return Ok(false) };
        self.budget()?;
        self.feed_if_ran()?;
        match next {
            Ext::Fail(node) => self.finish_external(node, "dynamic script", "", Err("empty or bad src".into()))?,
            Ext::Text(node, text) => self.finish_external(node, "blob script", "<anonymous>", text)?,
            Ext::Fetch(node, target, _) => {
                let what = label(&target.url);
                let module = target.expect == Expect::Module;
                let preloaded = if module && self.net.client.has_embedder_policy() { None }
                    else { self.dom.scripts.preloads.borrow_mut().take_script(&target.url) };
                let text = match preloaded {
                    Some(r) => r,
                    None => {
                        let kept = self.kept();
                        let r = download(&mut self.net, self.https_only, &self.lim, self.deadline, kept, &mut self.res, &target);
                        self.prefetch();
                        r
                    }
                };
                if module {
                    self.finish_module(node, &what, &target.url, text, true)?;
                    self.after_js()?;
                } else {
                    self.finish_external(node, &what, &target.url.to_string(), text)?;
                }
            }
        }
        Ok(true)
    }

    /// One turn for each child page. Its tasks count in the budget of this page, its `load` events go to the iframe elements.
    fn kids_round(&mut self, advance: bool, wait: bool) -> Result<usize, Stop> {
        self.budget()?;
        let t = self.b.kids_turn(advance, wait);
        self.dom.kids.turned.set(Some(bare_net::vclock::instant()));
        self.res.tasks += t.tasks;
        for line in t.diags {
            self.diag(line);
        }
        let n = t.work + t.loaded.len();
        for node in t.loaded {
            self.fire(EvTarget::Node(node), "load", false)?;
            self.after_js()?;
        }
        Ok(n)
    }

    /// Live: start the downloads of the queued dynamic scripts.
    fn start_dynamic(&mut self) {
        let kept = self.kept();
        let (ext, pre) = (self.dom.scripts.external.borrow(), self.dom.scripts.preloads.borrow());
        let mut room = self.lim.resources.max_fetches.saturating_sub(self.res.fetches);
        for (e, _) in ext.iter().take(WINDOW) {
            if let Ext::Fetch(_, t, key) = e && room > 0 && !self.net.started.contains_key(key) && !pre.has_script(&t.url) && !(self.https_only && t.url.scheme == bare_url::Scheme::Http) {
                room -= 1;
                self.net.start_with(t.expect, &t.url, &self.lim.resources, self.deadline, kept);
            }
        }
    }

    /// Live: the slice of the turn is used up. A turn first runs one task or one round, whatever it spent before (a style pass of a large
    /// sheet can take longer than the slice): else a turn that is always late makes no progress and the page never loads.
    fn sliced(&self) -> bool {
        (self.loaded || self.split) && self.slice.is_some_and(|end| bare_net::vclock::instant() >= end) && self.res.tasks + self.res.rounds > 0
    }

    /// Live, after `load` or in a split document: a turn waits for no download.
    fn live_now(&self) -> bool {
        self.slice.is_some() && (self.loaded || self.split)
    }

    /// Live (`live_now`): is the download of `url` still on its way? It starts on a worker if it has not, and the caller goes on without
    /// it: a later turn takes it. False: take it now. It is in, or it could not start on a worker (then the page thread fetches it, as before).
    fn on_the_way(&mut self, expect: Expect, url: &Url, cap: usize) -> bool {
        if !self.live_now() || (self.https_only && url.scheme == bare_url::Scheme::Http) {
            return false;
        }
        let key = Net::key(expect, url);
        if !self.net.started.contains_key(&key) && self.res.fetches + self.net.started.len() < self.lim.resources.max_fetches {
            let mut lim = self.lim.resources.clone();
            lim.max_resource_bytes = lim.max_resource_bytes.min(cap);
            let kept = self.kept();
            self.net.start(expect, url, &lim, self.deadline, kept);
        }
        let wait = self.net.started.get(&key).is_some_and(|t| !t.done());
        if wait {
            self.net.waits.push(key);
        }
        wait
    }

    /// Split: is the parsed external script `p` still on its way? Then the document stops before it for this turn.
    fn pending(&mut self, p: &Parsed) -> bool {
        let Source::External(t) = p.source else { return false };
        if !self.split || self.cache[t].is_some() || self.dom.scripts.preloads.borrow().has_script(&self.disc.targets[t].url) {
            return false;
        }
        let resources::Target { expect, url: u } = &self.disc.targets[t];
        let (expect, url) = (*expect, Url { scheme: u.scheme, host: u.host.clone(), port: u.port, path: u.path.clone() });
        self.on_the_way(expect, &url, usize::MAX)
    }

    /// The run ends: keep the downloads (live) and the place of a split document that has not loaded, and give the result.
    fn park(self) -> PageResult {
        let Run { dom, res, net, slice, split, loaded, disc, items, cache, refs, retained, cursor, async_queue, step, waiting, .. } = self;
        if slice.is_some() {
            *dom.scripts.net.borrow_mut() = Some(Box::new(net));
        }
        if split && !loaded {
            *dom.scripts.parse.borrow_mut() = Some(Box::new(Parse { disc, items, cache, refs, retained, cursor, async_queue, step, waiting }));
        }
        res
    }

    /// The inputs, one task each, then the rounds. A navigation that an input queued ends the run before the next input.
    /// Always an `Err`: the reason to stop.
    fn resume(&mut self, steps: &[Input]) -> Flow {
        self.feed_turn()?;
        // An `import()` that a script outside a task (an agent `eval`) called: no task runs `after_js` for it.
        if self.b.has_dynamic_imports() {
            self.after_js()?;
        }
        for (i, step) in steps.iter().enumerate() {
            self.budget()?;
            let sel = match *step { Input::Click(s) | Input::Type(s, _) | Input::Submit(s) | Input::Key(s, _) => s };
            let node = if matches!(step, Input::Key(..)) && matches!(sel, "" | "-") {
                None
            } else {
                match self.b.query(sel) {
                    Ok(Some(n)) => Some(n),
                    Ok(None) | Err(Fault::Throw(_)) => return Err(Stop::NoTarget(i)),
                    Err(e) => return Err(self.fatal(e, "input selector")),
                }
            };
            self.res.tasks += 1;
            let r = match (*step, node) {
                (Input::Click(_), Some(n)) => self.b.drive_click(n).map(|o| {
                    if let Some((hit, at)) = o.intercepted {
                        self.res.intercepted.push(Intercept { step: i, target: sel.to_string(), hit, at });
                    }
                }),
                (Input::Type(_, t), Some(n)) => self.b.drive_type(n, t).map(drop),
                (Input::Submit(_), Some(n)) => self.b.submit(n).map(drop),
                (Input::Key(_, k), n) => self.b.drive_key(n, k).map(drop),
                _ => unreachable!("only a key has no element"),
            };
            if let Err(e) = r {
                self.abort(e, "input")?;
            }
            self.after_js()?;
        }
        let stop = if self.split && !self.loaded { self.go_inner() } else { self.rounds() }.unwrap_err();
        // Live, and in a child page or a worker, whose turns are as short: the rounds collect when the heap asks (`gc_due`); a collect
        // after each turn would cost more than the turn.
        if stop == Stop::Settled && self.res.tasks > 0 && self.slice.is_none() && !self.dom.kids.poll.get()
            && let Err(e) = self.b.collect(&[]) {
            return Err(self.fatal(e, "collect"));
        }
        Err(stop)
    }

    fn go(&mut self) -> Stop {
        bare_observe::process::emit("loader", "go", || []);
        bare_net::trace::mark(|| "go".into(), 0);
        match self.go_inner() {
            Ok(()) => unreachable!("go_inner ends with a stop"),
            Err(stop) => stop,
        }
    }

    /// Start the downloads that the page will need, while fewer than `WINDOW` wait: first the files of the parsed document, in its order,
    /// then the dynamic scripts in the queue. A script is taken when it is its turn to run, so the order of the scripts does not change.
    /// Nothing starts that the page would refuse to load, and no more than the fetch budget allows. One download alone gains nothing from
    /// a worker thread: the page thread makes it when its turn comes. So does every download while the server has been quick (`Client::parallel_pays`).
    fn prefetch(&mut self) {
        // A split document starts all its downloads at once: its turns wait for none of them.
        if !self.split && !self.net.client.parallel_pays() {
            return;
        }
        let lim = &self.lim.resources;
        let room = WINDOW.saturating_sub(self.net.started.len()).min(lim.max_fetches.saturating_sub(self.res.fetches + self.net.started.len()));
        let allowed = |https_only: bool, u: &Url| !(https_only && u.scheme == bare_url::Scheme::Http);
        let mut cursor = self.cursor;
        let mut todo: Vec<(Expect, &Url, bool)> = Vec::new();
        while cursor < self.disc.targets.len() && todo.len() < room {
            let t = &self.disc.targets[cursor];
            if allowed(self.https_only, &t.url) && !self.net.direct.contains(&Net::tag(t.expect, &t.url)) {
                todo.push((t.expect, &t.url, false));
            }
            cursor += 1;
        }
        let preloads = self.dom.scripts.preloads.borrow();
        let external = self.dom.scripts.external.borrow();
        for (e, _) in external.iter().take(WINDOW) {
            if let Ext::Fetch(_, t, key) = e && todo.len() < room && !self.net.started.contains_key(key) && allowed(self.https_only, &t.url) && !preloads.has_script(&t.url) {
                todo.push((t.expect, &t.url, false));
            }
        }
        // The modules that `<link rel=modulepreload>` names: the page imports them later, one level of the graph at a time. Each waits in
        // `started` until its import takes it (`Net::fetch`), and holds nothing until then (`Net::hints`).
        for u in &self.disc.hints {
            if todo.len() < room && allowed(self.https_only, u) && !preloads.has_script(u) && !self.net.direct.contains(&Net::tag(Expect::Module, u)) && !self.net.started.contains_key(&Net::key(Expect::Module, u)) {
                todo.push((Expect::Module, u, true));
            }
        }
        if !self.split && todo.len() + self.net.started.len() < 2 {
            return;
        }
        self.cursor = cursor;
        let kept = self.kept();
        for (expect, url, hint) in todo {
            let mut lim = lim.clone();
            if expect == Expect::Style {
                lim.max_resource_bytes = lim.max_resource_bytes.min(sheets::MAX_BODY);
            }
            let key = Net::key(expect, url);
            let new = hint && !self.net.started.contains_key(&key);
            self.net.start_with(expect, url, &lim, self.deadline, kept);
            if new && self.net.started.contains_key(&key) {
                self.net.hints.insert(key);
            }
        }
    }

    /// The scripts of the document up to `DOMContentLoaded`, from `step` on, then the rounds. A split document stops (`Settled`) at the end
    /// of a slice or before a script that is not downloaded, and a later turn goes on from the same step.
    fn go_inner(&mut self) -> Flow {
        let of = |items: &[Parsed], t| -> Vec<Parsed> { items.iter().filter(|p| p.timing == t).copied().collect() };
        let (mut blocking, mut defer) = (of(&self.items, Timing::Blocking), of(&self.items, Timing::Defer));
        let (mut nb, mut nd) = (blocking.len(), defer.len());
        if self.step == 0 {
            self.budget()?;
            self.prefetch();
            self.checkpoint("initial checkpoint")?;
            self.feed_styles()?;
            // Split: a sheet of the parsed document is on its way. The scripts wait for it, the page does not.
            self.waiting = !self.net.waits.is_empty();
            if self.waiting {
                return Err(Stop::Settled);
            }
            self.step = 1;
            if self.split {
                self.queue_async();
            }
        }
        while self.step <= nb {
            let p = blocking[self.step - 1];
            // The sheets and preloads that the last script added start before the document waits.
            self.feed_if_ran()?;
            self.waiting = self.pending(&p);
            if self.waiting {
                return self.rounds_held(&p);
            }
            if self.sliced() {
                return Err(Stop::Settled);
            }
            // The page is pre-parsed. A custom element after the script that defined it is upgraded when the parser would reach it.
            self.release_elements(Some(p.node))?;
            self.dom.ce.parsing.set(Some(p.node));
            self.step += 1;
            let ran = self.run_parsed(p);
            if self.take_written(p.node) {
                (blocking, defer) = (of(&self.items, Timing::Blocking), of(&self.items, Timing::Defer));
                (nb, nd) = (blocking.len(), defer.len());
            }
            ran?;
        }
        if self.step == nb + 1 {
            self.dom.ce.parsing.set(None);
            self.release_elements(None)?;
            self.step += 1;
            self.dom.load_times.borrow_mut().interactive = self.dom.now_ms();
            self.set_ready(1)?;
        }
        while self.step <= nb + 1 + nd {
            let p = defer[self.step - nb - 2];
            // The sheets and preloads that the last script added start before the document waits.
            self.feed_if_ran()?;
            self.waiting = self.pending(&p);
            if self.waiting {
                return self.rounds_held(&p);
            }
            if self.sliced() {
                return Err(Stop::Settled);
            }
            self.step += 1;
            self.run_parsed(p)?;
        }
        if self.step == nb + nd + 2 {
            self.step += 1;
            let root = self.dom.doc.borrow().root();
            bare_observe::process::emit("loader", "DOMContentLoaded", || []);
            bare_net::trace::mark(|| "DOMContentLoaded".into(), 0);
            self.dom.load_times.borrow_mut().dcl_start = self.dom.now_ms();
            self.fire(EvTarget::Node(root), "DOMContentLoaded", true)?;
            self.dom.load_times.borrow_mut().dcl_end = self.dom.now_ms();
            self.after_js()?;
            // The parser is done: show the target of the URL fragment. A failure (a layout limit) leaves the page at the top.
            let dom = self.dom.clone();
            let _ = self.b.it.host_scope_o(|it| dom.scroll_to_fragment(it));
            if !self.split {
                self.queue_async();
            }
        }
        self.rounds()
    }

    /// The scripts that `writer`, a blocking script of the document, wrote with `document.write` join the scripts of the document, at their
    /// place in it. Gives false when there are none.
    fn take_written(&mut self, writer: NodeId) -> bool {
        let written = std::mem::take(&mut *self.dom.scripts.written.borrow_mut());
        if !written.iter().any(|w| w.0 == writer) {
            return false;
        }
        let Some(base) = self.doc_base() else { return false };
        let Ok(new) = resources::discover(&self.dom.doc.borrow(), &base, &self.lim.resources) else { return false };
        let place: HashMap<NodeId, usize> = new.items.iter().enumerate().map(|(i, item)| (item.node, i)).collect();
        let mut from = self.items.iter().position(|p| p.node == writer).map_or(self.items.len(), |i| i + 1);
        for (n, item) in new.items.iter().enumerate() {
            let Kind::Script { module, timing, mut source } = item.kind else { continue };
            if !written.contains(&(writer, item.node)) {
                continue;
            }
            if let Source::External(t) = &mut source {
                let target = &new.targets[*t];
                *t = self.disc.targets.iter().position(|x| x == target).unwrap_or_else(|| {
                    let Url { scheme, host, port, path } = &target.url;
                    let url = Url { scheme: *scheme, host: host.clone(), port: *port, path: path.clone() };
                    self.disc.targets.push(resources::Target { expect: target.expect, url });
                    self.cache.push(None);
                    self.refs.push(0);
                    self.refs.len() - 1
                });
                self.refs[*t] += 1;
            }
            let p = Parsed { n, node: item.node, module, timing, source };
            from = (from..self.items.len()).find(|&i| place.get(&self.items[i].node).is_some_and(|&k| k > n)).unwrap_or(self.items.len());
            self.items.insert(from, p);
            from += 1;
            if self.split && timing == Timing::Async {
                self.async_queue.push_back(p);
            }
        }
        self.prefetch();
        true
    }

    fn queue_async(&mut self) {
        self.async_queue.extend(self.items.iter().filter(|p| p.timing == Timing::Async));
    }

    /// The first async script of the document whose download is in.
    fn next_async(&mut self) -> Option<Parsed> {
        let i = (0..self.async_queue.len()).find(|&i| { let p = self.async_queue[i]; !self.pending(&p) })?;
        self.async_queue.remove(i)
    }

    /// A parsed script is on its way: the parser waits for it, the event loop does not (the timers, the promise jobs, the replies and
    /// the async scripts run, as in a browser). `load` waits for the parser. A sheet pass in the rounds clears `net.waits`: the wait for
    /// `p` is asked again after them, so `live_work` sees when its download is in.
    fn rounds_held(&mut self, p: &Parsed) -> Flow {
        self.held = true;
        let r = self.rounds();
        self.held = false;
        self.waiting = self.pending(p);
        r
    }

    /// `BARE_NET_TRACE` only: run the probe script of the trace once, and mark the first round where it is true.
    fn probe(&mut self) {
        if self.probed {
            return;
        }
        let Some(js) = bare_net::trace::probe() else { return };
        if let Ok(v) = self.b.run_script(&js)
            && matches!(E::kind(v), Val::Bool(true)) {
            self.probed = true;
            bare_observe::process::emit("loader", "probe", || []);
            bare_net::trace::mark(|| "probe".into(), 0);
        }
    }

    /// The rounds of tasks. Returns the reason to stop (always an `Err`).
    fn rounds(&mut self) -> Flow {
        let batch = self.lim.batch.max(1);
        loop {
            if self.res.rounds >= self.lim.max_rounds {
                return Err(Stop::RoundBudget);
            }
            self.waiting = false;
            if self.sliced() {
                return Err(Stop::Settled);
            }
            self.res.rounds += 1;
            self.budget()?;
            self.feed_if_ran()?;
            let mut did = 0usize;
            if !self.loaded && !self.held && self.async_queue.is_empty() && self.dom.scripts.external.borrow().is_empty() && self.net.waits.is_empty() && self.dom.kids.loaded(&self.dom) {
                self.loaded = true;
                self.set_ready(2)?;
                self.dom.load_times.borrow_mut().complete = self.dom.now_ms();
                bare_observe::process::emit("loader", "load", || []);
                bare_net::trace::mark(|| "load".into(), 0);
                bare_vex::code_cache::page_loaded();
                self.dom.load_times.borrow_mut().load_start = self.dom.now_ms();
                self.fire(EvTarget::Window, "load", false)?;
                self.dom.load_times.borrow_mut().load_end = self.dom.now_ms();
                self.after_js()?;
                did += 1;
            }
            for _ in 0..batch {
                if self.sliced() {
                    break;
                }
                if let Some(p) = self.next_async() {
                    self.run_parsed(p)?;
                } else if !self.run_dynamic()? {
                    break;
                }
                did += 1;
            }
            for _ in 0..batch {
                if self.b.pending_fetches() == 0 || self.sliced() {
                    break;
                }
                self.budget()?;
                let r = self.b.run_network_tasks(1);
                let n = self.tasks_or_abort(r, "network task")?;
                self.res.tasks += n;
                did += n;
                self.after_js()?;
                if n == 0 {
                    break;
                }
            }
            // The chunks that the open event streams received (they are not in the queue of `fetch`).
            if !self.sliced() {
                let r = self.b.run_streams();
                let n = self.tasks_or_abort(r, "event stream")?;
                self.res.tasks += n;
                did += n;
                if n > 0 {
                    self.after_js()?;
                }
            }
            for _ in 0..batch {
                if self.sliced() {
                    break;
                }
                self.budget()?;
                let ran = match self.b.run_scheduled_tasks(1) {
                    Ok(pump) => pump.ran,
                    Err(e) => self.abort(e, "timer or queued task").map(|_| 1)?,
                };
                if ran == 0 {
                    break;
                }
                self.res.tasks += ran;
                did += ran;
                self.after_js()?;
            }
            // `popstate` and `hashchange` of same-document traversals.
            for _ in 0..batch {
                if self.b.navigation_stats().pending_tasks == 0 { break; }
                self.budget()?;
                let r = self.b.run_navigation_tasks_up_to(1);
                let n = self.tasks_or_abort(r, "navigation task")?;
                self.res.tasks += n;
                did += n;
                self.after_js()?;
            }
            if (self.lim.collect_every != 0 && self.res.rounds.is_multiple_of(self.lim.collect_every)) || self.b.collect_due() {
                self.b.collect(&[]).map_err(fatal_of)?;
            }
            // The child pages run when this page has no task of its own in the round (`browser_child.rs`), and every `KIDS_EVERY` when it always
            // has one: the frames of an animation that are slower than the frame rate come one after the other.
            if (did == 0 || self.slice.is_some() && self.dom.kids.turn_due()) && (self.dom.kids.any() || self.dom.popup.pending() || self.dom.storage_pending()) {
                did += self.kids_round(false, false)?;
            }
            // A child page: one pass, no wait. The page that holds it waits and moves the clock.
            if self.dom.kids.poll.get() {
                self.dom.kids.did.set(did > 0);
                // Live: only a download or a timer can change a frame that did nothing (as below).
                self.waiting = did == 0 && !self.sliced();
                if did == 0 && let Some(t) = self.dom.kids.poll_to.take() && self.b.uses_virtual_clock() {
                    let ran = match self.b.advance_to(t, 1) {
                        Ok(pump) => pump.ran,
                        Err(e) => self.abort(e, "timer or queued task").map(|_| 1)?,
                    };
                    self.res.tasks += ran;
                    self.after_js()?;
                }
                return Err(Stop::Settled);
            }
            if did > 0 {
                if bare_net::trace::on() {
                    bare_net::trace::mark(|| format!("round {} did {did}", self.res.rounds), 0);
                    self.probe();
                }
                continue;
            }
            // Live: never wait. The window loop and the driver call again when a task is due or a reply is in.
            if self.live_now() {
                // No task ran and the slice is not used up: only a download (a dynamic script) or a timer can change the page.
                self.waiting = !self.sliced();
                return Err(Stop::Settled);
            }
            // Idle: wait for the next task if one that blocks the settle is near, else the page is settled. The wait is
            // for the next task of any kind, so a recurring timer that the rule skips still runs on time on the way.
            let now = self.b.now();
            if !self.b.blocks_settle(now + self.lim.quiet.as_secs_f64() * 1000.0) {
                bare_observe::process::emit("loader", "settled", || []);
                bare_net::trace::mark(|| "settled".into(), 0);
                return Err(Stop::Settled);
            }
            // A child that still loads: this page has nothing else to do, so it waits for the document (no spin on the round budget).
            if self.dom.kids.loading(&self.dom) {
                self.kids_round(false, true)?;
                continue;
            }
            let due = self.b.next_scheduled_due().unwrap_or(now);
            let gap = due - now;
            if bare_net::trace::on() {
                let b = self.b.settle_blocker(now + self.lim.quiet.as_secs_f64() * 1000.0);
                bare_net::trace::mark(|| format!("wait {gap:.0} ms, blocker {b:?} now {now:.0}"), 0);
            }
            if self.b.uses_virtual_clock() {
                let ran = match self.b.advance_to(due, 1) {
                    Ok(pump) => pump.ran,
                    Err(e) => self.abort(e, "timer or queued task").map(|_| 1)?,
                };
                self.res.tasks += ran;
                self.after_js()?;
                // One clock: the children go to the time of this page (`browser_child.rs`).
                if self.dom.kids.any() {
                    self.kids_round(true, false)?;
                }
            } else {
                let wait = Duration::from_secs_f64(gap.max(0.0) / 1000.0);
                // `gap` is at most `quiet` here, so this cannot overflow.
                if Instant::now() + wait >= self.deadline {
                    return Err(Stop::TimeBudget);
                }
                bare_net::trace::slept(wait);
                std::thread::sleep(wait);
            }
        }
    }
}


/// `this` is a document node, else `Illegal invocation`. The result says whether it is the main document.
fn write_target<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, (NodeId, bool)> {
    let root = d.nd_s(s, this)?;
    if !matches!(d.doc.borrow().data(root), NodeData::Document) {
        return Err(s.type_error("Illegal invocation"));
    }
    let main = root == d.doc.borrow().root();
    Ok((root, main))
}

#[cold]
#[inline(never)]
pub(crate) fn document_open<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (root, main) = write_target(d, s, this)?;
    let html = {
        let doc = d.doc.borrow();
        doc.children(root).find(|&n| doc.is_html(n, "html"))
    };
    if let Some(html) = html {
        let wrapped = d.wrap_s(s, html)?;
        let mut children = Vec::new();
        for tag in ["head", "body"] {
            let tag = d.js_str_s(s, tag)?;
            children.push(call_hs(d, s, nd::create_element_s, this, &[tag])?);
        }
        let empty = d.js_str_s(s, "")?;
        call_hs(d, s, nd::set_text_content_s, wrapped, &[empty])?;
        for child in children {
            call_hs(d, s, nd::append_child_s, wrapped, &[child])?;
        }
    }
    if main {
        d.scripts.write_open.set(true);
    }
    Ok(this)
}

#[cold]
#[inline(never)]
pub(crate) fn document_close<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (_, main) = write_target(d, s, this)?;
    if main {
        d.scripts.write_open.set(false);
    }
    Ok(s.undefined())
}

#[cold]
#[inline(never)]
pub(crate) fn document_write<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    write::<false, _>(d, s, this, a)
}

#[cold]
#[inline(never)]
pub(crate) fn document_writeln<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    write::<true, _>(d, s, this, a)
}

/// Does this markup start with something that stays in the `head`?
fn of_head(text: &str) -> bool {
    let Some(tag) = text.trim_start().strip_prefix('<') else { return text.trim_start().is_empty() };
    let name = &tag[..tag.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(tag.len())];
    tag.starts_with(['!', '/', '?']) || ["base", "head", "html", "link", "meta", "noscript", "script", "style", "template", "title"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

fn write<'s, const NEWLINE: bool, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (_, main) = write_target(d, s, this)?;
    let mut text = String::new();
    for v in a.iter() {
        text.push_str(&d.string_arg_s(s, v)?);
    }
    if NEWLINE {
        text.push('\n');
    }
    if let Some(script) = d.scripts.current.get().filter(|_| main && d.scripts.ready.get() == 0)
        && old::<E, _>(s, |it| d.in_document(it, script))?
    {
        // The last one is the body, once the text goes there: an empty body has nothing to go before.
        let (before, body) = match d.scripts.write_anchor.get() {
            Some((sc, before, body)) if sc == script => (before, body),
            _ => {
                let before = d.doc.borrow().next_sibling(script);
                d.scripts.write_anchor.set(Some((script, before, None)));
                (before, None)
            }
        };
        let parent = body.filter(|_| before.is_none()).or_else(|| d.doc.borrow().parent(before.unwrap_or(script)));
        if let Some(mut parent) = parent {
            let mut before = before;
            {
                // The parser that sees the text would leave the head at the first thing that is not of the head. The page is parsed already, so
                // the text goes to the start of the body, and the texts after it follow it there.
                let doc = d.doc.borrow();
                if doc.is_html(parent, "head") && !of_head(&text)
                    && let Some(body) = doc.parent(parent).and_then(|h| doc.children(h).find(|&n| doc.is_html(n, "body")))
                {
                    (parent, before) = (body, doc.children(body).next());
                    d.scripts.write_anchor.set(Some((script, before, Some(body))));
                }
            }
            d.scripts.writing.set(Some(script));
            let r = old_v::<E>(s, |it| crate::browser_fragment::write_at(d, it, &text, parent, before));
            d.scripts.writing.set(None);
            return r;
        }
        return Ok(s.undefined());
    }
    if main && !d.scripts.write_open.get() {
        document_open(d, s, this, Args::from_slots(0, 0))?;
    }
    let body = nd::body_s(d, s, this, Args::from_slots(0, 0))?;
    let n = d.el_s(s, body)?;
    old_v::<E>(s, |it| crate::browser_fragment::write_at(d, it, &text, n, None))
}

// ---------------------------------------------------------------------------------------------- arena reclaim (`browser_reclaim.rs`)

/// The nodes that the script queues and the running script name.
pub(crate) fn held<E: Eng>(d: &Dom<E>, out: &mut Vec<NodeId>) {
    let s = &d.scripts;
    out.extend(s.current.get());
    out.extend(s.write_anchor.get().into_iter().flat_map(|(a, b, c)| [Some(a), b, c]).flatten());
    out.extend(s.inline.borrow().iter().map(|(n, _)| *n));
    out.extend(s.external.borrow().iter().map(|(e, _)| match e {
        Ext::Fetch(n, ..) | Ext::Fail(n) | Ext::Text(n, _) => *n,
    }));
}

/// Drop the state of the nodes that the reclaim freed: the started flag of a script, its load handlers and the link states.
pub(crate) fn forget<E: Eng>(d: &Dom<E>, gone: &dyn Fn(NodeId) -> bool) {
    let s = &d.scripts;
    s.started.borrow_mut().retain(|&n| !gone(n));
    s.unforced.borrow_mut().retain(|&n| !gone(n));
    s.handlers.borrow_mut().retain(|&(n, _), _| !gone(n));
    s.modules.borrow_mut().nodes.retain(|&n| !gone(n));
    s.preloads.borrow_mut().forget(gone);
    s.sheets.borrow_mut().forget(gone);
}

/// How many script elements have the started flag (tests of the reclaim).
#[cfg(test)]
pub(crate) fn started_len<E: Eng>(d: &Dom<E>) -> usize {
    d.scripts.started.borrow().len()
}
