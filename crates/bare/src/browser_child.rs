//! Child pages: an iframe with an http(s) `src` loads and runs as its own page (step 3a of `docs/internal/design-gmail-frames.md`, rule D1).
//!
//! One child page = one `Browser`: its own heap, DOM, timers and `fetch` queue, on the same thread as its parent. The parent holds it,
//! keyed by the iframe node. There is no object that both pages share. `RemoteWindow` (`browser_remote_window.rs`) is the only link a
//! script sees. Messages between pages work since step 3b ("Messages" below). A `MessagePort` crosses pages since step 3c ("Ports" below).
//!
//! Which frames. An iframe that is connected and has a `src` that resolves to an http(s) URL other than `about:blank` gets a child page at
//! once (rule "eager, after parent work"). It does not matter if the frame is hidden, 0x0, or of the same origin. A `blob:` `src` of this page is
//! a child page too: its document is the Blob of the store of this page, at the URL of this page. A Blob revoked before the driver reads
//! it leaves the frame empty. A frame with `srcdoc` is a child page too ("Frames with `srcdoc`" below). A frame with no `src`, an
//! empty one or `about:blank` is not a child page: it keeps the blank window that shares the parent realm (`browser_frames.rs`).
//! Known deviation: the `contentDocument` of a same-origin child page is `null` (a browser gives the document). Gmail's same-origin frames
//! do not read their parent directly (measured), so the owner chose one rule for both origins.
//!
//! Frames with `srcdoc`. The document is the text of the attribute, read when the driver starts the load. `srcdoc` wins over `src`. The page
//! has the URL of its parent, so it has the origin and the base of the parent (`location.href` is not `about:srcdoc`: known deviation).
//! `sandbox` counts for these frames only, because pages put HTML that they do not trust in them. Without `allow-same-origin` the page is
//! at `about:blank`: its origin is opaque, with no storage and no cookies, and a relative URL does not load. Without `allow-scripts` the
//! script elements and the `on*` attributes leave the tree before the page runs, also in the `srcdoc` frames inside it. The other tokens
//! do nothing, and a frame that navigates away is a plain frame.
//!
//! Layers. The `Dom` of the parent only keeps what a script can ask: `Kids::slots`, one slot for each iframe element (its URL, a
//! "load again" mark, its `RemoteWindow`). A slot is made at once, so `contentWindow` works in the task that inserted the iframe. The driver
//! (`Browser::kids_turn`, called by the round loop of `run_page`) reads the slots and keeps the `Child` states in the same order. A
//! slot index is the `FrameId` of the child. An index is not used again while a later slot is live. The `Dom` never runs a child.
//!
//! Load. The document download starts on a worker as soon as the driver sees the slot (the parent's scripts are not delayed). It uses the
//! rules of a top-level load (`browser_session::load_document`: redirects, http(s), status 2xx, `text/html`, size cap) with one
//! difference: the cookie context is `Ctx::Embedded`, with the site of the top page. That is how a browser sends cookies for the
//! navigation of a frame: a cross-site frame gets only `SameSite=None` cookies, and its reply sets only those. `Sec-Fetch-Dest` is
//! `iframe` and no `Sec-Fetch-User` is sent. A reply that is a download is saved as a download and the frame stays empty (the old catch
//! of `Dom::frame_src`). The cookie jar, the connections and the storage are those of the parent.
//! The child's `Browser` is made when its document is in. A failed load leaves the frame empty and fires `load` at the iframe element
//! (a browser does it for an error page). The failure is a diagnostic of the parent page, never fatal.
//!
//! Run. The tasks of a child run only when the parent has no task of its own in a round (`Run::kids_round`): its scripts, timers, events and
//! network tasks. The first turn of a child is `run_page` (all its blocking scripts), a later turn is one round of `resume_page` (poll
//! mode: `Kids::poll`, the round returns after one pass and never waits). Children run in slot order, a child's own children inside
//! its turn. So the order is fixed: the iframe elements in the order that the driver met them (document order for the frames of the
//! parsed page, then the order of insertion), depth first.
//! A frame of a live page is live too: its turn waits for no script, sheet or reply, and a later turn goes on. So is a worker: its messages
//! wait in the outbox of the page until its script ran (`Child::ran`). The turn of a service worker, and of any child of a page that is not live,
//! waits for its replies and blocks the parent.
//!
//! Messages. `postMessage` on a `RemoteWindow` clones the message in the sender and puts it in the outbox of the sender's `Dom`
//! (`Kids::outbox`: target side, target origin, sender origin, a heap-free `State`, the transfer list as data). The driver moves it, so
//! no object crosses a heap. Before a child's turn, the parent moves its messages for that child into it. After the turn, the parent
//! drains the outbox of the child: a message for `Parent` is delivered in this page, with the window of the child as `source`. A message
//! for `Top` is delivered here when this page is the top page, with `source` null (the top page has no window for a grandchild), else it
//! goes up one level in the outbox of this page. Delivery checks the target origin against the origin of the target document ("*"
//! matches all, a mismatch drops the message), builds the clone in the target heap and queues one `message` event as `post_window` does,
//! charged `16 + bytes`. `source` is the window of the sender in the target heap, and it is a GC root while the message is queued. A
//! message for a child that loads or is empty is dropped. Each moved message counts as `Turn::work`, so the parent does not settle with
//! a message in flight. A `MessagePort` in the transfer list crosses as an end of the port hub ("Ports").
//!
//! Ports. All the pages of one top page share one `PortHub` (`browser_port_hub.rs`, `Cfg::hub`). It holds data only. When a port moves to
//! another page (`Dom::export_ports`, called by `postMessage` of a window or of a split port), the pair is split: both ports get an end id
//! in the hub, and a message for a port goes to the queue of its end as a wire (a heap-free `State`). The driver of a page takes the wires
//! of its ends in `kids_turn`: its own at the start, a child's before the turn of that child (`Dom::take_wires`). So a message from a
//! grandchild to the top page needs no routing. A port that arrives (`Dom::import_ends`) starts disabled. A page that ends removes its ends
//! (`Drop for Kids`), and a message that is dropped removes the ends that it carried. A page is not settled while a wire waits
//! (`Kids::blocks`). A page that never moves a port makes no end and does one integer check for each turn.
//!
//! Load events. The iframe element gets `load` in the parent when the child's own `load` event has run (or when its load failed). The
//! `load` of the parent window waits for the children that exist at that time (`Kids::loaded`). A frame added after the parent's `load`
//! does not hold it.
//!
//! Settle and clock. The parent is settled only when its children are: `Browser::blocks_settle`, `next_scheduled_due` and
//! `live_work_of` include them. A child that is still loading blocks. One clock: in the virtual clock the driver moves the
//! clocks of all pages together (`Run::rounds`, the idle step), and a child's clock is the parent's minus a fixed `delta`. In real time
//! each page reads its own monotonic clock, and `delta` is the difference at the start of the child. `Browser::advance_to` called by
//! hand moves the clock of that page only.
//!
//! Bounds (`BrowserLimits::max_child_pages` and `max_child_depth`): the child pages that are live in one top page, all depths, and the
//! depth of the nesting. An iframe over a bound stays empty, and the console gets one warning. A page that holds itself does so once (`Kids::request`). A budget of tasks and rounds applies to each
//! child, and its tasks also count in the budget of the page that holds it.
//!
//! Diagnostics. The console records and the listener reports of a child, and the lines of its `PageResult`, go to the parent's console, reports
//! and result after each turn, with the URL of the child (`scheme://host:port/path`) as the source. A child's fatal stop (`Unsupported`,
//! a limit) or navigation failure ends only that child: it becomes empty, and the parent gets a diagnostic.
//!
//! Removal. A sweep before each turn drops the child of an iframe that left the document. A navigation of the parent drops the `Browser`
//! of the parent and with it all its children. `src` or `location` change on the frame: the old child is dropped before the new
//! document is requested.
use crate::eng::{Eng, Ops, Val};
use crate::browser::{Browser, BrowserLimits, Dom, Report};
use crate::browser_console::ConsoleLevel;
use crate::browser_fetch::FetchLimits;
use crate::browser_loader::{PageConfig, PageLimits, Stop, deadline_after, label};
use crate::browser::R;
use crate::browser_remote_window::{Common, Side, Win};
use crate::browser_scoped::run;
use crate::browser_port_hub::PortHub;
use crate::browser_scheduler::Sender;
use crate::browser_session::{SessionLimits, load_document};
use crate::downloads::{Downloads, Grab};
use bare_html::dom::{Document, NodeData, NodeId};
use bare_html::tree;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;
use bare_net::http::Client;
use bare_net::parallel::Task;
use bare_url::Url;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed}};
use std::time::{Duration, Instant};

/// The index of a child page in its parent.
pub(crate) type FrameId = u32;

/// What a top page needs for its children that `run_page` does not know: the session limits, the evaluator and the heap limits, the
/// download list. `Session` sets it before `run_page` (`Browser::set_child_env`); a caller of `run_page` alone gets the defaults.
#[derive(Clone)]
pub struct KidEnv {
    pub eval: EvalLimits,
    pub heap: HeapLimits,
    pub session: SessionLimits,
    pub downloads: Option<Downloads>,
}

impl Default for KidEnv {
    fn default() -> Self {
        KidEnv { eval: EvalLimits::session(), heap: HeapLimits::default(), session: SessionLimits::default(), downloads: None }
    }
}

/// What a page needs to start its children.
pub(crate) struct Cfg {
    env: KidEnv,
    client: Client,
    page: PageLimits,
    fetch: FetchLimits,
    browser: BrowserLimits,
    /// Child pages that are live in the top page (all depths).
    total: Arc<AtomicUsize>,
    /// 0 for the top page.
    depth: u8,
    /// The site of the top page: the site for the cookies of a frame load.
    top_site: Option<String>,
    /// The messages of the ports that are split across the pages of this top page (`browser_port_hub.rs`).
    hub: Arc<PortHub>,
    /// The last input or navigation of the top page, for the idle collection of its children (`Kids::input`): 0 for none, else the
    /// milliseconds after `EPOCH` plus 1.
    input: Arc<AtomicU64>,
    /// In a child page: the URLs of the pages above it and its own, with no fragment. A `srcdoc` page has none.
    path: Vec<String>,
}

/// The start of the clock of `Cfg::input`.
static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);

impl Cfg {
    fn fork(&self) -> Self {
        Self {
            env: self.env.clone(), client: self.client.fork(), page: self.page.clone(),
            fetch: self.fetch, browser: self.browser, total: self.total.clone(),
            depth: self.depth, top_site: self.top_site.clone(), hub: self.hub.clone(), input: self.input.clone(), path: self.path.clone(),
        }
    }

    /// The URLs of the page `d` and the pages above it.
    fn path_of<E: Eng>(&self, d: &Dom<E>) -> Vec<String> {
        if self.depth == 0 { vec![base_url(d)] } else { self.path.clone() }
    }

    fn release(&self, n: usize) {
        let _ = self.total.fetch_update(Relaxed, Relaxed, |live| Some(live.saturating_sub(n)));
    }

    fn reserve(&self, limit: usize) -> bool {
        self.total.fetch_update(Relaxed, Relaxed, |n| (n < limit).then(|| n + 1)).is_ok()
    }
}

#[path = "browser_child_thread.rs"]
mod threaded;
use threaded::{Level, Mailbox, Note, ThreadWorker};

/// What a slot loads: the document of an iframe element, or the script of a dedicated worker (`browser_worker.rs`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Of<O> {
    Frame(NodeId),
    /// The `Worker` object in this heap, and whether the script is a module.
    Worker(O, bool),
    /// A service worker: the id of its version in the hub (`sw_hub.rs`). It runs on this thread, also in a cross-origin isolated page.
    Service(u64),
}

struct Slot<E: Eng> {
    of: Of<<E as Eng>::Obj>,
    url: String,
    /// The document must be requested (new slot, or `src` or `location` changed).
    dirty: bool,
    /// The `RemoteWindow` of this child, once a script read it.
    win: Option<E::Obj>,
    /// The body of a form POST that targets this frame, sent with the next load.
    body: Option<crate::browser_navigation::Body>,
}

/// `Slot::url` of a frame that loads its `srcdoc`. No `src` and no `location` gives this URL.
pub(crate) const SRCDOC: &str = "about:srcdoc";

type Fetched = Task<Result<crate::browser_session::DocumentResponse, String>>;

enum State<E: Eng> {
    /// The document is on its way.
    Loading(Fetched),
    /// A worker: its document is made here, and its script loads in it.
    Start,
    Run(Box<Browser<E>>),
    Threaded(ThreadWorker),
    /// The load failed, the child stopped, or the download was saved. Nothing runs.
    Empty,
}

struct Child<E: Eng> {
    state: State<E>,
    /// `run_page` ran.
    started: bool,
    /// The iframe element has got its `load`.
    notified: bool,
    /// A script of the page ran. A worker has a listener for messages then at the earliest.
    ran: bool,
    /// The page clock minus the child clock.
    delta: f64,
    /// For the diagnostics: `scheme://host:port/path` of the child, or the requested URL while it loads.
    label: String,
    site: Option<String>,
    /// The number of the document that the running `Browser` holds. It is new for each document of the frame, and no two frames share one,
    /// so a driver can tell that a frame navigated (`Kids::lend`). 0 while none runs.
    doc_no: u64,
    /// The document is a `srcdoc` in a sandbox without `allow-scripts`: no script of it runs.
    inert: bool,
}

/// The source of `Child::doc_no`.
static NEXT_DOC_NO: AtomicU64 = AtomicU64::new(1);

/// A message that a script of this page posted to a window of another page, until the driver moves it (`Kids::outbox`).
pub(crate) struct Out {
    pub to: Side,
    /// "*", or the origin that the target document must have ("/" is the origin of this page).
    pub target_origin: String,
    /// The origin of this page, for the `origin` of the event.
    pub origin: String,
    pub cloned: bare_js_api::Cloned,
    /// A message from a sibling frame, on its way through the parent: the child page of the parent that sent it.
    pub via: Option<FrameId>,
}

/// A page that always has a task of its own gives its children a turn this often.
const KIDS_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// The children of one page: the slots (what a script sees), the states (what the driver runs), and the windows.
#[derive(Default)]
pub(crate) struct Kids<E: Eng> {
    cfg: RefCell<Option<Rc<Cfg>>>,
    env: RefCell<Option<KidEnv>>,
    slots: RefCell<Vec<Option<Slot<E>>>>,
    kids: RefCell<Vec<Option<Child<E>>>>,
    /// The remote windows by target. Each entry holds the handles of its objects: they are roots exactly while the entry lives.
    wins: RefCell<HashMap<<E as Eng>::Obj, (Win<E>, Vec<bare_js_api::Persistent>)>>,
    /// In a child page: the other frames of the parent, with the `name` of their iframe (`Kids::set_siblings`).
    siblings: RefCell<Vec<(String, FrameId)>>,
    /// The handles of the shared host functions of `Common`. They live as long as the page.
    common_held: RefCell<Vec<bare_js_api::Persistent>>,
    /// Messages to other pages, in post order.
    outbox: RefCell<Vec<Out>>,
    worker_parent: OnceCell<Arc<Mailbox>>,
    pub(crate) common: Cell<Option<Common<E>>>,
    /// The number of this page in the port hub (0: the top page).
    pub(crate) page: Cell<u32>,
    /// This page is a child page: a round of `run_page` returns after one pass and never waits.
    pub(crate) poll: Cell<bool>,
    /// A child page, virtual clock: the page time that the next idle round moves the clock to.
    pub(crate) poll_to: Cell<Option<f64>>,
    /// When the last turn of the children ended, or when this page first had a task of its own instead.
    pub(crate) turned: Cell<Option<std::time::Instant>>,
    /// A child page: the pass of its last turn did something (a frame of it loaded, say), so another turn can do more.
    pub(crate) did: Cell<bool>,
    /// A worker page called `close()`: the driver ends it after this turn.
    pub(crate) closed: Cell<bool>,
    /// This page is a service worker client (`browser_sw.rs`): the driver gives it a turn.
    pub(crate) sw_on: Cell<bool>,
    /// This page runs no script (`Child::inert`). Its `srcdoc` frames get the same.
    inert: Cell<bool>,
}

impl<E: Eng> Drop for Kids<E> {
    fn drop(&mut self) {
        if let Some(cfg) = self.cfg.get_mut() {
            let live = self.slots.get_mut().iter().flatten().count();
            cfg.release(live);
            // The page ends: its ends go, and the ports of the messages that never left it.
            cfg.hub.drop_page(self.page.get());
            for m in self.outbox.get_mut().drain(..) {
                cfg.hub.release(m.cloned.moved());
            }
        }
    }
}

/// Is the slot still wanted? A frame while its iframe element is in the document; a worker until it ends (`Kids::end`).
fn live<E: Eng>(doc: &Document, s: &Slot<E>) -> bool {
    match s.of {
        Of::Frame(n) => connected(doc, n),
        Of::Worker(..) | Of::Service(_) => true,
    }
}

/// The document of a worker page: one script element that loads the worker script, so the rules of a script load apply (MIME type,
/// size cap). A `data:` worker gets an empty document and its decoded text, which runs when the page is made (a parsed `data:`
/// script is classic only, and a worker can be a module). The document URL is the script URL, or for a `data:` or `blob:` worker the URL of the page
/// that made it.
fn worker_doc(url: &str, module: bool, from: &str) -> Result<(String, String, Option<String>), String> {
    const EMPTY: &str = "<!doctype html><html><head></head><body></body></html>";
    if url.starts_with("data:") {
        let text = crate::images::data_url(url).ok_or("the worker script did not load")?;
        return Ok((from.to_string(), EMPTY.to_string(), Some(String::from_utf8_lossy(&text).into_owned())));
    }
    let esc = url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
    let kind = if module { " type=module" } else { "" };
    let doc = if url.starts_with("http") { url.to_string() } else { from.to_string() };
    Ok((doc, format!("<!doctype html><html><head><script{kind} src=\"{esc}\"></script></head><body></body></html>"), None))
}

/// Shadow-including: an iframe of a shadow tree is connected when its host is.
fn connected(doc: &Document, n: NodeId) -> bool {
    let mut up = n;
    while let Some(p) = doc.parent_or_host(up) {
        up = p;
    }
    up == doc.root()
}

/// The document URL without its fragment, for the initiator of a load.
fn base_url<E: Eng>(d: &Dom<E>) -> String {
    d.cur_rec().map(|r| r.href()).unwrap_or_default().split('#').next().unwrap_or("").to_string()
}

/// The document of the `srcdoc` iframe `n`, its URL, and whether its scripts are off. The page of the iframe is at `from`.
fn srcdoc(doc: &Document, n: NodeId, from: &str) -> (String, String, bool) {
    let attr = |name| doc.find_atom(name).and_then(|a| doc.attr(n, a));
    let denies = |token: &str| attr("sandbox").is_some_and(|v| !v.split_ascii_whitespace().any(|t| t.eq_ignore_ascii_case(token)));
    // A `srcdoc` document is never in quirks mode. A second doctype is ignored.
    let html = format!("<!doctype html>{}", attr("srcdoc").unwrap_or(""));
    (html, if denies("allow-same-origin") { "about:blank" } else { from }.to_string(), denies("allow-scripts"))
}

/// Take the script elements and the `on*` attributes out of `doc`. No script is left that could take one out of a `template`.
fn strip_scripts(doc: &mut Document) {
    let mut stack = vec![doc.root()];
    while let Some(n) = stack.pop() {
        if doc.element_name(n) == "script" {
            doc.detach(n);
            continue;
        }
        if let NodeData::Element { attrs, .. } = *doc.data(n) {
            let on: Vec<_> = doc.attrs(attrs).iter().map(|a| a.name).filter(|&a| doc.atom_str(a).get(..2).is_some_and(|p| p.eq_ignore_ascii_case("on"))).collect();
            for a in on {
                doc.remove_attr_atom(n, a);
            }
        }
        stack.extend(doc.shadow_root(n));
        stack.extend(doc.children(n));
    }
}

fn start_load(cfg: &Cfg, url: String, from: String, body: Option<crate::browser_navigation::Body>) -> Fetched {
    let lim = cfg.env.session.clone();
    let deadline = deadline_after(lim.max_time);
    let grab = cfg.env.downloads.clone().map(|dl| Grab { initiated: std::time::Instant::now(), dl, force: false, name: None, id: None, only: false });
    let mut c = cfg.client.fork();
    c.set_site(cfg.top_site.clone());
    c.spawn(move |c| load_document(c, &url, Some(&from), body.as_ref(), &lim, deadline, grab.as_ref(), false, None, true))
}

impl<E: Eng> Kids<E> {
    /// Does this page have a child page, or a slot for one, or does a wire wait in the port hub? The driver gives such a page a turn.
    #[inline]
    pub(crate) fn any(&self) -> bool {
        !self.slots.borrow().is_empty() || self.hub_busy() || self.sw_on.get()
    }

    /// Does a wire wait in the port hub?
    #[inline]
    fn hub_busy(&self) -> bool {
        self.cfg.borrow().as_ref().is_some_and(|c| {
            c.hub.busy() && (self.worker_parent.get().is_none() || c.hub.has_pending_for(self.page.get()))
        })
    }

    pub(crate) fn hub(&self) -> Option<Arc<PortHub>> {
        self.cfg.borrow().as_ref().map(|c| c.hub.clone())
    }

    pub(crate) fn configured(&self) -> bool {
        self.cfg.borrow().is_some()
    }

    /// The last input or navigation of the top page of this page and its children (`Kids::note_input`).
    pub(crate) fn input(&self) -> Option<Instant> {
        let v = self.cfg.borrow().as_ref()?.input.load(Relaxed);
        (v > 0).then(|| *EPOCH + Duration::from_millis(v - 1))
    }

    /// The top page took an input or navigated at `at`: the idle period of its children starts again too (`Browser::idle_due`).
    pub(crate) fn note_input(&self, at: Instant) {
        if let Some(c) = self.cfg.borrow().as_ref() {
            c.input.store(at.saturating_duration_since(*EPOCH).as_millis() as u64 + 1, Relaxed);
        }
    }

    fn cfg(&self) -> Option<Rc<Cfg>> {
        self.cfg.borrow().clone()
    }

    pub(crate) fn win_of(&self, target: E::Obj) -> Option<Win<E>> {
        self.wins.borrow().get(&target).map(|e| e.0)
    }

    /// Keep the window `w` with its `target` (and, for a window, its proxy) in persistent handles until `sync` drops the child.
    pub(crate) fn add_win(&self, it: &mut E::Vm, target: E::Obj, w: Win<E>) {
        let held = [Some(target), (!w.location).then_some(w.proxy)].into_iter().flatten().map(|o| it.persist_value(E::obj_raw(o))).collect();
        self.wins.borrow_mut().insert(target, (w, held));
    }

    /// The persistent handles that this page holds for remote windows and their shared functions (a test counts them).
    #[cfg(test)]
    pub(crate) fn handle_count(&self) -> usize {
        self.wins.borrow().values().map(|e| e.1.len()).sum::<usize>() + self.common_held.borrow().len()
    }

    /// Keep the shared host functions of `c` for the life of the page.
    pub(crate) fn set_common(&self, it: &mut E::Vm, c: Common<E>) {
        let objs = [c.handler, c.ctor, c.closed, c.replace, c.href_get, c.href_set].into_iter().chain(c.no_op);
        *self.common_held.borrow_mut() = objs.map(|o| it.persist_value(E::obj_raw(o))).collect();
        self.common.set(Some(c));
    }

    pub(crate) fn send(&self, m: Out) {
        if m.to == Side::Parent && let Some(parent) = self.worker_parent.get() {
            parent.push(m);
            bare_net::parallel::wake();
        } else {
            self.outbox.borrow_mut().push(m);
        }
    }

    pub(crate) fn outbox_len(&self) -> usize {
        self.outbox.borrow().len() + self.worker_parent.get().map_or(0, |m| m.len())
    }

    /// Take the messages of the outbox for which `f` is true, in order.
    fn take_out(&self, f: impl Fn(&Out) -> bool) -> Vec<Out> {
        let mut out = self.outbox.borrow_mut();
        let (take, keep) = std::mem::take(&mut *out).into_iter().partition(|m| f(m));
        *out = keep;
        take
    }

    /// The parent gives this child page its other frames before each turn. The windows of frames that left are dropped.
    fn set_siblings(&self, list: Vec<(String, FrameId)>) {
        self.wins.borrow_mut().retain(|_, e| !matches!(e.0.side, Side::Sibling(k) if !list.iter().any(|s| s.1 == k)));
        *self.siblings.borrow_mut() = list;
    }

    /// The sibling frame whose iframe has the name `name` (the first in slot order).
    pub(crate) fn sibling_named(&self, name: &str) -> Option<FrameId> {
        if name.is_empty() {
            return None;
        }
        self.siblings.borrow().iter().find(|s| s.0 == name).map(|s| s.1)
    }

    pub(crate) fn has_sibling(&self, id: FrameId) -> bool {
        self.siblings.borrow().iter().any(|s| s.1 == id)
    }

    /// The window of `side` in this heap, if a script or the setup made it.
    pub(crate) fn proxy_of(&self, side: Side) -> Option<E::Obj> {
        self.wins.borrow().values().find(|e| e.0.side == side && !e.0.location).map(|e| e.0.proxy)
    }

    /// The target of the window `proxy` (not of its location).
    pub(crate) fn target_of(&self, proxy: E::Obj) -> Option<E::Obj> {
        self.wins.borrow().iter().find(|(_, e)| e.0.proxy == proxy && !e.0.location).map(|(&t, _)| t)
    }

    pub(crate) fn window_of(&self, id: FrameId) -> Option<E::Obj> {
        self.slots.borrow().get(id as usize)?.as_ref()?.win
    }

    pub(crate) fn set_window(&self, id: FrameId, w: E::Obj) {
        if let Some(Some(s)) = self.slots.borrow_mut().get_mut(id as usize) {
            s.win = Some(w);
        }
    }

    /// Is the child `id` still a frame of this page?
    pub(crate) fn alive(&self, id: FrameId) -> bool {
        self.slots.borrow().get(id as usize).is_some_and(|s| s.is_some())
    }

    /// The frame of the iframe element `n` for a driver: its id and its state (`loading`, `loaded`, or `failed`: the load failed, the
    /// child stopped, or it was saved as a download). `None`: the iframe has no child page (blank, or over a limit).
    pub(crate) fn frame_state(&self, n: NodeId) -> Option<(FrameId, &'static str)> {
        let id = self.id_of(n)?;
        let kids = self.kids.borrow();
        let state = match kids.get(id as usize).and_then(|k| k.as_ref()).map(|k| &k.state) {
            // A slot that the driver has not seen yet loads at its next turn.
            None | Some(State::Loading(_) | State::Start) => "loading",
            Some(State::Run(_)) => "loaded",
            Some(State::Threaded(_) | State::Empty) => "failed",
        };
        Some((id, state))
    }

    /// Lend the running `Browser` of frame `id` to a driver, with the number of its document. The slot reads as empty until `repay`.
    /// `None`: no page runs there (it loads, it failed, or it is already lent).
    pub(crate) fn lend(&self, id: FrameId) -> Option<(Box<Browser<E>>, u64)> {
        let mut kids = self.kids.borrow_mut();
        let k = kids.get_mut(id as usize)?.as_mut()?;
        match std::mem::replace(&mut k.state, State::Empty) {
            State::Run(b) => Some((b, k.doc_no)),
            other => {
                k.state = other;
                None
            }
        }
    }

    /// Give the `Browser` back that `lend` gave.
    pub(crate) fn repay(&self, id: FrameId, b: Box<Browser<E>>) {
        if let Some(Some(k)) = self.kids.borrow_mut().get_mut(id as usize) {
            k.state = State::Run(b);
        }
    }

    /// The iframe element of the child page `id`.
    pub(crate) fn node_of(&self, id: FrameId) -> Option<NodeId> {
        match self.slots.borrow().get(id as usize)?.as_ref()?.of {
            Of::Frame(n) => Some(n),
            _ => None,
        }
    }

    /// The child page of the iframe element `n`.
    pub(crate) fn id_of(&self, n: NodeId) -> Option<FrameId> {
        self.slots.borrow().iter().position(|s| s.as_ref().is_some_and(|s| s.of == Of::Frame(n))).map(|i| i as FrameId)
    }

    #[cfg(test)]
    pub(crate) fn threaded_status(&self) -> Option<Arc<std::sync::atomic::AtomicU8>> {
        self.kids.borrow().iter().flatten().find_map(|child| match &child.state {
            State::Threaded(worker) => Some(worker.status_handle()),
            _ => None,
        })
    }

    /// The child page of the `Worker` object `o`.
    pub(crate) fn worker_id(&self, o: E::Obj) -> Option<FrameId> {
        self.slots.borrow().iter().position(|s| s.as_ref().is_some_and(|s| matches!(s.of, Of::Worker(w, _) if w == o))).map(|i| i as FrameId)
    }

    /// The `Worker` object of the child `id`, when the child is a worker.
    fn worker_obj(&self, id: FrameId) -> Option<E::Obj> {
        match self.slots.borrow().get(id as usize)?.as_ref()?.of {
            Of::Worker(o, _) => Some(o),
            _ => None,
        }
    }

    /// The `Worker` objects that have a live page. They are GC roots: a running worker keeps its object.
    pub(crate) fn workers(&self, out: &mut Vec<E::Obj>) {
        out.extend(self.slots.borrow().iter().flatten().filter_map(|s| if let Of::Worker(o, _) = s.of { Some(o) } else { None }));
    }

    /// Make a worker page for the `Worker` object `o`. `None` when the bounds of child pages are reached or this page has no driver.
    pub(crate) fn add_worker(&self, o: E::Obj, url: String, module: bool) -> Option<FrameId> {
        let cfg = self.cfg()?;
        let lim = cfg.browser;
        if cfg.depth as usize >= lim.max_child_depth || !cfg.reserve(lim.max_child_pages) {
            return None;
        }
        let mut slots = self.slots.borrow_mut();
        slots.push(Some(Slot { of: Of::Worker(o, module), url, dirty: true, win: None, body: None }));
        Some((slots.len() - 1) as FrameId)
    }

    /// Make a worker page for the service worker version `ver`. `None` when the bounds of child pages are reached or this page has no
    /// driver.
    pub(crate) fn add_service(&self, ver: u64, url: String) -> Option<FrameId> {
        let cfg = self.cfg()?;
        let lim = cfg.browser;
        if cfg.depth as usize >= lim.max_child_depth || !cfg.reserve(lim.max_child_pages) {
            return None;
        }
        let mut slots = self.slots.borrow_mut();
        slots.push(Some(Slot { of: Of::Service(ver), url, dirty: true, win: None, body: None }));
        Some((slots.len() - 1) as FrameId)
    }

    /// End the child `id` (`terminate()`, or `close()` in the worker). The next turn drops its page.
    pub(crate) fn end(&self, id: FrameId) {
        let Some(cfg) = self.cfg() else { return };
        if let Some(s) = self.slots.borrow_mut().get_mut(id as usize) {
            if s.take().is_some() {
                cfg.release(1);
            }
        }
        if let Some(child) = self.kids.borrow_mut().get_mut(id as usize)
            && child.as_ref().is_some_and(|child| matches!(child.state, State::Threaded(_)))
        {
            *child = None;
        }
    }

    /// Make the `Dom` of a top page ready for children. A child page was set up before by its parent, and keeps that.
    pub(crate) fn configure(&self, dom_lim: BrowserLimits, client: Client, page: PageLimits, fetch: FetchLimits, top_site: Option<String>) {
        if self.cfg.borrow().is_some() {
            return;
        }
        let env = self.env.borrow_mut().take().unwrap_or_default();
        *self.cfg.borrow_mut() = Some(Rc::new(Cfg { env, client, page, fetch, browser: dom_lim, total: Arc::new(AtomicUsize::new(0)), depth: 0, top_site, hub: Arc::default(), input: Arc::default(), path: Vec::new() }));
    }

    pub(crate) fn set_env(&self, env: KidEnv) {
        *self.env.borrow_mut() = Some(env);
    }

    /// The iframe element `n` has `url` as its document (`None`: no child page: blank, or a `src` that is not http(s)).
    pub(crate) fn request(&self, d: &Dom<E>, it: &mut E::Vm, n: NodeId, url: Option<String>) {
        let Some(cfg) = self.cfg() else { return };
        // A page can hold itself once, as in Chrome: the frame stays as it is when its URL is already on two pages of the way up.
        if let Some(u) = url.as_deref().and_then(|u| u.split('#').next()) && cfg.path_of(d).iter().filter(|p| *p == u).count() > 1 {
            return;
        }
        let mut slots = self.slots.borrow_mut();
        let at = slots.iter().position(|s| s.as_ref().is_some_and(|s| s.of == Of::Frame(n)));
        match (at, url) {
            (Some(i), Some(url)) => {
                if let Some(s) = slots[i].as_mut() {
                    s.url = url;
                    s.dirty = true;
                    s.body = None;
                }
            }
            (Some(i), None) => {
                slots[i] = None;
                cfg.release(1);
            }
            (None, Some(url)) => {
                let lim = cfg.browser;
                if cfg.depth as usize >= lim.max_child_depth || !cfg.reserve(lim.max_child_pages) {
                    crate::browser_console::push_text(d, it, ConsoleLevel::Warn, "An iframe was not loaded: the limit of child pages or of their nesting depth is reached");
                    return;
                }
                slots.push(Some(Slot { of: Of::Frame(n), url, dirty: true, win: None, body: None }));
            }
            (None, None) => {}
        }
    }

    /// `location` of the window of child `id` was set.
    pub(crate) fn navigate(&self, d: &Dom<E>, id: FrameId, url: &str) {
        let blob = crate::browser_web::is_blob_url(url).then(|| url.trim_matches(|c: char| c <= ' ').to_string());
        let Some(url) = blob.or_else(|| d.resolve_http(url).filter(|u| !u.starts_with("about:"))) else { return };
        if let Some(Some(s)) = self.slots.borrow_mut().get_mut(id as usize) {
            s.url = url;
            s.dirty = true;
            s.body = None;
        }
    }

    /// A form submitted to the frame with the name `name` (its `target`): the frame of this page with that name loads `url`, a POST with
    /// `body`. Gives false when no frame of this page has the name.
    pub(crate) fn submit_to(&self, d: &Dom<E>, name: &str, url: String, body: Option<crate::browser_navigation::Body>) -> bool {
        let doc = d.doc.borrow();
        let Some(atom) = doc.find_atom("name") else { return false };
        let mut slots = self.slots.borrow_mut();
        if let Some(s) = slots.iter_mut().flatten().find(|s| matches!(s.of, Of::Frame(n) if connected(&doc, n) && doc.attr(n, atom) == Some(name))) {
            s.url = url;
            s.dirty = true;
            s.body = body;
            return true;
        }
        // A blank iframe has no slot yet: the reply makes its child page.
        let mut stack = vec![doc.root()];
        while let Some(n) = stack.pop() {
            if doc.is_html(n, "iframe") && doc.attr(n, atom) == Some(name) {
                let Some(cfg) = self.cfg() else { return false };
                let lim = cfg.browser;
                if cfg.depth as usize >= lim.max_child_depth || !cfg.reserve(lim.max_child_pages) {
                    return false;
                }
                slots.push(Some(Slot { of: Of::Frame(n), url, dirty: true, win: None, body }));
                return true;
            }
            stack.extend(doc.children(n));
        }
        false
    }

    /// The iframe nodes that slots keep: the arena must not reuse them.
    pub(crate) fn held(&self, out: &mut Vec<NodeId>) {
        out.extend(self.slots.borrow().iter().flatten().filter_map(|s| if let Of::Frame(n) = s.of { Some(n) } else { None }));
    }

    /// Drop the children of iframes that left the document, and request the documents that are marked.
    fn sync(&self, d: &Dom<E>, cfg: &Cfg) {
        let from = base_url(d);
        let mut slots = self.slots.borrow_mut();
        let mut kids = self.kids.borrow_mut();
        kids.resize_with(slots.len(), || None);
        let doc = d.doc.borrow();
        for i in 0..slots.len() {
            if !slots[i].as_ref().is_some_and(|s| live(&doc, s)) {
                if slots[i].take().is_some() {
                    cfg.release(1);
                }
                kids[i] = None;
                self.wins.borrow_mut().retain(|_, e| e.0.side != Side::Child(i as FrameId));
                continue;
            }
            let Some(s) = slots[i].as_mut().filter(|s| s.dirty) else { continue };
            s.dirty = false;
            // The old child ends first, so a heap is never held twice.
            kids[i] = None;
            let site = Url::parse(s.url.split('#').next().unwrap_or("")).ok().map(|u| bare_net::cookie::site_of(&u));
            let label = if s.url == SRCDOC { SRCDOC.to_string() } else { Url::parse(s.url.split('#').next().unwrap_or("")).map_or_else(|_| "?".to_string(), |u| label(&u)) };
            let mut inert = false;
            let (state, worker) = match s.of {
                Of::Frame(n) if s.url == SRCDOC => {
                    let (html, url, off) = srcdoc(&doc, n, &from);
                    inert = off || self.inert.get();
                    (State::Loading(cfg.client.fork().spawn(move |_| crate::browser_session::blob_document(&url, html.as_bytes(), "text/html;charset=utf-8"))), false)
                }
                // A `blob:` document is in the store of this page: the child gets its bytes, with no network. A document URL is http(s)
                // only, so the child gets the URL of this page (a blob URL has the origin of the page that made it), as a worker does.
                Of::Frame(_) if crate::browser_web::is_blob_url(&s.url) => {
                    let doc = crate::browser_web::blob_url_read(d, &s.url).ok_or_else(|| "blob URL not found".to_string());
                    let url = from.clone();
                    (State::Loading(cfg.client.fork().spawn(move |_| doc.and_then(|(b, ty)| crate::browser_session::blob_document(&url, &b, &ty)))), false)
                }
                Of::Frame(_) => (State::Loading(start_load(cfg, s.url.clone(), from.clone(), s.body.take())), false),
                Of::Worker(..) | Of::Service(_) => (State::Start, true),
            };
            // A worker has no element that waits for a `load` event.
            kids[i] = Some(Child { state, started: false, notified: worker, ran: false, delta: 0.0, label, site, doc_no: 0, inert });
        }
        while matches!(slots.last(), Some(None)) {
            slots.pop();
            kids.pop();
        }
    }

    /// Have all the children that are frames of this page now got their `load`?
    pub(crate) fn loaded(&self, d: &Dom<E>) -> bool {
        let slots = self.slots.borrow();
        if slots.is_empty() {
            return true;
        }
        let (kids, doc) = (self.kids.borrow(), d.doc.borrow());
        slots.iter().enumerate().all(|(i, s)| match s {
            Some(Slot { of: Of::Frame(n), .. }) if connected(&doc, *n) => kids.get(i).and_then(|k| k.as_ref()).is_some_and(|k| k.notified),
            _ => true,
        })
    }

    /// Did the children have no turn for `KIDS_EVERY`, while this page ran its own tasks?
    pub(crate) fn turn_due(&self) -> bool {
        let last = self.turned.get().unwrap_or_else(bare_net::vclock::instant);
        self.turned.set(Some(last));
        bare_net::vclock::since(last) >= KIDS_EVERY
    }

    /// Does a child keep the page from settling (a queued task of it, due by `limit` on the page clock, that blocks; or a load)?
    pub(crate) fn blocks(&self, d: &Dom<E>, limit: f64) -> bool {
        // A wire in the hub waits for a page to take it. A service worker change or event waits for this page.
        if self.hub_busy() || self.sw_on.get() && crate::browser_sw::busy(d) {
            return true;
        }
        let slots = self.slots.borrow();
        if slots.is_empty() {
            return false;
        }
        let (kids, doc) = (self.kids.borrow(), d.doc.borrow());
        kids.iter().enumerate().any(|(i, k)| {
            let live = slots.get(i).and_then(|s| s.as_ref()).is_some_and(|s| live(&doc, s));
            live && match k.as_ref().map(|k| (&k.state, k.delta)) {
                Some((State::Loading(_) | State::Start, _)) => true,
                Some((State::Run(b), delta)) => b.blocks_settle(limit - delta),
                // Live only: a page that is not live has no wait for a thread in its settle loop.
                Some((State::Threaded(worker), _)) => worker.ready() || d.fetch.live.get() && worker.level() == Level::Runs,
                _ => false,
            }
        })
    }

    /// Does a live child still load its document?
    pub(crate) fn loading(&self, d: &Dom<E>) -> bool {
        if self.sw_on.get() && crate::browser_sw::fetching(d) {
            return true;
        }
        let slots = self.slots.borrow();
        let (kids, doc) = (self.kids.borrow(), d.doc.borrow());
        kids.iter().enumerate().any(|(i, k)| {
            matches!(k.as_ref().map(|k| &k.state), Some(State::Loading(_) | State::Start)) && slots.get(i).and_then(|s| s.as_ref()).is_some_and(|s| live(&doc, s))
        })
    }

    /// Call `f` with each child page of this thread that runs.
    pub(crate) fn each_page(&self, mut f: impl FnMut(&Browser<E>)) {
        for k in self.kids.borrow().iter().flatten() {
            if let State::Run(b) = &k.state {
                f(b);
            }
        }
    }

    /// The earliest due time of a task of a child, on the page clock.
    pub(crate) fn next_due(&self) -> Option<f64> {
        self.kids.borrow().iter().flatten().filter_map(|k| match &k.state {
            State::Run(b) => b.next_scheduled_due().map(|t| t + k.delta),
            _ => None,
        }).min_by(|a, b| a.total_cmp(b))
    }

    /// Does the outbox hold a message that the next turn takes? A turn can end (`sliced`) with a message that a handler posted for a
    /// child. A Worker that still loads keeps its messages for its page, so they are not work.
    fn out_ready(&self) -> bool {
        let (kids, slots) = (self.kids.borrow(), self.slots.borrow());
        let early = |i: usize| match kids.get(i) {
            Some(Some(Child { state: State::Loading(_), .. })) => true,
            Some(Some(Child { state: State::Run(_), ran: false, started: true, .. })) => matches!(slots.get(i), Some(Some(Slot { of: Of::Worker(..), .. }))),
            _ => false,
        };
        self.outbox.borrow().iter().any(|m| !matches!(m.to, Side::Child(i) if early(i as usize)))
    }

    /// Live: can a turn do something for a child now (`Some(true)`), or does a child wait for the network (`Some(false)`)?
    pub(crate) fn live_work(&self, d: &Dom<E>, streams: bool) -> Option<bool> {
        // A slot whose document is not requested yet, or a wire in the hub: the next turn starts the load or takes the wire.
        let wires = self.hub_busy();
        let far = wires && self.worker_parent.get().is_none() && self.hub().is_some_and(|h| h.waits_for_threads());
        if wires && !far || self.slots.borrow().iter().flatten().any(|s| s.dirty) || self.out_ready() {
            return Some(true);
        }
        let mut out = far.then_some(false);
        if self.sw_on.get() {
            match crate::browser_sw::live_work(d) {
                Some(true) => return Some(true),
                w => out = out.or(w),
            }
        }
        for k in self.kids.borrow().iter().flatten() {
            let w = match &k.state {
                State::Loading(t) => Some(t.done()),
                State::Start => Some(true),
                // A page that has not had its first turn: that turn runs its scripts.
                State::Run(_) if !k.started => Some(true),
                State::Run(b) => b.live_work_of(streams),
                // The thread wakes this page when it goes idle. The level first: a worker that is idle has posted all its messages.
                State::Threaded(worker) => {
                    let level = worker.level();
                    if worker.ready() { Some(true) } else { (level > if streams { Level::Idle } else { Level::Streams }).then_some(false) }
                }
                State::Empty => None,
            };
            match w {
                Some(true) => return Some(true),
                Some(false) => out = Some(false),
                None => {}
            }
        }
        out
    }
}

/// What one turn of the children did.
#[derive(Default)]
pub(crate) struct Turn {
    /// Steps that changed a page: a document came in, a task ran, a page went on.
    pub work: usize,
    /// Tasks that ran (they count in the budget of the page).
    pub tasks: usize,
    /// The iframe elements that must get `load`.
    pub loaded: Vec<NodeId>,
    pub diags: Vec<String>,
}

impl<E: Eng> Browser<E> {
    /// The environment that this page gives its children. Call before `run_page`.
    pub fn set_child_env(&mut self, env: KidEnv) {
        self.dom.kids.set_env(env);
    }

    /// Make the child `Browser` for a document that came in.
    fn child_browser(&self, cfg: &Cfg, of: Of<E::Obj>, url: &str, html: &str, inert: bool, srcdoc: bool) -> Result<(Browser<E>, f64), String> {
        let mut doc = tree::parse(html);
        if inert {
            strip_scripts(&mut doc);
        }
        let mut b = Browser::<E>::make(doc, cfg.browser, cfg.env.eval, cfg.env.heap).map_err(|_| "the realm could not be made".to_string())?;
        crate::browser_wasm::adopt_engine(&b.dom, crate::browser_wasm::engine(&self.dom));
        // The size of the iframe box in the parent when a layout exists, else the size of a default iframe.
        let box_size = if let Of::Frame(node) = of { self.dom.cached_box_size(node) } else { None };
        let (w, h) = box_size.unwrap_or((300.0, 150.0));
        b.set_viewport(w, h).map_err(|_| "the viewport is invalid".to_string())?;
        let emu = self.dom.emu.borrow().clone();
        b.set_emulation(emu.as_deref()).map_err(|_| "the emulation could not be set".to_string())?;
        if self.uses_virtual_clock() {
            b.use_virtual_clock();
        }
        // A frame or a worker of a live page waits for no download in its turn either: the page and its other children go on.
        if self.live() {
            b.dom.fetch.live.set(true);
            b.dom.scripts.split.set(true);
        }
        let delta = self.now() - b.now();
        b.attach_storage(self.dom.nav.s.borrow().store.clone());
        b.set_document_url(url).map_err(|_| "the document URL could not be configured".to_string())?;
        if cfg.env.downloads.is_some() {
            b.enable_downloads();
        }
        b.start_refresh();
        let depth = cfg.depth + 1;
        let mut kid = cfg.fork();
        kid.depth = depth;
        kid.path = cfg.path_of(&self.dom);
        if let Some(u) = url.split('#').next().filter(|_| !srcdoc) {
            kid.path.push(u.to_string());
        }
        if kid.client.has_embedder_policy() && matches!(of, Of::Frame(_)) {
            let origin = crate::browser_doc_url::doc_url(url).map_err(|_| "the frame URL is invalid".to_string())?;
            kid.client.require_corp(origin);
        }
        *b.dom.kids.cfg.borrow_mut() = Some(Rc::new(kid));
        b.dom.kids.page.set(cfg.hub.new_page());
        b.dom.kids.poll.set(true);
        b.dom.kids.inert.set(inert);
        let dom = b.dom.clone();
        // The name of the iframe is the name of the window of its child page.
        let name = match of {
            Of::Frame(n) => self.dom.doc.borrow().find_atom("name").and_then(|a| self.dom.doc.borrow().attr(n, a).map(str::to_string)),
            _ => None,
        };
        let up = match of {
            Of::Frame(_) => b.it.host_scope_o(|it| crate::browser_remote_window::install_up(&dom, it, depth)),
            // A worker has no parent window: it talks to its `Worker` object through its own global.
            Of::Worker(..) => b.it.host_scope_o(|it| crate::browser_worker::install_scope(&dom, it)),
            Of::Service(ver) => b.it.host_scope_o(|it| crate::browser_sw::install_worker(&dom, it, ver)),
        };
        up.map_err(|_| "the window could not be set up".to_string())?;
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            b.it.host_scope_o(|it| {
                let (k, v) = (dom.key(it, "name")?, dom.js_str(it, &name)?);
                it.define_data(it.global_object(), k, v, true, true, true)
            }).map_err(|_| "the window name could not be set".to_string())?;
        }
        if matches!(of, Of::Frame(_)) {
            crate::browser_sw::navigated(&b.dom);
        }
        Ok((b, delta))
    }

    /// One turn for each child page, in slot order. The page calls it when it has no task of its own to run. `advance`: the virtual
    /// clock of the children moves to the clock of this page first. `wait`: a child that loads is waited for (this page has nothing else
    /// to do), else only when the page is not live.
    /// The earliest idle collection that a child page in this thread waits for (`Browser::idle_due`).
    pub(crate) fn kids_idle_due(&self) -> Option<std::time::Instant> {
        self.dom.kids.kids.borrow().iter().flatten().filter_map(|c| match &c.state {
            State::Run(b) => b.idle_due(),
            _ => None,
        }).min()
    }

    /// The idle collections of the child pages in this thread (`Browser::idle_collect`). A fault stays for the next turn of the child.
    /// Gives whether a child page re-compacted (`Browser::idle_step`): the caller trims.
    pub(crate) fn kids_idle_collect(&mut self) -> bool {
        let n = self.dom.kids.kids.borrow().len();
        let mut frag = false;
        for i in 0..n {
            let Some(mut ch) = self.dom.kids.kids.borrow_mut().get_mut(i).and_then(|k| k.take()) else { continue };
            if let State::Run(b) = &mut ch.state {
                frag |= b.idle_step().is_ok_and(|(_, f)| f);
            }
            if let Some(slot) = self.dom.kids.kids.borrow_mut().get_mut(i) {
                *slot = Some(ch);
            }
        }
        frag
    }

    pub(crate) fn kids_turn(&mut self, advance: bool, wait: bool) -> Turn {
        let mut t = Turn::default();
        let Some(cfg) = self.dom.kids.cfg() else { return t };
        self.dom.popup.deliver(&self.dom, &mut self.it, &mut t);
        self.dom.deliver_storage(&mut self.it, &mut t);
        let block = wait || !self.live();
        // The service workers of this page first: its jobs, its inbox, and the workers that it starts (they get a slot).
        if self.dom.kids.sw_on.get() {
            t.work += self.sw_turn(block);
        }
        self.dom.kids.sync(&self.dom, &cfg);
        let from = base_url(&self.dom);
        // Workers whose script did not load (their object gets `error`), and workers that called `close()`.
        let (mut failed, mut ended, mut sw_stop) = (Vec::new(), Vec::new(), Vec::new());
        let n = self.dom.kids.kids.borrow().len();
        // The frames of this page with the names of their iframes, for the sibling lookup of each child (`Kids::set_siblings`).
        let frames: Vec<(String, FrameId)> = if n > 1 {
            let (doc, slots) = (self.dom.doc.borrow(), self.dom.kids.slots.borrow());
            let atom = doc.find_atom("name");
            slots.iter().enumerate().filter_map(|(i, s)| match s.as_ref()?.of {
                Of::Frame(node) => Some((atom.and_then(|a| doc.attr(node, a)).unwrap_or("").to_string(), i as FrameId)),
                _ => None,
            }).collect()
        } else {
            Vec::new()
        };
        // The wires for the ports of this page (a page that has no split port has no end: the call does nothing).
        if cfg.hub.busy() {
            match self.it.host_scope_o(|it| run::<E, _>(it, |s| self.dom.take_wires(s))) {
                Ok(k) => t.work += k,
                Err(e) => t.diags.push(format!("a message was dropped: {e:?}")),
            }
        }
        for i in 0..n {
            let Some(mut ch) = self.dom.kids.kids.borrow_mut().get_mut(i).and_then(|k| k.take()) else { continue };
            let Some((of, slot_url)) = self.dom.kids.slots.borrow().get(i).and_then(|s| s.as_ref()).map(|s| (s.of, s.url.clone())) else { continue };
            let mut down = if self.dom.kids.outbox_len() > 0 { self.dom.kids.take_out(|m| m.to == Side::Child(i as FrameId)) } else { Vec::new() };
            let mut fail = |ch: &mut Child<E>, t: &mut Turn, why: String| {
                t.diags.push(format!("{} {}: {why}", if matches!(of, Of::Frame(_)) { "frame" } else { "worker" }, ch.label));
                match of {
                    Of::Service(ver) => sw_stop.push(ver),
                    Of::Frame(node) if !ch.notified => {
                        ch.notified = true;
                        t.loaded.push(node);
                    }
                    Of::Worker(o, _) => failed.push(o),
                    Of::Frame(_) => {}
                }
                State::Empty
            };
            ch.state = match std::mem::replace(&mut ch.state, State::Empty) {
                State::Loading(task) if !block && !task.done() => State::Loading(task),
                State::Start if self.threads_workers() && !matches!(of, Of::Service(_)) => {
                    match ThreadWorker::start::<E>(&cfg, &self.dom, &slot_url, of, &from) {
                        Ok((worker, url)) => {
                            ch.label = Url::parse(&url).map_or_else(|_| ch.label.clone(), |u| label(&u));
                            t.work += 1;
                            State::Threaded(worker)
                        }
                        Err(why) => fail(&mut ch, &mut t, why),
                    }
                }
                State::Threaded(worker) => {
                    for m in std::mem::take(&mut down) {
                        worker.post(m);
                    }
                    let finished = worker.finished();
                    for m in worker.take() {
                        t.work += 1;
                        self.route_up(&cfg, i as FrameId, m, &mut t);
                    }
                    for note in worker.notes() {
                        match note {
                            Note::Console(level, text) => crate::browser_console::push_text(&self.dom, &mut self.it, level, &format!("{}: {text}", ch.label)),
                            Note::Report(r) => self.push_child_report(r, &ch.label),
                            Note::Line(line) => t.diags.push(format!("worker {}: {line}", ch.label)),
                        }
                    }
                    match finished {
                        Some(true) => fail(&mut ch, &mut t, "the worker failed".into()),
                        Some(false) => {
                            ended.push(i as FrameId);
                            State::Empty
                        }
                        None => State::Threaded(worker),
                    }
                }
                st @ (State::Loading(_) | State::Start) => {
                    t.work += 1;
                    let got = match st {
                        State::Loading(task) => task.wait().unwrap_or_else(|| Err("network error".into())).map(|doc| (doc.url, doc.html, None)),
                        _ => match of {
                            Of::Worker(_, module) => worker_doc(&slot_url, module, &from),
                            Of::Service(ver) => crate::browser_sw::worker_doc(&self.dom, ver),
                            Of::Frame(_) => Ok((slot_url.clone(), String::new(), None)),
                        },
                    };
                    match got {
                        Ok((url, html, text)) => match self.child_browser(&cfg, of, &url, &html, ch.inert, ch.label == SRCDOC) {
                            Ok((mut b, delta)) => {
                                if let Some(text) = text {
                                    ch.ran = true;
                                    let r = b.run_script(&text);
                                    if let Err(e) = &r {
                                        t.diags.push(format!("worker {}: the script threw: {e:?}", ch.label));
                                    }
                                    if let Of::Service(ver) = of {
                                        crate::browser_sw::evaluated(&self.dom, &b, ver, r.is_ok());
                                    }
                                }
                                ch.delta = delta;
                                ch.site = crate::browser_doc_url::doc_url(&url).ok().map(|u| bare_net::cookie::site_of(&u));
                                ch.label = Url::parse(url.split('#').next().unwrap_or("")).map_or_else(|_| ch.label.clone(), |u| label(&u));
                                ch.started = false;
                                ch.doc_no = NEXT_DOC_NO.fetch_add(1, Relaxed);
                                State::Run(Box::new(b))
                            }
                            Err(why) => fail(&mut ch, &mut t, why),
                        },
                        Err(why) => fail(&mut ch, &mut t, why),
                    }
                }
                State::Run(mut b) => {
                    let parent = b.dom.kids.proxy_of(Side::Parent);
                    if matches!(of, Of::Frame(_)) && (n > 1 || !b.dom.kids.siblings.borrow().is_empty()) {
                        b.dom.kids.set_siblings(frames.iter().filter(|s| s.1 != i as FrameId).cloned().collect());
                    }
                    if cfg.hub.busy() {
                        match b.it.host_scope_o(|it| run::<E, _>(it, |s| b.dom.take_wires(s))) {
                            Ok(k) => t.work += k,
                            Err(e) => t.diags.push(format!("frame {}: a message was dropped: {e:?}", ch.label)),
                        }
                    }
                    // A worker that waits for its script has no listener yet: its messages stay in the outbox.
                    let early = self.live() && matches!(of, Of::Worker(..)) && !ch.ran;
                    for m in if early { Vec::new() } else { std::mem::take(&mut down) } {
                        t.work += 1;
                        let r = b.it.host_scope_o(|it| {
                            let source = match m.via {
                                Some(k) => match E::kind(b.dom.sibling_window(it, k)?) {
                                    Val::Object(o) => Some(o),
                                    _ => None,
                                },
                                None => parent,
                            };
                            b.dom.deliver(it, m, source)
                        });
                        if let Err(e) = r {
                            t.diags.push(format!("frame {}: a message was dropped: {e:?}", ch.label));
                        }
                    }
                    if let Of::Service(_) = of {
                        t.work += b.dispatch_events(self.now());
                    }
                    let url = b.document_url().unwrap_or_default();
                    let ready = b.ready_level();
                    if advance && self.uses_virtual_clock() {
                        // The due time of the child, moved to the page clock and back, can differ by one ulp. A task that this page
                        // sees as due must be due for the child too, or the page waits for it for ever.
                        let (now, mut to) = (self.now(), self.now() - ch.delta);
                        if let Some(due) = b.next_scheduled_due().filter(|due| due + ch.delta <= now) {
                            to = to.max(due);
                        }
                        b.dom.kids.poll_to.set(Some(to));
                    }
                    let child_cfg = b.dom.kids.cfg().expect("child is configured");
                    let r = if ch.started {
                        let mut c = child_cfg.client.fork();
                        c.set_site(ch.site.clone());
                        b.resume_page(c, cfg.page.clone(), &[])
                    } else {
                        ch.started = true;
                        let (c, f) = (child_cfg.client.fork(), child_cfg.client.fork());
                        b.run_page(PageConfig { url, client: c, limits: cfg.page.clone(), fetch: Some((f, cfg.fetch)) })
                    };
                    t.tasks += r.tasks;
                    // A worker has one script element: no script ran when the script did not load.
                    ch.ran |= r.scripts_run > 0;
                    let unloaded = matches!(of, Of::Worker(..)) && !ch.ran && (b.loaded() || !self.live());
                    let closed = b.dom.kids.closed.get();
                    if r.tasks > 0 || r.scripts_run > 0 || b.ready_level() != ready || b.dom.kids.did.take() {
                        t.work += 1;
                    }
                    for line in &r.diagnostics {
                        t.diags.push(format!("frame {}: {line}", ch.label));
                    }
                    self.take_child_output(&mut b, &ch.label);
                    if b.dom.kids.outbox_len() > 0 {
                        for m in b.dom.kids.take_out(|m| !matches!(m.to, Side::Child(_))) {
                            t.work += 1;
                            self.route_up(&cfg, i as FrameId, m, &mut t);
                        }
                    }
                    let idle = if let Of::Service(ver) = of { crate::browser_sw::after_turn(&self.dom, &mut b, ver, self.now()) } else { false };
                    match r.stop {
                        _ if unloaded => fail(&mut ch, &mut t, "the worker script did not load".into()),
                        _ if idle => {
                            ended.push(i as FrameId);
                            State::Empty
                        }
                        _ if closed => {
                            ended.push(i as FrameId);
                            State::Empty
                        }
                        Stop::Settled => {
                            if let (true, false, Of::Frame(node)) = (b.loaded(), ch.notified, of) {
                                ch.notified = true;
                                t.loaded.push(node);
                            }
                            State::Run(b)
                        }
                        Stop::Navigate(nav) => {
                            // The child asked for a new document: the old page ends first.
                            drop(b);
                            t.work += 1;
                            let url = nav.0.url.clone();
                            let from = nav.0.from.split('#').next().unwrap_or("").to_string();
                            ch.started = false;
                            ch.notified = false;
                            ch.inert = false;
                            ch.label = Url::parse(url.split('#').next().unwrap_or("")).map_or_else(|_| "?".to_string(), |u| label(&u));
                            State::Loading(start_load(&cfg, url, from, nav.0.body.clone()))
                        }
                        stop => {
                            t.work += 1;
                            fail(&mut ch, &mut t, format!("stopped: {stop:?}"))
                        }
                    }
                }
                State::Empty => State::Empty,
            };
            // A message for a frame that did not run is dropped: its ports never arrive. A worker keeps it until its page runs.
            for m in down {
                match (of, &ch.state) {
                    (Of::Worker(..), State::Loading(_) | State::Start | State::Run(_)) => self.dom.kids.send(m),
                    (Of::Worker(..), State::Threaded(worker)) => worker.post(m),
                    _ => cfg.hub.release(m.cloned.moved()),
                }
            }
            if let Some(slot) = self.dom.kids.kids.borrow_mut().get_mut(i) {
                *slot = Some(ch);
            }
        }
        for id in ended {
            self.dom.kids.end(id);
        }
        for ver in sw_stop {
            crate::browser_sw::stopped(&self.dom, ver);
        }
        for o in failed {
            if let Err(e) = self.it.host_scope_o(|it| self.dom.worker_error(it, o)) {
                t.diags.push(format!("a worker error was dropped: {e:?}"));
            }
        }
        // Each live child took its messages above. What is left is for a frame that was removed (drop it), or for a worker that starts.
        if self.dom.kids.outbox_len() > 0 {
            for m in self.dom.kids.take_out(|m| matches!(m.to, Side::Child(id) if !self.dom.kids.alive(id))) {
                cfg.hub.release(m.cloned.moved());
            }
        }
        t
    }

    /// A message that the child `i` posted to its parent or to the top page. A message for the top page goes up one level in each turn.
    fn route_up(&mut self, cfg: &Cfg, i: FrameId, m: Out, t: &mut Turn) {
        // A message to a sibling waits in the outbox of this page for the turn of that child.
        if let Side::Sibling(k) = m.to {
            return self.dom.kids.send(Out { to: Side::Child(k), via: Some(i), ..m });
        }
        if m.to == Side::Top && cfg.depth > 0 {
            return self.dom.kids.send(m);
        }
        if let (Side::Parent, Some(o)) = (m.to, self.dom.kids.worker_obj(i)) {
            if let Err(e) = self.it.host_scope_o(|it| self.dom.deliver_at(it, m, o)) {
                t.diags.push(format!("a message was dropped: {e:?}"));
            }
            return;
        }
        // The top page sees only its own children as windows, so a deeper sender has no `source`.
        let from_child = m.to == Side::Parent;
        let r = self.it.host_scope_o(|it| {
            let source = if from_child {
                match E::kind(self.dom.child_window(it, i)?) {
                    Val::Object(o) => Some(o),
                    _ => None,
                }
            } else {
                None
            };
            self.dom.deliver(it, m, source)
        });
        if let Err(e) = r {
            t.diags.push(format!("a message was dropped: {e:?}"));
        }
    }

    /// Does a dedicated worker of this page get its own thread? In a cross-origin isolated page always (`Atomics.wait` may block it), and in a
    /// live page, so that its scripts do not hold the page. On a virtual clock the driver moves all the pages together, on one thread.
    fn threads_workers(&self) -> bool {
        self.dom.agent_cluster.get().is_some() || self.live() && !self.uses_virtual_clock() && !bare_net::vclock::on()
    }

    /// Move the console records and the reports of a child into this page, with the label of the child as their source.
    fn take_child_output(&mut self, child: &mut Browser<E>, label: &str) {
        for rec in child.take_console_records() {
            let text = child.format_console_record(&rec).unwrap_or_default();
            crate::browser_console::push_text(&self.dom, &mut self.it, rec.level, &format!("{label}: {text}"));
        }
        for r in child.take_reports() {
            self.push_child_report(r, label);
        }
    }

    fn push_child_report(&self, mut r: Report, label: &str) {
        r.message = format!("{label}: {}", r.message);
        let mut st = self.dom.st.borrow_mut();
        if st.reports.len() >= self.dom.lim.max_reports {
            st.reports.pop_front();
            st.dropped_reports += 1;
        }
        st.reports.push_back(r);
    }
}

impl<E: Eng> Dom<E> {
    /// A message from another page reaches this page: drop it if the target origin does not match, else queue a `message` event for the
    /// window. `source` is the window of the sender in this heap.
    pub(crate) fn deliver(&self, it: &mut E::Vm, mut m: Out, source: Option<E::Obj>) -> R<E, ()> {
        if m.target_origin != "*" && m.target_origin != self.window_origin() {
            if let Some(h) = self.kids.hub() {
                h.release(m.cloned.moved());
            }
            return Ok(());
        }
        let bytes = 16usize.saturating_add(m.cloned.cost());
        let (data, ports, error) = run::<E, _>(it, |s| self.receive_clone(s, &mut m.cloned))?;
        let global = *self.global.get().expect("installed");
        self.queue_delivered(global, data, ports.into_boxed_slice(), bytes, Some(Box::new(Sender { origin: m.origin, source })), error)
    }

    /// A message from a worker page reaches its `Worker` object `o`: a `message` event with no origin and no source.
    fn deliver_at(&self, it: &mut E::Vm, mut m: Out, o: E::Obj) -> R<E, ()> {
        let bytes = 16usize.saturating_add(m.cloned.cost());
        let (data, ports, error) = run::<E, _>(it, |s| self.receive_clone(s, &mut m.cloned))?;
        self.queue_delivered(o, data, ports.into_boxed_slice(), bytes, None, error)
    }

    /// The size of the content box of `n` in the last layout of this page, if there is one. It never makes a layout.
    pub(crate) fn cached_box_size(&self, n: NodeId) -> Option<(f32, f32)> {
        let shared = self.geometry.shared.borrow();
        let lay = &shared.as_ref()?.lay;
        let styles = self.last_styles()?;
        let r = crate::browser_used::Ctx::new(&self.doc.borrow(), &styles, &lay.layout, &lay.areas, n).content_box(n).ok()?;
        (r.w > 0.0 && r.h > 0.0).then_some((r.w, r.h))
    }
}
