//! The document session: the outer driver that loads a document, runs it with [`Browser::run_page`], and acts on the
//! navigations that its scripts ask for. One `Session` is one browsing session: the same [`WebStorage`] (local and
//! session storage) lives through every document, and nothing else does.
//!
//! One document = one fresh `Browser` (a new JS realm, a new DOM, new timers, a new `fetch` queue, a new fork of the session client: the connections stay, the cache does not).
//! `location.assign/replace/reload`, `history.go(0)` and a changed `location.href` end the run of the old document at
//! once ([`Stop::Navigate`]): no old script, timer, event or `fetch` callback runs after the request. The old `Browser` is
//! dropped BEFORE the next document is requested, so a heap is never held twice. A navigation to another origin gets the
//! storage of that origin (storage is keyed by origin) and a `fetch` that reaches only that origin.
//! `history.pushState/replaceState`, fragment changes and `back/forward` inside one document stay in `run_page`.
//!
//! Bounds (`SessionLimits`), all shared by the documents of one run: documents, wall time, tasks and rounds in total
//! (each document gets what is left), redirects of one navigation, bytes of one document. A limit ends the session with
//! its own [`SessionStop`]; the reason of the last document is kept (`Page`). A fatal error of a document ends the
//! session and nothing is loaded after it, also when a navigation is queued.
//!
//! `Session::resume(&[Input])` goes on with the settled document: the existing `click`, `type_text` and `submit` primitives,
//! then the same rounds of `run_page` (no reload, no second loop). The budgets above are session-wide: documents, tasks,
//! rounds and time (time inside `run` and `resume` only) stay spent. Every stop but `Settled` ends the session for good.
//!
//! Document load: GET, redirects followed here one by one (`Client::send_once`: a redirect is checked before any socket
//! opens): at most `max_redirects`, http or https only, no downgrade from https to http. The status must be 2xx (a
//! 404 page is not run), `Content-Type` `text/html` (XML/XHTML is unsupported), no `Content-Encoding` that `bare_net` cannot undo, at most
//! `max_document_bytes`. The text is decoded by `bare_html::encoding`. A form `POST` sends its body once; a 301, 302 or 303
//! redirect of it is a `GET` without the body, a 307 or 308 is refused (a body is never sent twice). Gates: no cookies
//! (the client has none); `Referer` only for the document of a frame; a failed load ends the session (the old page stays gone, as a browser error page would).
//!
//! Streamed document (live, real clock). The worker gives an HTML body to the page thread as it reads it (`Feed`): `encoding::Decoder` makes
//! the text, `Parsing` takes each piece, the preload scan (`Scan`) starts the fetches of the scripts and sheets that it finds, and
//! `tree::Parser` builds the tree while the rest of the body is on its way. No script runs before the tree is complete (the loader keeps
//! its pre-parsed model), so the tree, the order of the scripts and the events are the same as for a body that came in one piece. A redirect,
//! a type that is not HTML, a download and an encoded body keep the whole-body path. A body that fails or is too big fails the load, as before.
//! On the benchmark clock (`vclock::on`) and in a run that is not live, the document is one task: no race of two threads sets the cuts.
//!
//! History of documents: the session keeps the URL of each document it loaded, and where it is (`hist`, `at`). A `back` or `forward`
//! (`history.go(n)`, Alt+Left, a mouse button) past the end of the document's own entries loads the neighbor document again from
//! its URL (no cache: the state of that page, its `history.state` and its form values are not restored). A neighbor that a form
//! `POST` made is not loaded again (a body is never sent twice; Chrome asks first): the traversal does nothing. The scroll offset of
//! a document is kept when it ends and put back when a traversal loads it again. A new navigation drops the entries after it.
//!
//! Settled (the rule of `Browser::run_page`; the same for `run` and `resume`). A page is settled when a round does no work and
//! none of the tasks that are due within the quiet window (`page.quiet`) blocks. Work is a script, a network task (`fetch`,
//! XHR, script, style sheet, preload), a timer, a message, a frame or a traversal that ran in the round. All network I/O
//! happens inside the rounds, one request at a time, so "no request in flight" holds by construction: a settled page has no
//! request queued or running. One exception: a live page moves an XHR GET that has had no reply for 3 s off the ordered queue
//! (a long-poll, `Dom::sync_detached`). It stays open and does not hold the settle; its reply is work when it arrives. A queued task blocks, with two exceptions:
//! - A recurring timer whose last run was quiet. A timer is recurring if it is a `setInterval`, or a `setTimeout` whose own
//!   callback (the same function object) armed it again, and its delay is at least 16 ms (one frame; a faster timer is a
//!   work loop and blocks, until a `setInterval` of 4 ms or more had 300 ms of runs that changed nothing). A run is quiet if it changed the DOM at most 8 times (node added or removed, attribute or
//!   text written), queued no fetch, script or traversal, and queued no task except its own re-arm. A recurring timer has
//!   no verdict before its first run, so that run is waited for (at most `quiet` away); a later busy run takes the verdict back.
//! - The rendering step (`requestAnimationFrame`) after a quiet frame, judged the same way. The step re-queues itself while
//!   callbacks wait. A call to `requestAnimationFrame` from outside a frame (a click, a timer) takes the verdict back.
//!
//! The skipped tasks stay queued and keep their due times. The loader waits for the next task of any kind, so a skipped timer
//! runs on time while the page waits for a blocking one, and a `resume` runs it when its time comes (the virtual clock moves only
//! while a blocking task is near). `PageResult::idle_timers` (the period in ms of each skipped timer) and `idle_frames` say what a
//! settled page left running, only with `PageLimits::report_idle`. Not detected: a timeout that arms a new closure each time (`setTimeout(() => tick(), 1000)`)
//! is a chain of one-shots and blocks while it is within the window. A timer beyond the window never blocks, as before.
//! Results and diagnostics name `scheme://host:port/path` only: no query, fragment, header, body or source.

use crate::browser_any::AnyBrowser;
use crate::eng::Eng;
use crate::eng_new::New;
use crate::browser::{Browser, BrowserLimits};
use crate::browser_fetch::{FetchLimits, metadata_site, potentially_trustworthy};
use crate::browser_loader::{Input, PageConfig, PageLimits, PageResult, SLICE, Scan, Stop, deadline_after};
use crate::browser_navigation::{Body, NavLimits, NavigationKind, WebStorage};
use bare_html::{encoding, tree};
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::downloads::{self, DownloadRequest, Grab};
use bare_net::http::{self as bnet, Client, Cookies, Ctx, Request, Response, Streamed};
use bare_net::parallel::Task;
use bare_url::Url;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct SessionLimits {
    /// Documents loaded in one run (the first one counts).
    pub max_documents: usize,
    /// Redirects of one navigation.
    pub max_redirects: usize,
    /// Bytes of one document body.
    pub max_document_bytes: usize,
    /// Wall time of the whole run.
    pub max_time: Duration,
    /// Tasks and rounds of all documents together.
    pub max_tasks: usize,
    pub max_rounds: usize,
}

impl Default for SessionLimits {
    fn default() -> Self {
        SessionLimits { max_documents: 8, max_redirects: 10, max_document_bytes: 64 << 20, max_time: Duration::from_secs(60), max_tasks: 200_000, max_rounds: 200_000 }
    }
}

pub struct SessionConfig {
    /// The first document (http or https). A fragment is kept for `location.hash`.
    pub url: String,
    /// Makes the client of the session, once. Every document download, script download and `fetch` of the session uses a fork of it, so
    /// they share its connections (`Client::fork`). A test passes a `Client::with_roots` factory.
    pub client: Box<dyn FnMut() -> Client>,
    /// The limits of each document. `max_time`, `max_tasks` and `max_rounds` are cut to what the session has left.
    pub page: PageLimits,
    pub fetch: FetchLimits,
    pub limits: SessionLimits,
    pub browser: BrowserLimits,
    /// The evaluator limits of each document. `new` raises the depth caps to their ceilings (2048 frames, 256 calls).
    pub eval: EvalLimits,
    pub heap: HeapLimits,
    /// Override the browser's default media-query viewport, in CSS pixels.
    pub viewport: Option<(f32, f32)>,
    /// What the session pretends to be, for each document that it loads (`emulation.rs`). `None`: the real browser.
    pub emulation: Option<Arc<crate::emulation::Emulation>>,
    /// Timers use the virtual clock (a test finishes at once).
    pub virtual_clock: bool,
    /// The storage to start from (a session that goes on). `None`: an empty one.
    pub storage: Option<WebStorage>,
    /// The window and the control interface: `resume(&[])` is one turn of an event loop, not a run to the settle. It waits for no
    /// reply (`fetch`, XHR and dynamic scripts start on workers and settle in a later turn when they are in), stops after a slice of
    /// work once the page has loaded, and a navigation that the page asks for downloads the next document on a worker while the old
    /// one stays. `run` and `navigate` also return at once: the document downloads on a worker, and the turns of `resume` load it.
    /// See `docs/internal/decisions.md` ("Input that does not wait").
    pub live: bool,
    /// The window: a failed load of a live session shows an error page. Else the session ends with `LoadFailed`, so a driver sees the failure.
    pub(crate) error_page: bool,
    /// Where downloads go (see `downloads.rs`). `None`: a response that the page cannot show is a failed load.
    pub downloads: Option<downloads::Downloads>,
}

impl SessionConfig {
    pub fn new(url: &str) -> SessionConfig {
        SessionConfig {
            url: url.to_string(),
            client: Box::new(Client::new),
            page: PageLimits::default(),
            fetch: FetchLimits::default(),
            limits: SessionLimits::default(),
            browser: BrowserLimits::default(),
            eval: EvalLimits::session(),
            heap: HeapLimits::default(),
            viewport: None,
            emulation: None,
            virtual_clock: bare_net::vclock::on(),
            storage: None,
            live: false,
            error_page: false,
            downloads: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionStop {
    /// The last document stopped for this reason: `Settled`, a page budget or `Fatal`. (`Navigate` never is the
    /// reason: the session acts on it.)
    Page(Stop),
    /// A navigation was asked for, and `max_documents` documents were loaded.
    DocumentLimit,
    TimeBudget,
    TaskBudget,
    RoundBudget,
    /// The document could not be loaded. A fixed label, never a URL query or a body.
    LoadFailed(String),
}

#[derive(Debug)]
pub struct SessionResult {
    pub stop: SessionStop,
    /// One result for each document that ran, in order, and its `scheme://host:port/path`.
    pub pages: Vec<PageResult>,
    pub urls: Vec<String>,
    pub tasks: usize,
    pub rounds: usize,
}

/// One document in the history of the session.
struct Hist {
    url: String,
    /// A form `POST` made it: it is never loaded again.
    post: bool,
    /// How far it was scrolled when it ended.
    scroll: (f32, f32),
}

/// How a load changes the history.
#[derive(Clone, Copy)]
enum How {
    Push,
    Replace,
    Reload,
    /// A traversal to this index.
    Move(usize),
}

/// A document to load.
struct Next {
    /// The URL of the page that asked for this load (`initiator`), or `None`: the user did (the address bar, a reload, history).
    from: Option<String>,
    url: String,
    body: Option<Body>,
    how: How,
}

/// The URL of the page that started a navigation, with no fragment. `load_document` takes its site for the `SameSite` rules and its origin for
/// `Sec-Fetch-Site`. A URL that does not parse counts as another site.
fn initiator(from: &str) -> Option<String> {
    Some(from.split('#').next().unwrap_or("").to_string())
}

pub struct Session {
    hist: Vec<Hist>,
    at: usize,
    cfg: SessionConfig,
    store: WebStorage,
    /// The last document. Dropped before the next one is requested.
    browser: Option<AnyBrowser>,
    /// What the session has used so far, shared by `run` and every `resume`.
    used: Used,
    /// The first client that `cfg.client` made. Each document and each `resume` gets a fork: they share the connections, as the
    /// sockets of a browser outlive a navigation.
    client: Option<Client>,
    /// Live: the next document, while a worker downloads it. The old document stays until it is in.
    loading: Option<(Next, Loading)>,
    /// When `start` asked for the next document.
    load_at: Instant,
    /// The HTTP status of the last document that a live session loaded (0: none yet).
    status: u16,
    isolation_requested: Option<EmbedderPolicy>,
    pub(crate) popup_opener: Option<crate::agent::PopupOpener>,
    /// Live: the next document after its download, while turns parse it. The old document stays until the parse is done.
    parsing: Option<Box<Parsing>>,
}

/// The embedder policy requested by a top-level response with a matching opener policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbedderPolicy {
    RequireCorp,
    Credentialless,
}

pub(crate) struct DocumentResponse {
    pub(crate) url: String,
    pub(crate) html: String,
    status: u16,
    isolation_requested: Option<EmbedderPolicy>,
    popup_allowed: bool,
}

/// The pilot excludes documents with an opener policy or a CSP sandbox.
fn allows_popup(response: &Response) -> bool {
    !response.headers.iter().any(|(name, value)| {
        name == "cross-origin-opener-policy"
            || (name == "content-security-policy" && value.split([';', ',']).any(|directive| {
                directive.split_ascii_whitespace().next().is_some_and(|name| name.eq_ignore_ascii_case("sandbox"))
            }))
    })
}

fn requests_isolation(response: &Response, url: &Url, frame: bool) -> Option<EmbedderPolicy> {
    if frame || !potentially_trustworthy(url) {
        return None;
    }
    let single = |name: &str| {
        let mut values = response.headers.iter().filter(|(key, _)| key == name);
        let (_, value) = values.next()?;
        values.next().is_none().then(|| value.trim_ascii())
    };
    if response.headers.iter().any(|(k, v)| k == "permissions-policy"
        && v.split(',').any(|part| part.trim().starts_with("cross-origin-isolated")
            && part.trim() != "cross-origin-isolated=(self)"))
    {
        return None;
    }
    // Accept the bare policy tokens. Report-only, duplicate and composite fields
    // do not qualify for the initial top-level isolation path.
    if single("cross-origin-opener-policy") != Some("same-origin") {
        return None;
    }
    match single("cross-origin-embedder-policy") {
        Some("require-corp") => Some(EmbedderPolicy::RequireCorp),
        Some("credentialless") => Some(EmbedderPolicy::Credentialless),
        _ => None,
    }
}

/// What a live load gives the page thread: one result, or a feed of text for a document that is still on its way.
enum Loading {
    Task(Task<Result<DocumentResponse, String>>),
    Feed(Arc<Feed>),
}

impl Loading {
    /// Can a turn do something with it now?
    fn ready(&self) -> bool {
        match self {
            Loading::Task(t) => t.done(),
            Loading::Feed(f) => f.waiting(),
        }
    }
}

/// A message from the worker that loads a document to the page thread.
enum Msg {
    /// The load ended with this result, with no feed of text: a redirect chain that failed, a text that is not HTML, a download, a body that
    /// has a coding that we cannot undo. The same value that `load_document` gives.
    Whole(Result<DocumentResponse, String>),
    /// The reply is HTML and its decoded body follows.
    Head(DocumentResponse),
    /// The next piece of the decoded text.
    Text(String),
    /// The body ended well.
    End,
    /// The body failed (the network, or the limit of `max_document_bytes`).
    Err(String),
}

/// The text of a document that a worker still downloads. The worker pushes, the page thread takes. The page polls the network every few
/// milliseconds already, so there is no wake-up: a queue behind a lock is enough. JS: an async iterator that the other side fills.
#[derive(Default)]
pub(crate) struct Feed {
    q: Mutex<VecDeque<Msg>>,
    /// A `Head` went out: the end of the load is `End` or `Err`, not `Whole`.
    streamed: AtomicBool,
}

impl Feed {
    fn push(&self, m: Msg) {
        self.streamed.fetch_or(matches!(m, Msg::Head(..)), Ordering::Relaxed);
        self.q.lock().unwrap_or_else(|e| e.into_inner()).push_back(m);
    }

    /// The worker is done: say how the load ended.
    fn finish(&self, res: Result<DocumentResponse, String>) {
        self.push(match (self.streamed.load(Ordering::Relaxed), res) {
            (false, res) => Msg::Whole(res),
            (true, Ok(_)) => Msg::End,
            (true, Err(why)) => Msg::Err(why),
        });
    }

    fn pop(&self) -> Option<Msg> {
        self.q.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }

    fn take_all(&self) -> VecDeque<Msg> {
        std::mem::take(&mut *self.q.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn waiting(&self) -> bool {
        !self.q.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }
}

/// Tells the page thread that a worker ended without a result (it panicked), so the page does not wait for ever.
struct Lost<'a>(&'a Feed, bool);

impl Drop for Lost<'_> {
    fn drop(&mut self) {
        if !self.1 {
            self.0.finish(Err("network error".into()));
        }
    }
}

/// Live: a document that turns parse in slices (`step`), as a browser does, while the rest of its body may still be on its way. No script runs
/// before the whole tree is built (the loader keeps its pre-parsed model), so the tree, the order of the scripts and the events are those of
/// `tree::parse`.
struct Parsing {
    next: Next,
    url: String,
    html: String,
    isolation_requested: Option<EmbedderPolicy>,
    popup_allowed: bool,
    /// Bytes of `html` given to the parser.
    at: usize,
    parser: tree::Parser,
    /// Starts the downloads of the scripts and sheets ahead of the parser.
    scan: Scan,
    /// Where the rest of the text comes from. `None`: `html` is the whole document.
    feed: Option<Arc<Feed>>,
    /// The body is over: `html` is all of it.
    ended: bool,
}

/// The text that one parse step feeds. A step costs well under a millisecond, so a turn ends close to the end of its slice.
const CHUNK: usize = 16 << 10;

impl Parsing {
    /// Take the pieces that came. An error is a body that failed, and the load fails.
    fn pull(&mut self) -> Result<(), String> {
        let Some(feed) = &self.feed else { return Ok(()) };
        for m in feed.take_all() {
            match m {
                Msg::Text(t) => self.html.push_str(&t),
                Msg::End => self.ended = true,
                Msg::Err(why) => return Err(why),
                Msg::Whole(_) | Msg::Head(..) => {}
            }
        }
        Ok(())
    }

    /// Can a step do something now: text that the parser has not read, a piece that came, or the end?
    fn ready(&self) -> bool {
        self.at < self.html.len() || self.ended || self.feed.as_ref().is_some_and(|f| f.waiting())
    }

    /// Take what came, scan ahead for half of the time that is left, then parse until `end`. `Ok(true)`: the parser has the whole text.
    fn step(&mut self, end: Instant) -> Result<bool, String> {
        self.pull()?;
        // `end` is on the page clock (`bare_net::vclock::instant`, the real clock when the benchmark clock is off): read the same clock.
        let now = bare_net::vclock::instant();
        self.scan.step(&self.html, now + end.saturating_duration_since(now) / 2, !self.ended);
        while self.at < self.html.len() {
            let mut cut = (self.at + CHUNK).min(self.html.len());
            while !self.html.is_char_boundary(cut) {
                cut += 1;
            }
            self.parser.feed(&self.html[self.at..cut]);
            self.at = cut;
            if bare_net::vclock::instant() >= end {
                break;
            }
        }
        Ok(self.ended && self.at == self.html.len())
    }
}

#[derive(Default)]
struct Used {
    documents: usize,
    /// When the newest document came in (`bare_net::vclock::instant`), for `Session::document_age`.
    doc_at: Option<Instant>,
    /// What asked for each document of the run, in order (`Session::loads`).
    loads: Vec<&'static str>,
    tasks: usize,
    rounds: usize,
    /// Time spent inside `run` and `resume`. Time between calls is not charged.
    time: Duration,
    /// Why the session cannot go on. Set by every stop but `Settled` and `NoTarget`.
    ended: Option<SessionStop>,
}

/// The document of a frame whose `src` is a `blob:` URL of its parent: the bytes and type of the Blob, as a 200 reply at `url`.
pub(crate) fn blob_document(url: &str, body: &[u8], ty: &str) -> Result<DocumentResponse, String> {
    let ct = Some(ty).filter(|t| !t.is_empty());
    let html = if is_html(ct) { encoding::decode(body, ct) } else { non_html_document(ct, url, body)? };
    Ok(DocumentResponse { url: url.to_string(), html, status: 200, isolation_requested: None, popup_allowed: false })
}

fn is_html(content_type: Option<&str>) -> bool {
    let m = content_type.unwrap_or("").split(';').next().unwrap_or("").trim();
    m.eq_ignore_ascii_case("text/html")
}

/// Does the browser show this type (lower case, no parameters) as text?
pub(crate) fn text_mime(mime: &str) -> bool {
    mime.starts_with("text/") || mime.ends_with("+json") || mime.ends_with("+xml") || matches!(mime, "application/json" | "application/xml" | "application/javascript" | "application/x-javascript")
}

/// The load that a worker did was a download: the file is saved, and the page stays. Not a failure.
const SAVED: &str = "the response was saved as a download";
const NOT_A_DOWNLOAD: &str = "the frame reply is not a download";

/// The document for a response that is not HTML, as Chrome shows it: text (plain, JSON, XML, CSS, JS) in a `<pre>`, an
/// image as a document with one `<img>`. Any other type is a download: no page. A response without a type is refused.
pub(crate) fn non_html_document(content_type: Option<&str>, url: &str, body: &[u8]) -> Result<String, String> {
    let Some(ct) = content_type else { return Err("the content type is not HTML".into()) };
    let mime = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let esc = |t: &str, quote: bool| {
        let mut o = String::with_capacity(t.len() + 16);
        for c in t.chars() {
            match c {
                '&' => o.push_str("&amp;"),
                '<' => o.push_str("&lt;"),
                '>' => o.push_str("&gt;"),
                '"' if quote => o.push_str("&quot;"),
                c => o.push(c),
            }
        }
        o
    };
    if mime.starts_with("image/") {
        return Ok(format!("<img src=\"{}\">", esc(url, true)));
    }
    if !text_mime(&mime) {
        return Err("the content is a download".into());
    }
    Ok(format!("<pre style=\"white-space:pre-wrap;word-wrap:break-word\">{}</pre>", esc(&encoding::decode(body, Some(ct)), false)))
}

/// What one request of a document load gave.
enum Hop {
    /// A download: the file goes to its own threads.
    Saved,
    /// A reply with its whole body.
    Whole(Arc<Response>),
    /// The reply of an HTML document, with its body still on the connection (the caller can stream it).
    Open(Response, bnet::Body),
}

/// The text of a failed load: `network error` and the kind of the cause (`dns`, `connect refused`, `read timeout`...). Not the error text:
/// it may name a host or a URL.
fn cause(e: &(dyn std::error::Error + 'static)) -> String {
    load_error_text(&bare_net::cause::describe(e))
}

/// `cause` on the described text. A rejected certificate says so, because the user must know why the page is refused.
pub(crate) fn load_error_text(d: &str) -> String {
    let kind = if d.contains("the certificate is revoked") {
        "the certificate is revoked"
    } else if d.starts_with("tls: certificate rejected") {
        "the certificate is not valid"
    } else {
        d.split(':').next().unwrap_or("io")
    };
    format!("network error: {kind}")
}

/// The document that the window shows for a failed load, in place of a blank page.
fn error_page(url: &str, why: &str) -> String {
    let esc = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!doctype html><title>This page did not load</title><body style=\"font:16px sans-serif;margin:3em\"><h1>This page did not load</h1><p>{}</p><p style=\"color:#555\">{}</p>",
        esc(why),
        esc(url)
    )
}

/// One request of a load that may be a download. A response that is one goes on to its own threads (`downloads::Start`); any other is read
/// whole, as `send_once` does. The client may take a reply bigger than `MAX_REPLY` (a download); a document is capped by `max` here.
/// `open`: an HTML reply that the caller can use as it is read comes back unread.
fn fetch_hop(client: &mut Client, req: &Request, max: usize, g: Option<&Grab>, open: bool) -> Result<Hop, String> {
    let mut big = client.fork();
    if g.is_some() {
        big.allow_big();
    }
    let Streamed { response, mut body, .. } = big.send_stream_once(req).map_err(|e| cause(&*e))?;
    let mut r = Arc::try_unwrap(response).map_err(|_| "network error".to_string())?;
    let (ct, cd) = (r.header("content-type"), r.header("content-disposition"));
    if let Some(g) = g.filter(|g| (200..300).contains(&r.status) && (g.force || downloads::is_download(ct, cd))) {
        let url = req.url.to_string();
        let name = downloads::file_name(cd, g.name.as_deref(), &url);
        let mime = downloads::mime_of(ct);
        let id = g.id.unwrap_or_else(|| g.dl.start_at(&url, g.initiated));
        let from = match req.cookies.ctx {
            Ctx::Navigation(f) => f.map(str::to_string),
            Ctx::Embedded => None,
        };
        body.unlimited();
        let Ok(url) = Url::parse(&url) else { return Err("the URL is not an http(s) URL".into()) };
        let get = req.method == bare_net::http::Method::Get;
        g.dl.begin(id, &name, &mime, downloads::Start { client: big, url, from, get, response: r, body });
        return Ok(Hop::Saved);
    }
    // A redirect has no body to read.
    if matches!(r.status, 301 | 302 | 303 | 307 | 308) {
        return Ok(Hop::Whole(Arc::new(r)));
    }
    if g.is_some_and(|g| g.only) {
        return Err(NOT_A_DOWNLOAD.into());
    }
    if open && is_html(r.header("content-type")) && !r.encoded() {
        return Ok(Hop::Open(r, body));
    }
    let mut bytes = Vec::new();
    (&mut body).take((max as u64).saturating_add(1)).read_to_end(&mut bytes).map_err(|e| cause(&e))?;
    if bytes.len() > max {
        return Err("network error".into());
    }
    r.body = bytes;
    Ok(Hop::Whole(Arc::new(r)))
}

/// Read the body of an HTML reply as it comes: decode each piece (`encoding::Decoder` gives the text that `decode` gives for the whole
/// body, wherever the pieces are cut) and give it to the page thread. The page thread parses and scans while the rest is on its way.
fn stream_body(mut body: bnet::Body, ct: Option<&str>, max: usize, feed: &Arc<Feed>) -> Result<(), String> {
    let mut decoder = encoding::Decoder::new(ct);
    let mut buf = vec![0u8; 64 << 10];
    let mut total = 0usize;
    loop {
        // The page left this document (a navigation, or the session ended): nobody reads the text, so stop reading the body.
        if Arc::strong_count(feed) == 1 {
            return Err("the document was left".into());
        }
        let n = body.read(&mut buf).map_err(|e| cause(&e))?;
        let text = if n == 0 { decoder.finish() } else { decoder.feed(&buf[..n]) };
        total += text.len();
        if total > max {
            return Err("the document is too big".into());
        }
        if !text.is_empty() {
            feed.push(Msg::Text(text));
        }
        if n == 0 {
            return Ok(());
        }
    }
}

/// May a redirect (or a navigation) go from `from` to `to`? http(s) only, and https never goes down to http.
pub(crate) fn redirect_allowed(from: &Url, to: &Url) -> bool {
    use bare_url::Scheme;
    !(from.scheme == Scheme::Https && to.scheme == Scheme::Http)
}

/// Download one document with the caps of `lim`. Gives the final URL (with the fragment) and the decoded text.
///
/// `keep_errors`: a status outside 200 to 299 still gives the document (a live page shows it), with that status as the last value.
// Each argument is a separate input of one load; a bundle struct would add a copy.
#[allow(clippy::too_many_arguments)]
pub(crate) fn load_document(client: &mut Client, url: &str, from: Option<&str>, body: Option<&Body>, lim: &SessionLimits, deadline: Instant, grab: Option<&Grab>, keep_errors: bool, feed: Option<&Arc<Feed>>, frame: bool) -> Result<DocumentResponse, String> {
    let max_url = NavLimits::default().max_url_bytes;
    if url.len() > max_url { return Err("the document URL is too big".into()); }
    // `about:blank` is an empty document of its own: no request, no cookie, no redirect.
    if crate::browser_doc_url::is_blank(url) {
        return Ok(DocumentResponse { url: url.to_string(), html: String::new(), status: 200, isolation_requested: None, popup_allowed: false });
    }
    // A `data:` document is its URL: no request, no cookie, no redirect.
    if crate::browser_doc_url::is_data(url) {
        return crate::browser_doc_url::data_document(url);
    }
    // A `file:` document is read from the file root, never by the client. Only the address bar and a `file:` page start one: a frame or a page of
    // another scheme never does (the table of section 7 also refuses them before this call).
    if crate::browser_doc_file::is_file(url) {
        if frame || from.is_some_and(|f| !crate::browser_doc_file::is_file(f)) {
            return Err("a file: page can be opened only from the address bar or from another file: page".into());
        }
        return crate::browser_doc_file::document(url, lim.max_document_bytes);
    }
    let (bare, fragment) = match url.split_once('#') {
        Some((b, f)) => (b, Some(f.to_string())),
        None => (url, None),
    };
    let mut cur = Url::parse(bare).map_err(|_| crate::browser_doc_url::NOT_SUPPORTED.to_string())?;
    // A new document starts a new page: its request counts its wait from here, not from the start of an earlier page (#388).
    bare_net::trace::page_start();
    let mut fragment = fragment;
    let mut body = body;
    // Cookies: a navigation that a page of another site started sends `Lax` cookies on a GET, and a chain that leaves that site stays cross-site.
    // `from` is the URL of the page that started the load. The cookie rules want its site; `""` is a chain that left the site.
    let page = from.and_then(|f| Url::parse(f).ok());
    let from_site = from.map(|_| page.as_ref().map_or_else(String::new, bare_net::cookie::site_of));
    let mut from = from_site.as_deref();
    // Fetch Metadata of a navigation: `none` for a load that no page started (`from` is `None`), else the relation to the page that started it
    // (a page that did not parse: another site). A redirect keeps the least trusted relation.
    let mut site = match (from, &page) {
        (None, _) => "none",
        (Some(_), Some(_)) => "same-origin",
        (Some(_), None) => "cross-site",
    };
    let own = Url::parse(bare).ok();
    let doc = page.as_ref().or(own.as_ref());
    for hop in 0..=lim.max_redirects {
        if Instant::now() >= deadline {
            return Err("the time limit passed".into());
        }
        // A frame load is an embedded request of the top page's site (`browser_child.rs`); a top-level load is a navigation.
        let cookies = Cookies { on: true, ctx: if frame { Ctx::Embedded } else { Ctx::Navigation(from) } };
        let accept = ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8");
        if let Some(doc) = doc {
            site = metadata_site(doc, &cur, site);
        }
        // Chrome sends `Upgrade-Insecure-Requests` on every navigation, the Fetch Metadata only to a trustworthy target, and `Sec-Fetch-User` for a
        // navigation that the user started.
        let t = [("Upgrade-Insecure-Requests", "1"), ("Sec-Fetch-Dest", if frame { "iframe" } else { "document" }), ("Sec-Fetch-Mode", "navigate"), ("Sec-Fetch-Site", site), ("Sec-Fetch-User", "?1")];
        let n = if !potentially_trustworthy(&cur) { 1 } else if site == "none" { 5 } else { 4 };
        // A form POST sends `Origin` (`null` from a page with no http(s) origin) and, like a frame, `Referer`. A link or a GET form sends neither.
        let referer = page.as_ref().filter(|_| frame || body.is_some()).and_then(|p| crate::resources::referrer(p, &cur));
        let origin = (body.is_some() && from.is_some()).then(|| page.as_ref().map_or_else(|| "null".to_string(), crate::browser_fetch::origin));
        let mut headers = vec![accept];
        headers.extend(body.map(|b| ("Content-Type", b.content_type.as_str())));
        headers.extend(referer.as_deref().map(|r| ("Referer", r)));
        headers.extend(origin.as_deref().map(|o| ("Origin", o)));
        headers.extend(&t[..n]);
        let req = match body {
            Some(b) => Request { cookies, ..Request::post(&cur, &headers, &b.bytes) },
            None => Request { cookies, headers: &headers, ..Request::get(&cur) },
        };
        let resp = match (grab, feed) {
            (None, None) => bare_net::trace::blocked(|| client.send_once(&req, lim.max_document_bytes)).map_err(|_| "network error".to_string())?,
            _ => match bare_net::trace::blocked(|| fetch_hop(client, &req, lim.max_document_bytes, grab, feed.is_some()))? {
                Hop::Whole(r) => r,
                Hop::Saved => return Err(SAVED.into()),
                Hop::Open(r, body) => {
                    if !(200..300).contains(&r.status) && !keep_errors {
                        return Err(format!("status {}", r.status));
                    }
                    let mut final_url = cur.to_string();
                    if let Some(f) = fragment {
                        final_url.push('#');
                        final_url.push_str(&f);
                    }
                    let feed = feed.expect("fetch_hop opens a reply only for a feed");
                    // From here the result goes through the feed: the head now, the text as it comes, the end (or the failure) when `load_document`
                    // returns. The page thread parses while the body is on its way.
                    let isolation_requested = requests_isolation(&r, &cur, frame);
                    let popup_allowed = allows_popup(&r);
                    feed.push(Msg::Head(DocumentResponse { url: final_url.clone(), html: String::new(), status: r.status, isolation_requested, popup_allowed }));
                    stream_body(body, r.header("content-type"), lim.max_document_bytes, feed)?;
                    return Ok(DocumentResponse { url: final_url, html: String::new(), status: r.status, isolation_requested, popup_allowed });
                }
            },
        };
        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            if body.is_some() && matches!(resp.status, 307 | 308) {
                return Err("a redirect would send the form body again".into());
            }
            body = None;
            let Some(loc) = resp.header("location") else { return Err("redirect without a location".into()) };
            if hop == lim.max_redirects {
                return Err("too many redirects".into());
            }
            let next = cur.join(loc).map_err(|_| "a redirect leads to a bad URL".to_string())?;
            if !redirect_allowed(&cur, &next) {
                return Err("a redirect leads from https to http".into());
            }
            if from.is_some_and(|f| !f.is_empty() && !bare_net::cookie::same_site(f, &next)) {
                from = Some("");
            }
            if let Some((_, f)) = loc.split_once('#') {
                fragment = Some(f.to_string());
            }
            if next.to_string().len().saturating_add(fragment.as_ref().map_or(0, |f| f.len() + 1)) > max_url {
                return Err("the document URL is too big".into());
            }
            cur = next;
            continue;
        }
        if !(200..300).contains(&resp.status) && !keep_errors {
            return Err(format!("status {}", resp.status));
        }
        if frame && client.has_embedder_policy()
            && resp.single_header("cross-origin-embedder-policy") != Some("require-corp")
        {
            return Err("the embedded document lacks a compatible cross-origin embedder policy".into());
        }
        let ct = resp.header("content-type");
        let html = is_html(ct);
        if resp.encoded() {
            return Err(if html || ct.is_some() { "the content encoding is not supported" } else { "the content type is not HTML" }.into());
        }
        let text = if html { encoding::decode(&resp.body, ct) } else { non_html_document(ct, &cur.to_string(), &resp.body)? };
        if text.len() > lim.max_document_bytes {
            return Err("the document is too big".into());
        }
        let mut final_url = cur.to_string();
        if let Some(f) = fragment {
            final_url.push('#');
            final_url.push_str(&f);
        }
        return Ok(DocumentResponse { url: final_url, html: text, status: resp.status, isolation_requested: requests_isolation(&resp, &cur, frame), popup_allowed: allows_popup(&resp) });
    }
    Err("too many redirects".into())
}

impl Session {
    /// See `SessionConfig::error_page`.
    pub(crate) fn show_load_errors(&mut self) {
        self.cfg.error_page = true;
    }

    pub fn new(mut cfg: SessionConfig) -> Session {
        let store = cfg.storage.take().unwrap_or_default();
        Session { cfg, store, browser: None, used: Used::default(), hist: Vec::new(), at: 0, client: None, loading: None, load_at: Instant::now(), parsing: None, status: 0, isolation_requested: None, popup_opener: None }
    }

    /// Change what the session pretends to be, now and for the documents that it loads later (`None`: nothing). The live document
    /// gets `Browser::set_emulation`. Gives the number of `change` events that fired.
    pub fn set_emulation(&mut self, e: Option<crate::emulation::Emulation>) -> Result<usize, String> {
        self.cfg.emulation = e.map(Arc::new);
        let emu = self.cfg.emulation.as_deref();
        if let Some(c) = &mut self.client {
            c.set_identity(crate::browser_web::wire_identity(emu));
        }
        match &mut self.browser {
            Some(b) => b.set_emulation(emu).map_err(|e| format!("{e:?}")),
            None => Ok(0),
        }
    }

    /// The viewport is `w` by `h` CSS pixels now: for the live document, and for each document that loads later.
    pub fn set_viewport(&mut self, w: f32, h: f32) -> Result<(), String> {
        self.cfg.viewport = Some((w, h));
        match &mut self.browser {
            Some(b) => b.set_viewport(w, h).map(drop).map_err(|e| format!("{e:?}")),
            None => Ok(()),
        }
    }

    /// The window has `scale` device pixels for each CSS pixel now, and had `old`: `devicePixelRatio` and the `resolution` media feature give
    /// it. An emulation that set another device scale keeps its own.
    pub fn set_window_scale(&mut self, scale: f32, old: f32) -> Result<usize, String> {
        let mut e = self.cfg.emulation.as_deref().cloned().unwrap_or_default();
        if e.device_scale_factor.is_some_and(|d| d != old) {
            return Ok(0);
        }
        e.device_scale_factor = (scale != 1.0).then_some(scale);
        self.set_emulation(Some(e).filter(|e| *e != crate::emulation::Emulation::default()))
    }

    /// A client that shares the connections of the session.
    pub(crate) fn fork(&mut self) -> Client {
        let (make, store, emu) = (&mut self.cfg.client, &self.store, self.cfg.emulation.as_deref());
        // The client uses the jar of the storage, so `document.cookie` and the network see the same cookies, and a new session of the same
        // storage keeps them (`Page::open_with`). A session with a new storage starts with no cookie.
        let mut c = self.client.get_or_insert_with(|| {
            let mut c = make();
            c.set_identity(crate::browser_web::wire_identity(emu));
            c.use_jar(store.jar());
            c
        }).fork();
        c.set_site(self.browser.as_ref().and_then(|b| b.document_url()).and_then(|u| crate::browser_doc_url::doc_url(&u).ok()).map(|u| bare_net::cookie::site_of(&u)));
        c
    }

    pub(crate) fn resource_client(&mut self) -> Client {
        let mut client = self.fork();
        if self.isolation_requested == Some(EmbedderPolicy::RequireCorp)
            && let Some(url) = self.browser.as_ref().and_then(|b| b.document_url())
                .and_then(|url| Url::parse(url.split('#').next().unwrap_or("")).ok())
        {
            client.require_corp(url);
        }
        client
    }

    /// The storage of the session: it lives through every document.
    pub fn storage(&self) -> WebStorage {
        self.store.clone()
    }

    /// How many documents the session has loaded so far. A node of an older one means nothing in the newest.
    pub fn documents(&self) -> usize {
        self.used.documents
    }

    /// How long ago the newest document came in. `None`: no document yet.
    pub fn document_age(&self) -> Option<Duration> {
        self.used.doc_at.map(bare_net::vclock::since)
    }

    /// What asked for each document of the run, in order: `["address bar or first load", "reload (location.reload, or a reload by the user)"]`.
    pub fn loads(&self) -> &[&'static str] {
        &self.used.loads
    }

    /// Is there a document at `delta` from this one in the history, that loads again?
    pub(crate) fn has_document(&self, delta: isize) -> bool {
        self.at.checked_add_signed(delta).and_then(|i| self.hist.get(i)).is_some_and(|h| !h.post)
    }

    /// The last document, while its `Browser` is alive (after `run`).
    pub fn browser(&mut self) -> Option<&mut AnyBrowser> {
        self.browser.as_mut()
    }

    /// Load the first document and every document that a navigation asks for, within the limits. It never panics on
    /// page input. Call it on a thread with a big stack (8 MiB release, 64 MiB debug): the VM recurses. A second call
    /// starts a new run with new budgets.
    pub fn run(&mut self) -> SessionResult {
        self.used = Used::default();
        self.loading = None;
        self.parsing = None;
        let first = self.cfg.url.clone();
        self.hist.clear();
        self.at = 0;
        let next = Next { from: None, url: first, body: None, how: How::Push };
        if self.cfg.live {
            return self.start(next);
        }
        self.drive(Some(next), &[])
    }

    /// Live: download `next` on a worker and return at once. The turns of `resume` parse the document and run it, as after a link.
    fn start(&mut self, next: Next) -> SessionResult {
        let (url, body, from, lim) = (next.url.clone(), next.body.clone(), next.from.clone(), self.cfg.limits.clone());
        let deadline = deadline_after(lim.max_time.saturating_sub(self.used.time));
        let grab = self.cfg.downloads.clone().map(|dl| Grab { initiated: Instant::now(), dl, force: false, name: None, id: None, only: false });
        // A live session on the real clock takes the body of an HTML document in pieces (`Feed`). On the benchmark clock a document is one task with a
        // due time, so a run does the same work each time (see `vclock.rs`): there the text is never cut by the race of two threads.
        let feed = (self.cfg.live && !bare_net::vclock::on()).then(|| Arc::new(Feed::default()));
        self.load_at = Instant::now();
        // A service worker answers: its document is ready at once.
        if let Some(res) = self.sw_document(&url, body.as_ref()) {
            let task = self.fork().spawn(move |_| res);
            self.loading = Some((next, Loading::Task(task)));
            return SessionResult { stop: SessionStop::Page(Stop::Settled), pages: Vec::new(), urls: Vec::new(), tasks: 0, rounds: 0 };
        }
        let worker = feed.clone();
        let task = self.fork().spawn(move |c| {
            let mut lost = worker.as_deref().map(|f| Lost(f, false));
            let res = load_document(c, &url, from.as_deref(), body.as_ref(), &lim, deadline, grab.as_ref(), true, worker.as_ref(), false);
            if let (Some(lost), Some(f)) = (&mut lost, &worker) {
                lost.1 = true;
                f.finish(res);
                return Err(String::new());
            }
            res
        });
        self.loading = Some((next, feed.map_or(Loading::Task(task), Loading::Feed)));
        SessionResult { stop: SessionStop::Page(Stop::Settled), pages: Vec::new(), urls: Vec::new(), tasks: 0, rounds: 0 }
    }

    /// Go on with the settled document of the last `run` or `resume`: take `steps` through `Browser::click`, `type_text`
    /// and `submit` (one task each), then run the same network, microtask, timer and navigation pumps. The realm is not
    /// reloaded; a navigation that a listener asks for makes a fresh realm as in `run`. The documents, tasks, rounds and
    /// time that `run` and earlier resumes used stay used. After any stop but `Settled` (and `Page(NoTarget)`, which
    /// leaves the page intact) the session is ended: a call gives the same stop and runs nothing. The result covers this
    /// call only. Same stack rule as `run`.
    pub fn resume(&mut self, steps: &[Input]) -> SessionResult {
        let mut out = SessionResult { stop: SessionStop::Page(Stop::Settled), pages: Vec::new(), urls: Vec::new(), tasks: 0, rounds: 0 };
        if let Some(stop) = &self.used.ended {
            out.stop = stop.clone();
        } else if self.browser.is_none() && self.loading.is_none() && self.parsing.is_none() {
            out.stop = SessionStop::LoadFailed("there is no document to resume".into());
        } else {
            return self.drive(None, steps);
        }
        out
    }

    /// Load `url` as a user does from the address bar (a new history entry), or load the current document again (`None`: reload,
    /// at the URL that `pushState` left). The old document ends first. This also works after a stop that ended the session, because a
    /// new document is a new realm; the session budgets stay spent. Same stack rule as `run`. Live: the old document ends, the next
    /// one downloads on a worker and the call returns at once (`start`); until it is in, the session has no document.
    pub fn navigate(&mut self, url: Option<&str>) -> SessionResult {
        self.popup_opener = None;
        let current = self.browser.as_ref().and_then(|b| b.document_url());
        if let (Some(h), Some(u)) = (self.hist.get_mut(self.at), &current) {
            h.url = u.clone();
            h.scroll = self.browser.as_ref().map_or((0.0, 0.0), |b| (b.scroll().x, b.scroll().y));
        }
        let next = match url {
            Some(u) => Some(Next { from: None, url: u.to_string(), body: None, how: How::Push }),
            None => self.hist.get(self.at).map(|h| Next { from: None, url: h.url.clone(), body: None, how: How::Reload }),
        };
        let Some(next) = next else {
            return SessionResult { stop: SessionStop::LoadFailed("there is no document to reload".into()), pages: Vec::new(), urls: Vec::new(), tasks: 0, rounds: 0 };
        };
        self.used.ended = None;
        self.loading = None;
        self.parsing = None;
        if self.cfg.live {
            // The old document ends now, so a heap is never held twice.
            self.keep_codes(&next.url);
            self.browser = None;
            self.isolation_requested = None;
            return self.start(next);
        }
        self.drive(Some(next), &[])
    }

    /// Start the downloads that the page asked for with a `download` link. A `blob:` or `data:` URL is saved now; any other URL
    /// downloads on a worker, which the list of `Downloads` shows as running.
    fn start_downloads(&mut self) {
        let Some(dl) = self.cfg.downloads.clone() else { return };
        let Some(b) = self.browser.as_mut() else { return };
        let mut asked = Vec::new();
        while let Some(r) = b.take_download_request() {
            asked.push(r);
        }
        for DownloadRequest { url, name, from, data, only } in asked {
            if only {
                let (lim, from) = (self.cfg.limits.clone(), initiator(&from));
                let deadline = deadline_after(lim.max_time.saturating_sub(self.used.time));
                let grab = Grab { initiated: Instant::now(), dl: dl.clone(), force: false, name: None, id: None, only: true };
                self.fork().spawn(move |c| {
                    let _ = load_document(c, &url, from.as_deref(), None, &lim, deadline, Some(&grab), false, None, false);
                });
                continue;
            }
            let id = dl.start(&url);
            if let Some((bytes, mime)) = data {
                let file = downloads::file_name(None, name.as_deref(), if url.starts_with("data:") { "" } else { &url });
                dl.save(id, &file, &downloads::mime_of(Some(&mime)), &bytes[..]);
                continue;
            }
            let (lim, from) = (self.cfg.limits.clone(), initiator(&from));
            let deadline = deadline_after(lim.max_time.saturating_sub(self.used.time));
            let grab = Grab { initiated: Instant::now(), dl: dl.clone(), force: true, name, id: Some(id), only: false };
            self.fork().spawn(move |c| {
                if let Err(why) = load_document(c, &url, from.as_deref(), None, &lim, deadline, Some(&grab), false, None, false) && why != SAVED {
                    grab.dl.fail(id, why);
                }
            });
        }
    }

    /// The document ends for the page at `url`. Pages of one site load the same scripts: keep their compiled code for it.
    pub(crate) fn keep_codes(&self, url: &str) {
        let Some(AnyBrowser::New(b)) = &self.browser else { return };
        let Some((from, to)) = b.document_url().and_then(|u| Url::parse(&u).ok()).zip(Url::parse(url).ok()) else { return };
        if bare_net::cookie::same_site(&bare_net::cookie::site_of(&from), &to) {
            crate::eng::Ops::keep_codes(&b.it);
        }
    }

    /// End the document now, and forget the next one that is on its way. Its realm is dropped; the history and the storage stay.
    pub fn end_document(&mut self) {
        self.browser = None;
        self.isolation_requested = None;
        self.loading = None;
        self.parsing = None;
    }

    /// Live: is a next document on its way (`Some(false)`), or in (`Some(true)`: the next `resume` parses a slice of it or shows it)?
    pub fn loading(&self) -> Option<bool> {
        if let Some(p) = &self.parsing {
            return Some(p.ready());
        }
        self.loading.as_ref().map(|l| l.1.ready())
    }

    /// Live: the next document while it is on its way or parsed: its URL, its method, how long ago it was asked for, and whether its
    /// reply is in.
    pub fn document_waiting(&self) -> Option<(&str, &'static str, Duration, bool)> {
        let (next, url, done) = match (&self.parsing, &self.loading) {
            (Some(p), _) => (&p.next, p.url.as_str(), true),
            (None, Some((n, _))) => (n, n.url.as_str(), false),
            (None, None) => return None,
        };
        Some((url, if next.body.is_some() { "POST" } else { "GET" }, self.load_at.elapsed(), done))
    }

    /// The HTTP status of the last document that a live session loaded (0: none yet).
    pub fn status(&self) -> u16 {
        self.status
    }

    /// Whether the committed top-level document requested cross-origin isolation.
    /// This records response policy. The browser's resource enforcement determines capability.
    pub fn isolation_requested(&self) -> Option<EmbedderPolicy> {
        self.isolation_requested
    }

    /// Why the session cannot go on (`run` and `resume` give this stop and run nothing), or `None`.
    pub fn ended(&self) -> Option<&SessionStop> {
        self.used.ended.as_ref()
    }

    /// A navigation to `url` that a service worker with a `fetch` listener controls: the worker answers it. `None`: the navigation goes
    /// to the network. One length check when the session has no registration.
    fn sw_document(&mut self, url: &str, body: Option<&Body>) -> Option<Result<DocumentResponse, String>> {
        let ver = {
            let hub = self.store.sw_hub();
            let h = hub.borrow();
            if !h.has_regs() {
                return None;
            }
            h.nav_ver(url.split('#').next().unwrap_or(""))?
        };
        self.sw_navigate(ver, url, body)
    }

    /// The worker runs in a blank page of the target URL (the new document does not exist yet). That page ends after the reply.
    #[cold]
    fn sw_navigate(&mut self, ver: u64, url: &str, body: Option<&Body>) -> Option<Result<DocumentResponse, String>> {
        use crate::sw_hub::{FetchReply, FetchReq};
        let bare = url.split('#').next().unwrap_or("").to_string();
        let mut b = Browser::<New>::make(tree::parse(""), self.cfg.browser, self.cfg.eval, self.cfg.heap).ok()?.with_session_wall_clock(self.cfg.virtual_clock);
        if self.cfg.virtual_clock {
            b.use_virtual_clock();
        }
        b.attach_storage(self.store.clone());
        b.set_document_url(&bare).ok()?;
        crate::browser_sw::become_host(&b.dom);
        b.set_child_env(crate::browser_child::KidEnv { eval: self.cfg.eval, heap: self.cfg.heap, session: self.cfg.limits.clone(), downloads: None });
        let mut headers = String::from("accept:text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8\nupgrade-insecure-requests:1");
        if let Some(b) = body {
            headers.push_str("\ncontent-type:");
            headers.push_str(&b.content_type);
        }
        let method = if body.is_some() { "POST" } else { "GET" };
        let req = FetchReq { id: 0, url: bare.clone(), method: method.into(), headers, body: body.map(|b| b.bytes.clone()), mode: "navigate".into(), credentials: "include".into(), redirect: "manual".into() };
        let hub = self.store.sw_hub();
        let fid = hub.borrow_mut().fetch(ver, 0, req);
        let (client, fetch) = (self.fork(), (self.fork(), self.cfg.fetch));
        let r = b.run_page(PageConfig { url: bare.clone(), client, limits: self.cfg.page.clone(), fetch: Some(fetch) });
        self.used.tasks += r.tasks;
        self.used.rounds += r.rounds;
        let reply = hub.borrow_mut().take_nav(fid);
        drop(b);
        match reply {
            FetchReply::Fallback => None,
            FetchReply::Error => Some(Err("network error".into())),
            FetchReply::Resp { status, headers, body, url: got, .. } => {
                let ct = headers.split('\n').filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("content-type")).map(|(_, v)| v.to_string());
                let at = if got.is_empty() { url.to_string() } else { got };
                let html = if is_html(ct.as_deref()) { Ok(encoding::decode(&body, ct.as_deref())) } else { non_html_document(ct.as_deref(), &at, &body) };
                Some(html.map(|html| DocumentResponse { url: at, html, status, isolation_requested: None, popup_allowed: false }))
            }
        }
    }

    fn drive(&mut self, next: Option<Next>, steps: &[Input]) -> SessionResult {
        let start = Instant::now();
        let before = self.used.time;
        let mut out = SessionResult { stop: SessionStop::Page(Stop::Settled), pages: Vec::new(), urls: Vec::new(), tasks: 0, rounds: 0 };
        out.stop = self.drive_loop(next, steps, &mut out);
        self.used.time = before + start.elapsed();
        if !matches!(out.stop, SessionStop::Page(Stop::Settled | Stop::NoTarget(_))) {
            self.used.ended = Some(out.stop.clone());
        }
        out
    }

    /// Start a document on the browser `b` of the engine that the session runs: set it up and run the page to its first stop.
    #[allow(clippy::too_many_arguments)]
    fn load<E: Eng>(&mut self, mut b: Browser<E>, wrap: fn(Browser<E>) -> AnyBrowser, url: String, scroll: (f32, f32), base: &mut Client, page: &PageLimits, lim: &SessionLimits, scan: &mut Option<Scan>) -> Result<(AnyBrowser, PageResult), SessionStop> {
        bare_net::trace::mark(|| "realm made (parse + new)".into(), 0);
        if let Some((w, h)) = self.cfg.viewport
            && b.set_viewport(w, h).is_err() {
            return Err(SessionStop::LoadFailed("the viewport is invalid".into()));
        }
        // Also `None`: this thread may have served an emulated session before.
        if b.set_emulation(self.cfg.emulation.as_deref()).is_err() {
            return Err(SessionStop::LoadFailed("the emulation could not be set".into()));
        }
        if self.cfg.virtual_clock {
            b.use_virtual_clock();
        }
        b.attach_storage(self.store.clone());
        if b.set_document_url(&url).is_err() {
            return Err(SessionStop::LoadFailed("the document URL could not be configured".into()));
        }
        b.cross_document_history(true);
        // A registration with an active worker that matches the URL controls the new document.
        crate::browser_sw::navigated(&b.dom);
        if self.cfg.downloads.is_some() {
            b.enable_downloads();
        }
        b.start_refresh();
        b.set_child_env(crate::browser_child::KidEnv { eval: self.cfg.eval, heap: self.cfg.heap, session: lim.clone(), downloads: self.cfg.downloads.clone() });
        if scroll != (0.0, 0.0) {
            b.set_scroll(bare_paint::Scroll { x: scroll.0, y: scroll.1, ..Default::default() });
        }
        self.used.documents += 1;
        self.used.doc_at = Some(bare_net::vclock::instant());
        // The document, its scripts and its `fetch` calls share the connections and the TLS roots of one client.
        let client = base.fork();
        let fetch = (base.fork(), self.cfg.fetch);
        if self.cfg.live {
            b.dom.fetch.live.set(true);
            b.dom.scripts.split.set(true);
            if let Some(s) = scan.take() {
                b.adopt_scan(s);
            }
        }
        // Live: the document runs its scripts across turns and takes input between them.
        let r = b.run_page(PageConfig { url, client, limits: page.clone(), fetch: Some(fetch) });
        Ok((wrap(b), r))
    }

    fn drive_loop(&mut self, mut next: Option<Next>, mut steps: &[Input], out: &mut SessionResult) -> SessionStop {
        let lim = self.cfg.limits.clone();
        let deadline = deadline_after(lim.max_time.saturating_sub(self.used.time));
        // Live: the document that a worker downloaded, parsed in slices. Until it is parsed, the old document does not run (its navigation
        // stops each run).
        let (mut fetched, mut scan) = (None, None);
        if next.is_none() && self.parsing.is_none() && self.loading.is_some() {
            if self.loading.as_ref().is_some_and(|l| !l.1.ready()) {
                return SessionStop::Page(Stop::Settled);
            }
            let (n, loading) = self.loading.take().expect("checked");
            // The first thing a load gives: a whole result, or the head of a document whose text follows.
            let (got, feed) = match loading {
                Loading::Task(task) => (task.wait().unwrap_or_else(|| Err("network error".into())), None),
                Loading::Feed(feed) => match feed.pop() {
                    Some(Msg::Whole(res)) => (res, None),
                    Some(Msg::Head(response)) => (Ok(response), Some(feed)),
                    Some(Msg::Err(why)) => (Err(why), None),
                    _ => (Err("network error".into()), None),
                },
            };
            match got {
                Ok(DocumentResponse { url, html, status, isolation_requested, popup_allowed }) => {
                    self.status = status;
                    let scan = crate::browser_doc_url::doc_url(&url).map(|page| {
                        let mut c = self.fork();
                        c.set_site(Some(bare_net::cookie::site_of(&page)));
                        if isolation_requested == Some(EmbedderPolicy::RequireCorp) {
                            c.require_corp(Url::parse(url.split('#').next().unwrap_or("")).expect("parsed document URL"));
                        }
                        Scan::new(c, page, self.cfg.page.resources.clone(), deadline)
                    });
                    let Ok(scan) = scan else { return SessionStop::LoadFailed("the URL is not an http(s) URL".into()) };
                    let ended = feed.is_none();
                    self.parsing = Some(Box::new(Parsing { next: n, url, html, isolation_requested, popup_allowed, at: 0, parser: tree::Parser::new(), scan, feed, ended }));
                }
                // A download: the file is saved, and the document on screen stays.
                Err(why) if why == SAVED => {
                    self.popup_opener = None;
                    // The page asked for this load: take its request, or the page stops on it again.
                    if let Some(b) = self.browser.as_mut() {
                        b.take_navigation_request();
                    }
                    return SessionStop::Page(Stop::Settled);
                }
                // The window shows why, as an error page at the failed URL. It has no script.
                Err(why) if self.cfg.error_page && !why.is_empty() => {
                    fetched = Some(Ok((n.url.clone(), tree::parse(&error_page(&n.url, &why)), None, false)));
                    next = Some(n);
                }
                Err(why) => {
                    fetched = Some(Err(why));
                    next = Some(n);
                }
            }
        }
        if next.is_none() && self.parsing.is_some() {
            match self.parsing.as_mut().expect("checked").step(bare_net::vclock::instant() + SLICE) {
                Ok(false) => return SessionStop::Page(Stop::Settled),
                Ok(true) => {
                    let p = *self.parsing.take().expect("checked");
                    bare_net::trace::mark(|| "document parsed in slices".into(), 0);
                    fetched = Some(Ok((p.url, p.parser.finish(), p.isolation_requested, p.popup_allowed)));
                    scan = Some(p.scan);
                    next = Some(p.next);
                }
                // The body failed on its way: the load fails, as it does when the body is read whole.
                Err(why) => {
                    let p = *self.parsing.take().expect("checked");
                    fetched = Some(Err(why));
                    next = Some(p.next);
                }
            }
        }
        loop {
            if next.is_some() && self.used.documents >= lim.max_documents {
                return SessionStop::DocumentLimit;
            }
            if self.used.time >= lim.max_time || Instant::now() >= deadline {
                return SessionStop::TimeBudget;
            }
            if self.used.tasks >= lim.max_tasks {
                return SessionStop::TaskBudget;
            }
            if self.used.rounds >= lim.max_rounds {
                return SessionStop::RoundBudget;
            }
            let mut page = self.cfg.page.clone();
            page.max_time = page.max_time.min(deadline.saturating_duration_since(Instant::now()));
            page.max_tasks = page.max_tasks.min(lim.max_tasks - self.used.tasks);
            page.max_rounds = page.max_rounds.min(lim.max_rounds - self.used.rounds);
            let (b, r) = match next.take() {
                None => {
                    // The settled document goes on: same realm, no load.
                    let client = self.resource_client();
                    let mut b = self.browser.take().expect("resume checked the browser");
                    let r = b.resume_page(client, page, steps);
                    (b, r)
                }
                Some(Next { from, url, body, how }) => {
                    // The old document ends here: its realm, timers and callbacks are gone before the next load starts.
                    self.keep_codes(&url);
                    self.browser = None;
                    self.isolation_requested = None;
                    let mut base = self.fork();
                    let doc = match fetched.take() {
                        Some(d) => d,
                        None => match self.sw_document(&url, body.as_ref()) {
                            Some(r) => r,
                            None => load_document(&mut base, &url, from.as_deref(), body.as_ref(), &lim, deadline, None, false, None, false),
                        }
                        .map(|doc| (doc.url, tree::parse(&doc.html), doc.isolation_requested, doc.popup_allowed)),
                    };
                    let (url, dom, isolation_requested, popup_allowed) = match doc {
                        Ok(d) => d,
                        Err(why) => return SessionStop::LoadFailed(why),
                    };
                    bare_net::trace::mark(|| "document loaded".into(), 0);
                    self.used.loads.push(match (how, from.is_some(), body.is_some()) {
                        (How::Push, false, _) => "address bar or first load",
                        (How::Push, true, false) => "page navigation (location, link, meta refresh)",
                        (How::Push, true, true) => "page form post",
                        (How::Replace, ..) => "page replace (location.replace)",
                        (How::Reload, ..) => "reload (location.reload, or a reload by the user)",
                        (How::Move(_), ..) => "history traversal",
                    });
                    let scroll = match how {
                        How::Push => {
                            self.hist.truncate(if self.hist.is_empty() { 0 } else { self.at + 1 });
                            self.hist.push(Hist { url: url.clone(), post: body.is_some(), scroll: (0.0, 0.0) });
                            self.at = self.hist.len() - 1;
                            (0.0, 0.0)
                        }
                        How::Replace => {
                            self.hist[self.at] = Hist { url: url.clone(), post: body.is_some(), scroll: (0.0, 0.0) };
                            (0.0, 0.0)
                        }
                        How::Reload => self.hist[self.at].scroll,
                        How::Move(i) => {
                            self.at = i;
                            self.hist[i].url = url.clone();
                            self.hist[i].scroll
                        }
                    };
                    let (bl, ev, hp) = (self.cfg.browser, self.cfg.eval, self.cfg.heap);
                    let started = match Browser::<New>::make(dom, bl, ev, hp) {
                        Ok(mut b) => {
                            b.dom.popup.allowed.set(popup_allowed);
                            // The page of a session loads faces: a script can ask for one before the first tick of the loader.
                            b.font_link().attached.set(true);
                            if let Some(opener) = self.popup_opener.take() {
                                b.dom.popup.attach(opener, &url);
                            }
                            if isolation_requested == Some(EmbedderPolicy::RequireCorp) {
                                let Ok(origin) = Url::parse(url.split('#').next().unwrap_or("")) else {
                                    return SessionStop::LoadFailed("the isolated document URL is invalid".into());
                                };
                                base.require_corp(origin);
                                if b.attach_isolated_agent(Default::default()).is_err() {
                                    return SessionStop::LoadFailed("the isolated agent could not be made".into());
                                }
                            }
                            self.load(b.with_session_wall_clock(self.cfg.virtual_clock), AnyBrowser::New, url, scroll, &mut base, &page, &lim, &mut scan)
                        }
                        Err(_) => Err(SessionStop::LoadFailed("the realm could not be made".into())),
                    };
                    match started {
                        Ok(x) => { self.isolation_requested = isolation_requested; x },
                        Err(stop) => return stop,
                    }
                }
            };
            let page_url = b.document_url().and_then(|u| crate::browser_doc_url::label_of(&u)).unwrap_or_else(|| "?".to_string());
            self.used.tasks += r.tasks;
            self.used.rounds += r.rounds;
            out.tasks += r.tasks;
            out.rounds += r.rounds;
            out.urls.push(page_url);
            let stop = r.stop.clone();
            out.pages.push(r);
            self.browser = Some(b);
            self.start_downloads();
            steps = &[];
            let Stop::Navigate(n) = stop else { return SessionStop::Page(stop) };
            let req = n.0;
            // The document ends: keep where it was (its URL may have changed by `pushState`, and it was scrolled).
            if let (Some(h), Some(b)) = (self.hist.get_mut(self.at), self.browser.as_mut()) {
                if let Some(u) = b.document_url() {
                    h.url = u;
                }
                let s = b.scroll();
                h.scroll = (s.x, s.y);
            }
            next = match req.kind {
                NavigationKind::Assign => Some(Next { from: initiator(&req.from), url: req.url, body: req.body, how: How::Push }),
                NavigationKind::Replace => Some(Next { from: initiator(&req.from), url: req.url, body: req.body, how: How::Replace }),
                NavigationKind::Reload => Some(Next { from: None, url: req.url, body: None, how: How::Reload }),
                NavigationKind::Traverse(n) => {
                    let to = self.at as i64 + n as i64;
                    match self.hist.get(usize::try_from(to).unwrap_or(usize::MAX)) {
                        // Past the oldest or the newest document, or a page that a `POST` made: nothing to load. The document goes on.
                        Some(h) if !h.post => Some(Next { from: None, url: h.url.clone(), body: None, how: How::Move(to as usize) }),
                        _ => {
                            // The loader only looks at the first request: take it, or the page stops on it again.
                            if let Some(b) = self.browser.as_mut() {
                                b.take_navigation_request();
                            }
                            None
                        }
                    }
                }
            };
            // Live: the next document downloads on a worker, and the turn ends. The old document stays on screen until it is in.
            if self.cfg.live && let Some(n) = next.take() {
                return self.start(n).stop;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved_pages() -> Vec<String> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("tools/fixtures").is_dir() {
            eprintln!("no checkout at {}: saved pages skipped", root.display());
            return Vec::new();
        }
        let mut pages = Vec::new();
        for dir in ["tools/fixtures/staging", "tools/fixtures/ui", "tools/fixtures/drive", "crates/paint/tests/fixtures"] {
            for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
                if e.path().extension().is_some_and(|x| x == "html") {
                    pages.push(std::fs::read_to_string(e.path()).unwrap());
                }
            }
        }
        assert!(pages.len() >= 10, "{} saved pages", pages.len());
        pages
    }

    fn parsing(html: String, feed: Option<Arc<Feed>>) -> Parsing {
        let lim = crate::resources::Limits { max_fetches: 0, ..Default::default() };
        let scan = Scan::new(Client::new(), Url::parse("http://127.0.0.1:1/").unwrap(), lim, Instant::now());
        let next = Next { from: None, url: String::new(), body: None, how: How::Push };
        let ended = feed.is_none();
        Parsing { next, url: String::new(), html, isolation_requested: None, popup_allowed: false, at: 0, parser: tree::Parser::new(), scan, feed, ended }
    }

    /// The saved pages of the repository, each repeated until it is several parse steps long, give the tree of `tree::parse` when turns
    /// parse them in slices: the cuts fall inside tags, texts and scripts.
    #[test]
    fn a_page_parsed_in_slices_gives_the_tree_of_a_one_step_parse() {
        for page in saved_pages() {
            let html = page.repeat(3 * CHUNK / page.len() + 2);
            let mut p = parsing(html.clone(), None);
            let mut steps = 1;
            // An end in the past: each step feeds one chunk.
            while !p.step(Instant::now()).unwrap() {
                steps += 1;
            }
            assert!(steps >= 3, "{steps} steps");
            assert!(p.parser.finish().dump() == tree::parse(&html).dump(), "a page parsed in slices gives another tree");
        }
    }

    /// The same pages, but the text comes through the feed in pieces of 1, 7 and 5,000 bytes (cut at a letter), one piece for each step: the
    /// tree is the one of `tree::parse`, and a step with no new piece does not finish.
    #[test]
    fn a_page_fed_in_pieces_gives_the_tree_of_a_one_step_parse() {
        for page in saved_pages() {
            let html = page.repeat(2 * CHUNK / page.len() + 2);
            for size in [1, 7, 5000] {
                let feed = Arc::new(Feed::default());
                feed.push(Msg::Head(DocumentResponse { url: String::new(), html: String::new(), status: 200, isolation_requested: None, popup_allowed: false }));
                let mut p = parsing(String::new(), Some(feed.clone()));
                let mut at = 0;
                let mut guard = 0;
                // Pieces of at most `size` bytes. A page of 5,000 pieces of 1 byte is slow, so only the start is cut small.
                while at < html.len() {
                    let step = if size == 1 && at > 2000 { 5000 } else { size };
                    let mut cut = (at + step).min(html.len());
                    while !html.is_char_boundary(cut) {
                        cut += 1;
                    }
                    feed.push(Msg::Text(html[at..cut].to_string()));
                    at = cut;
                    assert!(!p.step(Instant::now()).unwrap(), "finished before the end of the body");
                    guard += 1;
                    assert!(guard < 100_000);
                }
                feed.push(Msg::End);
                while !p.step(Instant::now()).unwrap() {}
                assert!(p.parser.finish().dump() == tree::parse(&html).dump(), "a page fed in pieces of {size} gives another tree");
            }
        }
    }
}

#[cfg(test)]
#[path = "browser_session_isolation_tests.rs"]
mod isolation_tests;
