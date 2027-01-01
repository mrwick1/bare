//! Run the steps. Each step is tried, and tried again until it passes or its time limit ends: between tries the driver runs the tasks of
//! the page that are due (`Page::tick`) and sleeps until the next one, so a step waits for a condition and never for a fixed time. When
//! no task is queued and no reply or document is on its way, nothing can change the page, so the step fails at once.
//!
//! `open`, `goto` and `reload` return at once, as a link click does: the old document ends, and the ticks of the next steps download,
//! parse and run the new one. Until it is in, the page has no document, so a locator or an `expect` waits.
//!
//! Failure kinds: `not_found`, `duplicate` (a locator must match one element, or one of the matches must be the only one rendered; `nth=N` picks one), `hidden`, `disabled`, `covered`, `detached` (it matched,
//! then left the document), `not_editable`, `no_focus`, `expect` (a check was false), `page` (a load failed, the page stopped or has no
//! layout). `duplicate`, `not_editable`, `no_focus` and a failed load fail at once; the others wait. `covered` waits at most `COVER_WAIT`, and
//! names the cover by its role and name.
//!
//! Secrets: the values of `--secrets` and each text typed into a password field are replaced by `[secret]` in all the output (also in
//! lower case and URL-encoded). A capture is withheld when a secret is in the text or in a field of the page (a password field shows
//! dots, so it does not count).

use crate::locate::{self, Locator};
use crate::steps::{Action, Check, CookieState, EventCheck, State, Step};
use bare::control::{Handle, Log, Refusal, Remote, Ticks};
pub use bare::agent::{Event, PopupOpener, enable_popup_callbacks};
pub use bare::page::StorageState;
use bare::page::Page;
use bare::profile::Profile;
use bare_paint::canvas::Canvas;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

thread_local! {
    /// The cancellation token of the request that this thread runs (`set_cancel`).
    static CANCEL: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// Give the calling thread the token of the request it runs, or `None` when the request ends. A host that runs many requests (the MCP
/// server) sets it on the thread that owns the session. The driver reads it at its own wait points (`cancelled`): it never stops a
/// native operation that is already running, such as a blocking read or a script that does not end.
pub fn set_cancel(token: Option<Arc<AtomicBool>>) {
    CANCEL.with(|c| *c.borrow_mut() = token);
}

/// The token of this thread, for a call that starts workers of its own and must pass it on (`suite::Config::cancel`).
pub fn current_cancel() -> Option<Arc<AtomicBool>> {
    CANCEL.with(|c| c.borrow().clone())
}

/// True when the request of this thread was cancelled. Always false when no token is set (the `bare-drive` program).
pub fn cancelled() -> bool {
    CANCEL.with(|c| c.borrow().as_ref().is_some_and(|t| t.load(Ordering::Relaxed)))
}

pub struct Options {
    pub size: (u32, u32),
    pub timeout: Duration,
    /// Where `result.json` and the captures go.
    pub out: Option<PathBuf>,
    /// Show the page in a Wayland window (`Remote`), else run it headless on this thread.
    pub window: bool,
    /// Print one line for each step on stderr.
    pub progress: bool,
}

/// Replaces each secret in a text by `[secret]`.
#[derive(Clone, Default)]
pub struct Redactor {
    /// ASCII lower case, the longest first.
    words: Vec<String>,
}

impl Redactor {
    pub fn add(&mut self, secret: &str) {
        if secret.is_empty() {
            return;
        }
        let form = percent(secret, true);
        for w in [secret.to_ascii_lowercase(), percent(secret, false).to_ascii_lowercase(), form.to_ascii_lowercase()] {
            if !self.words.contains(&w) {
                self.words.push(w);
            }
        }
        self.words.sort_by_key(|w| std::cmp::Reverse(w.len()));
    }

    pub fn clean(&self, s: &str) -> String {
        let mut out = s.to_string();
        for w in &self.words {
            let mut at = 0;
            while let Some(i) = lower_find(&out[at..], w) {
                out.replace_range(at + i..at + i + w.len(), "[secret]");
                at += i + "[secret]".len();
            }
        }
        out
    }

    pub fn hits(&self, s: &str) -> bool {
        self.words.iter().any(|w| lower_find(s, w).is_some())
    }
}

/// The first place of `w` (lower case) in `s`, in any case. Only ASCII letters change case, so the places of the bytes stay.
fn lower_find(s: &str, w: &str) -> Option<usize> {
    let (s, w) = (s.as_bytes(), w.as_bytes());
    (0..(s.len() + 1).saturating_sub(w.len())).find(|&i| s[i..i + w.len()].eq_ignore_ascii_case(w))
}

/// `encodeURIComponent`, or the form encoding (a space is `+`).
fn percent(s: &str, form: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => out.push(b as char),
            b' ' if form => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The page: none yet, one on this thread, or one in a window on its own thread.
enum Host {
    None,
    Local(Box<Page>),
    Window(Remote),
}

/// The longest rest between two tries of a step when messages keep coming (`Host::sleep`).
const MAX_REST: Duration = Duration::from_millis(50);

/// A wake of a caller's loop (`Session::wake_on_done`).
type Wake = Arc<dyn Fn() + Send + Sync>;

impl Host {
    /// An `open` is a new tab of one browser, in a window too: empty storage, and the connections and the HTTP cache of `net`.
    /// `state`: the saved session to start from (`None`: empty storage). `profile`: the page saves its storage there.
    #[allow(clippy::too_many_arguments)]
    fn open(&mut self, url: &str, size: (u32, u32), window: bool, net: &bare_net::http::Client, state: Option<StorageState>, downloads: Option<bare::Downloads>, wake: Option<Wake>, profile: Option<Profile>, emulation: Option<bare::Emulation>) -> Result<(), String> {
        match self {
            // The new page takes the size of the window, not `size`: the compositor can have resized the window, and the window loop
            // calls `resize` only when the window size changes.
            Host::Window(r) => {
                let (url, net) = (url.to_string(), net.fork());
                r.call(move |p| p.reopen_in_with(&url, &net, state.as_ref(), downloads, profile, emulation))?
            }
            _ if window => {
                *self = Host::Window(Remote::open_with(url, size, net, state, downloads, profile, emulation)?);
                Ok(())
            }
            _ => {
                // The old page ends first, so the two pages do not share the peak of memory. A failed open leaves no page.
                self.keep_codes(url);
                *self = Host::None;
                let mut p = Page::open_in_with(url, size, net, state.as_ref(), downloads, profile, emulation)?;
                p.quiet = true;
                if let Some(w) = wake {
                    p.wake_on_done(move || w());
                }
                *self = Host::Local(Box::new(p));
                Ok(())
            }
        }
    }

    /// `Page::keep_codes`. Not for a window: its page ends on another thread.
    fn keep_codes(&self, url: &str) {
        if let Host::Local(p) = self {
            p.keep_codes(url);
        }
    }

    fn run<R: Send + 'static>(&mut self, f: impl FnOnce(&mut Page) -> R + Send + 'static) -> Result<R, String> {
        match self {
            Host::None => Err("no page: the first step must be open".into()),
            Host::Local(p) => Ok(f(p)),
            Host::Window(r) => r.call(f),
        }
    }

    /// See `Remote::work_count` (0 here).
    fn work_count(&self) -> u64 {
        if let Host::Window(r) = self { r.work_count() } else { 0 }
    }

    /// Sleep until `until`. In a window, also wake when its loop runs a task of the page after `seen`. `last`: what the last try cost.
    fn sleep(&mut self, seen: u64, until: Instant, last: Duration) {
        match self {
            // A window wakes at the next task or at `until`; with a token it also wakes every 100 ms to look at it.
            Host::Window(r) => r.wait_work(seen, if CANCEL.with(|c| c.borrow().is_some()) { until.min(Instant::now() + Duration::from_millis(100)) } else { until }),
            // On the benchmark clock the page moves the clock to its next event and nothing sleeps (`Page::nap`).
            Host::Local(p) if bare_net::vclock::on() => p.nap(Some(until), Duration::ZERO, Duration::MAX),
            // A job that ends (a reply, a message) ends the sleep (`Page::pause`); a tick that runs nothing was the end of another page's
            // job, so the sleep goes on. The next try comes at least 4 times `last` after this one: on a page that gets messages all the
            // time, the tries take a fifth of the time and not all of it. With a token the sleep is in slices of 20 ms, so that a
            // cancellation ends it.
            Host::Local(p) => {
                let (slice, rest) = (CANCEL.with(|c| c.borrow().is_some()).then_some(Duration::from_millis(20)), Instant::now() + (last * 4).min(MAX_REST));
                let mut end = until;
                while !cancelled() {
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    if p.pause(slice.map_or(left, |s| left.min(s))) && p.tick().0 {
                        end = until.min(rest);
                    }
                }
            }
            // The standalone driver has no token: preserve its single sleep instead of adding polling wakeups.
            _ if CANCEL.with(|c| c.borrow().is_none()) => std::thread::sleep(until.saturating_duration_since(Instant::now())),
            // In slices, so that a cancellation ends the sleep (the loop then ends the step).
            _ => {
                while !cancelled() {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    std::thread::sleep(left.min(Duration::from_millis(20)));
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Fail {
    pub kind: &'static str,
    pub message: String,
}

fn fail(kind: &'static str, message: impl Into<String>) -> Fail {
    Fail { kind, message: message.into() }
}

enum Try {
    Done(Option<String>),
    /// Not done: try again at once (the next key of a `type`).
    More,
    Again(Fail),
    Stop(Fail),
}

#[cfg(test)]
#[path = "run_no_match_tests.rs"]
mod no_match_tests;

/// What the driver keeps between steps (it goes to the page thread and back).
#[derive(Default)]
struct Memo {
    /// The element that each locator found last: a later miss of a node that left the document is `detached`.
    seen: HashMap<String, Handle>,
    /// The texts typed into password fields since the last step.
    typed: Vec<String>,
    /// The keys of the `type` step of now that are not sent yet, the last first. One goes in each try, so the tasks of the page run
    /// between two keys.
    keys: Option<(Handle, Vec<char>)>,
    /// The refs that snapshots minted for the document of now.
    refs: crate::snap::Refs,
    /// The step of now clicked a link to another address (`link_target`). A page script can take that click and load the next page
    /// itself (a fetch, then `pushState`), so the step waits for the page as after a `goto`.
    link: bool,
    /// The last `expect js` check that ran and failed, in the step of now.
    js: Option<JsCheck>,
    /// When the next `expect js` check may run, set when a try skipped it. An idle page does not fail the step before that time.
    js_next: Option<Instant>,
    /// The last search that found no element that is shown: a retry on a page that did not change gives that answer again.
    none: Option<NoMatch>,
    /// The step of now has `force`: an `aria-disabled` target is not refused.
    force: bool,
}

/// A retry before `next` gives the failure again: the page runs its tasks, and the script does not compile again.
struct JsCheck {
    code: String,
    first: Instant,
    next: Instant,
    fail: Fail,
}

struct NoMatch {
    loc: Locator,
    /// `Page::search_key` at the search.
    key: (usize, String, [u64; 8]),
    hidden: usize,
    /// What `locate::near` said, when it was asked.
    near: Option<Option<(String, bool)>>,
}

impl Memo {
    /// `locate::find`, and what it found last time when that was nothing and the page did not change. A selector is cheap to ask again.
    fn find(&mut self, p: &mut Page, loc: &Locator) -> Result<locate::Found, String> {
        let key = if matches!(loc, Locator::Css(_)) { None } else { p.search_key() };
        if let Some(n) = self.none.as_ref().filter(|n| Some(&n.key) == key.as_ref() && n.loc == *loc) {
            return Ok(locate::Found { shown: Vec::new(), hidden: n.hidden });
        }
        let found = locate::find(p, loc)?;
        self.none = key.filter(|_| found.shown.is_empty()).map(|key| NoMatch { loc: loc.clone(), key, hidden: found.hidden, near: None });
        Ok(found)
    }

    /// `locate::near`, after a `find` of `loc` that found nothing.
    fn near(&mut self, p: &mut Page, loc: &Locator) -> Option<(String, bool)> {
        match &mut self.none {
            Some(n) => n.near.get_or_insert_with(|| locate::near(p, loc)).clone(),
            None => locate::near(p, loc),
        }
    }
}

/// The longest time between two runs of an `expect js` check.
const JS_CHECK_EVERY: Duration = Duration::from_millis(100);

pub struct StepOut {
    pub line: usize,
    pub text: String,
    pub ok: bool,
    pub ms: f64,
    pub busy_ms: f64,
    pub waited_ms: f64,
    pub tries: u32,
    /// CPU time of the page thread in the step (in a window, the thread of the window loop).
    pub cpu_ms: f64,
    /// The time that the page thread waited inside a network call in the step.
    pub net_ms: f64,
    /// The ticks of the page thread in the step. Headless: each call of the driver on the page (a try and `Page::tick`, or an `open`).
    /// In a window: each round of the window loop (the events, the jobs of the driver, `Page::tick` and the draw).
    pub ticks: Ticks,
    pub note: Option<String>,
}

pub struct Report {
    pub ok: bool,
    pub steps: Vec<StepOut>,
    pub failure: Option<(usize, Fail, Option<String>)>,
    pub logs: Vec<(usize, Log)>,
    pub net: Vec<(usize, bare_net::trace::Rec)>,
    pub ms: f64,
    pub window: bool,
    /// The ticks of all the steps.
    pub ticks: Ticks,
    /// The cookie jar of the last session at the end: names and flags, never a value.
    pub cookies: Vec<CookieOut>,
}

pub struct CookieOut {
    pub name: String,
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: &'static str,
    pub session: bool,
}

struct EventState {
    test: Instant,
    action: Instant,
    requests: Option<bare_net::http::Completions>,
    tabs: Option<std::collections::VecDeque<Tab>>,
}

struct Tab {
    requested: Instant,
    url: String,
    load: TabLoad,
}

enum TabLoad {
    Requested,
    Loading(Box<Page>),
    Ready,
    Failed,
}

impl EventState {
    fn record_tabs(&mut self, requested: Instant, events: Vec<Event>) {
        let Some(tabs) = &mut self.tabs else { return };
        for event in events {
            if let Event::Tab(url, _) = event {
                if tabs.len() == 32 { tabs.pop_front(); }
                tabs.push_back(Tab { requested, url, load: TabLoad::Requested });
            }
        }
    }

    fn check(&mut self, check: &EventCheck, since_test: bool, host: &mut Host, net: &bare_net::http::Client, downloads: Option<&bare::Downloads>, size: (u32, u32)) -> Try {
        let since = if since_test { self.test } else { self.action };
        let (matched, why) = match check {
            EventCheck::Download(bytes) => {
                let Some(downloads) = downloads else { return Try::Stop(fail("expect", "download assertions require a download directory (--out DIR)")); };
                (downloads.list().iter().any(|d| {
                    d.initiated >= since && d.state == bare::DownloadState::Done && d.bytes == *bytes
                        && std::fs::metadata(&d.path).is_ok_and(|m| m.is_file() && m.len() == *bytes)
                }), "no completed download with the expected file size")
            }
            EventCheck::Request { url, method, status } => {
                let matched = self.requests.as_ref().is_some_and(|requests| requests.lock().unwrap().iter().any(|r| {
                    r.initiated >= since && r.method == *method && r.status == *status && url.matches(&r.url)
                }));
                (matched, "no completed HTTP response with the expected URL, method and status")
            }
            EventCheck::Tab { ready, url } => {
                let Some(tabs) = &mut self.tabs else { return Try::Stop(fail("expect", "tab assertions require headless mode")); };
                let candidates = tabs.iter_mut().filter(|tab| tab.requested >= since && url.matches(&tab.url));
                let mut matched = false;
                for tab in candidates {
                    if !ready || matches!(tab.load, TabLoad::Ready) {
                        matched = true;
                        break;
                    }
                    if matches!(tab.load, TabLoad::Requested) {
                        let state = host.run(|p| p.storage().map(|s| s.export())).ok().flatten();
                        // Tab requests become independent pages. The request itself is still recorded if this load fails.
                        let mut client = net.fork();
                        // Keep the tab's requests separate from the opener's completion assertions.
                        client.stop_tracking_completions();
                        tab.load = Page::open_in_with(&tab.url, size, &client, state.as_ref(), None, None, None).map(|mut p| {
                            p.quiet = true;
                            TabLoad::Loading(Box::new(p))
                        }).unwrap_or(TabLoad::Failed);
                    }
                    if let TabLoad::Loading(page) = &mut tab.load {
                        page.tick();
                        if page.load_error().is_some() || page.http_status() >= 400 || page.stopped().is_some() {
                            tab.load = TabLoad::Failed;
                        } else if page.idle().is_ok() {
                            tab.load = TabLoad::Ready;
                            matched = true;
                            break;
                        }
                    }
                }
                (matched, if *ready { "no matching tab reached readiness" } else { "no matching tab request" })
            }
        };
        if matched { Try::Done(Some("event matched".into())) } else { Try::Again(fail("expect", why)) }
    }
}

/// The state of a run between its steps: the page, the network client, what the locators found, and the report so far. `run` drives
/// one for a step file; a caller that gets its steps one at a time (the MCP server) keeps one and calls `step` for each.
pub struct Session {
    events: Option<EventState>,
    bundle: Option<serde_json::Value>,
    observe_id: Option<u64>,
    observe_step: u64,
    host: Host,
    net: bare_net::http::Client,
    memo: Memo,
    timeout: Duration,
    // The CPU time of the window thread at the end of the last step.
    window_cpu: u64,
    // The first network record of the last step that loaded a document: the ticks of later steps load it.
    nav_first: usize,
    start: Instant,
    // A session for the next `open` that has no state file (see `preload`).
    preload: Option<StorageState>,
    /// The opener of the next popup document, consumed by the first open.
    popup_opener: Option<PopupOpener>,
    /// What each `open` pretends to be (`set_emulation`).
    emulation: Option<bare::Emulation>,
    // The profile that each `open` starts from and saves to (`Session::use_profile`).
    profile: Option<Profile>,
    /// The last console entries and network records, kept after `drain` (the `console`, `network` and `diagnose` tools read it).
    pub hist: crate::diag::History,
    /// Where this session saves downloads (`set_downloads`).
    downloads: Option<bare::Downloads>,
    /// The wake of the caller's loop, for each page that `open` makes here (`wake_on_done`).
    wake: Option<Wake>,
    /// An `open`, `goto` or `reload` ends when the page is ready (or at the time limit), not at once. Off for a step file: its next step waits.
    pub ready_wait: bool,
    /// A failed step saves a picture of the page in `Options::out` (`Report::failure`). Off for a caller that never shows it: the paint
    /// and the PNG take seconds on a busy machine.
    pub fail_shot: bool,
    /// The last call of the caller (`Session::wake`).
    awake: Instant,
    pub rep: Report,
}

/// A network client with the shared HTTP disk cache (`BARE_CACHE_DIR` empty: none, as in a dev build with no `BARE_CACHE_DIR`).
/// For a session that has a disk profile. A session that must repeat exactly uses `Client::new`.
pub fn disk_client() -> bare_net::http::Client {
    with_disk(bare_net::http::Client::new())
}

/// `client` with that cache. The replies of a server on this machine stay in memory, except in a folder that the caller chose.
pub fn with_disk(client: bare_net::http::Client) -> bare_net::http::Client {
    client.with_disk_cache_for(bare_os::agent_cache_dir().map(|d| d.join("http")), std::env::var_os("BARE_CACHE_DIR").is_some())
}

impl Session {
    pub fn new(opt: &Options) -> Session {
        Session::with_client(opt, bare_net::http::Client::new())
    }

    /// A session that uses `net`: a caller that keeps one client for many sessions (the MCP server) shares its connections and its reply
    /// cache between them. Each document still has its own cookie jar and storage.
    pub fn with_client(opt: &Options, mut net: bare_net::http::Client) -> Session {
        // Each session has its own body capture (off until the agent turns it on): the forks of `net` share it.
        net.use_capture(Default::default());
        net.use_routes(Default::default());
        net.use_log(Default::default());
        bare_net::trace::enable();
        let rep = Report { ok: true, steps: Vec::new(), failure: None, logs: Vec::new(), net: Vec::new(), ms: 0.0, window: opt.window, ticks: Ticks::default(), cookies: Vec::new() };
        Session { events: None, bundle: None, observe_id: bare_observe::process::next_id(), observe_step: 0, host: Host::None, net, memo: Memo::default(), timeout: opt.timeout, window_cpu: 0, nav_first: 0, start: Instant::now(), preload: None, popup_opener: None, emulation: None, profile: None, hist: Default::default(), downloads: None, wake: None, ready_wait: false, fail_shot: true, awake: Instant::now(), rep }
    }

    /// The rules that mock requests of this session (`route`).
    pub fn routes(&self) -> &std::sync::Arc<bare_net::routes::Routes> {
        self.net.routes().expect("with_client sets it")
    }

    /// The body capture of this session (`network capture=on`).
    pub fn capture(&self) -> &std::sync::Arc<bare_net::capture::Capture> {
        self.net.capture().expect("with_client sets it")
    }

    pub fn set_popup_opener(&mut self, opener: PopupOpener) {
        self.popup_opener = Some(opener);
    }

    /// Pretend to be a device (`bare::Emulation`): the open page changes at once, and each later `open` starts with it (`None`: the real
    /// browser). Gives the number of `change` events that fired at the page. Call it before the first `open` too: it applies to that page.
    pub fn set_emulation(&mut self, e: Option<bare::Emulation>) -> Result<usize, String> {
        self.emulation = e.clone();
        match self.host {
            Host::None => Ok(0),
            _ => self.host.run(move |p| p.set_emulation(e))?,
        }
    }

    /// Change the size of the open page. The next `open` starts at `opt.size`: the caller keeps that.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        self.host.run(move |p| p.set_size(width, height))
    }

    /// What `set_emulation` set.
    pub fn emulation(&self) -> Option<&bare::Emulation> {
        self.emulation.as_ref()
    }

    /// Enable the feeds requested by a step file before its first step. A suite starts a fresh session for each test.
    pub fn track_step_events(&mut self, steps: &[Step], opt: &Options) {
        let mut enabled = false;
        let (mut requests, mut tabs) = (None, None);
        for step in steps {
            match &step.action {
                Action::ExpectEvent { check, .. } => {
                    enabled = true;
                    match check {
                        EventCheck::Request { .. } if requests.is_none() => requests = Some(self.net.track_completions()),
                        EventCheck::Tab { .. } if !opt.window && tabs.is_none() => tabs = Some(Default::default()),
                        EventCheck::Download(_) if self.downloads.is_none() => {
                            self.downloads = opt.out.as_ref().map(|d| bare::Downloads::new(d.join("downloads")));
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if enabled {
            let now = Instant::now();
            self.events = Some(EventState { test: now, action: now, requests, tabs });
        }
    }

    pub fn enable_failure_bundle(&mut self) {
        self.bundle = Some(serde_json::Value::Null);
    }

    pub fn finish_with_bundle(self, dir: &std::path::Path, exportable_tape: Option<&std::path::Path>) -> Report {
        let observation = self.bundle.clone();
        let report = self.finish();
        if let Err(e) = crate::bundle::write(dir, &report, observation, exportable_tape) {
            eprintln!("bare-drive: could not write failure bundle ({})", e.kind());
        }
        report
    }

    /// The caller's loop sleeps until `wake` is called (`Page::wake_on_done`): then `tick` asks for a call each second, not every 4 ms,
    /// while a reply or an open WebSocket waits. It applies to the page of this session that is not in a window, now and after each `open`.
    pub fn wake_on_done(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Wake = Arc::new(wake);
        if let Host::Local(p) = &mut self.host {
            let w = wake.clone();
            p.wake_on_done(move || w());
        }
        self.wake = Some(wake);
    }

    /// Set the time limit of the next steps; a `timeout` step changes it again.
    pub fn set_timeout(&mut self, t: Duration) {
        self.timeout = t;
    }

    /// This session ends and another one opens `url` on this thread: keep the compiled scripts when it is a page of the same site.
    pub fn keep_codes(&self, url: &str) {
        self.host.keep_codes(url);
    }

    /// Save the downloads of the pages that later `open` steps make in `d`.
    pub fn set_downloads(&mut self, d: bare::Downloads) {
        self.downloads = Some(d);
    }

    /// Make the next `open` step that has no state file start from `st`.
    pub fn preload(&mut self, st: StorageState) {
        self.preload = Some(st);
    }

    /// Make each `open` step start from what `p` holds and save the cookies and `localStorage` there (`Page::open_in_with`). A state
    /// file of the step, or a `preload`, wins for that open; the page then saves to the profile.
    pub fn use_profile(&mut self, p: Profile) {
        self.profile = Some(p);
    }

    /// Run `f` on the page with the refs of the session (`snap`): a read between steps.
    pub fn with_refs<R: Send + 'static>(&mut self, f: impl FnOnce(&mut Page, &mut crate::snap::Refs) -> R + Send + 'static) -> Result<R, String> {
        let mut m = std::mem::take(&mut self.memo);
        let r = self.host.run(move |p| {
            let r = f(p, &mut m.refs);
            (m, r, p.take_logs())
        });
        match r {
            Ok((m, r, logs)) => {
                self.memo = m;
                // What the read made the page log, and the requests since the last step, belong to the history and not to a step report.
                self.hist.feed(logs, self.net.log().expect("with_client sets it").take());
                Ok(r)
            }
            Err(e) => Err(e),
        }
    }

    /// A PNG at `path` of the page window, of the whole page (`full`), or of the whole box of the element of ref `r`, whatever its
    /// height: the page is painted from its layout, without a scroll. A picture is at most `SHOT_MAX` pixels tall; the reply says when
    /// that cut it. Waits up to the step time limit for the page to be ready (`settle`), and then says `not ready` if it was not. Refused when a secret shows on the page.
    pub fn screenshot(&mut self, path: PathBuf, r: Option<u32>, full: bool, red: &Redactor) -> Result<String, String> {
        let (red, limit) = (red.clone(), self.timeout);
        let whole = full || r.is_some();
        let (mut late, logs) = self.host.run(move |p| settle(p, bare_net::vclock::instant() + limit, !whole))?;
        self.hist.feed(logs, []);
        // A picture taller than the window shows lazy pictures that the window did not ask for.
        if whole
            && self.with_refs(move |p, refs| {
                let y = p.page_height().1;
                let (top, bottom) = match r.and_then(|r| refs.get(r, p.generation()).ok()).map(|h| p.visible_box(h)) {
                    Some(Ok(b)) => (b.y, b.y + b.h.min(SHOT_MAX as f32)),
                    // The whole page, or an element with no size: a lazy picture in it may give it one.
                    _ => (-y, SHOT_MAX as f32 - y),
                };
                p.load_lazy(top, bottom)
            })?
        {
            let (again, logs) = self.host.run(move |p| settle(p, bare_net::vclock::instant() + limit, false))?;
            self.hist.feed(logs, []);
            late = again.or(late);
        }
        let said = self.with_refs(move |p, refs| {
            if !shown(p, &red) {
                return Err("withheld: a secret shows on the page".to_string());
            }
            let (page, scrolled) = p.page_height();
            let (mut c, mut cut, mut clip) = (None, false, None);
            if let Some(r) = r {
                let h = refs.get(r, p.generation())?;
                let b = p.visible_box(h).map_err(|e| format!("e{r} has no visible box: {e:?}"))?;
                // A box above the window is painted from the top of the page, so that its place moves down by the scroll.
                let (top, dy) = if b.y < 0.0 { (true, scrolled) } else { (false, 0.0) };
                let bottom = (b.y + dy + b.h).ceil().max(1.0) as u32;
                cut = bottom > SHOT_MAX;
                c = p.capture_tall(bottom.max(p.size().1).min(SHOT_MAX), top);
                clip = Some((b.x, b.y + dy, b.w, b.h));
            } else if full {
                cut = page > SHOT_MAX;
                c = p.capture_tall(page.min(SHOT_MAX), true);
            }
            let c = match (c, clip) {
                (Some(c), Some(b)) => crop(c, b),
                (Some(c), None) => c,
                (None, _) => p.capture(),
            };
            if c.height == 0 || c.width == 0 {
                return Err("nothing to paint: the box is empty or below the size limit".to_string());
            }
            bare_paint::png::write_file(&c, &path).map_err(|e| format!("{}: {e}", path.display()))?;
            let note = if cut { format!(", cut at the limit of {SHOT_MAX} px") } else { String::new() };
            Ok(format!("{} ({}x{}{note})", path.display(), c.width, c.height))
        })??;
        Ok(late.map_or(said.clone(), |n| format!("{said}; {n}")))
    }

    /// Run a script in the page and give its value as text: an object as compact JSON of at most `EVAL_MAX` characters (`Browser::inspect`). A Promise is awaited up to the time limit.
    /// Code runs as a script in a block, so it gives the value of its last statement and its `let` and `const` last one call.
    /// Code with a top-level `await` or `return` runs as an async function: an expression gives its value, statements need a `return`.
    /// A syntax error names its line. Each wrapper starts on the first line of the code, so the lines stay the lines of the agent.
    pub fn eval(&mut self, code: String) -> Result<String, String> {
        let _context = bare_observe::process::enter(bare_observe::Ids { session: self.observe_id, ..Default::default() });
        let limit = self.timeout;
        self.with_refs(move |p, _| {
            let _ = p.wait_load_call(Duration::from_secs(10));
            // What the script starts to move has a wait of its own, as after an action.
            p.patience.moving = None;
            let before = p.url();
            let b = p.browser().ok_or("no document")?;
            // The forms to try in order. A form that does not parse runs nothing, so the next form runs the code once.
            // The `\n` before each closing brace ends a `//` comment on the last line.
            let block = format!("{{{code}\n}}");
            let expr = format!("(async () => {{ return ({code}\n) }})()");
            let body = format!("(async () => {{{code}\n}})()");
            // `await` is a plain name in a script, so `await (x)` would run as a call: code with the word never runs as a script.
            let wait = has_await(&code);
            let forms = if wait { [expr, body] } else { [block, body] };
            // Parse again only after a failure: the engine's error value has no line. A runtime error parses, so it gives `None`.
            let syntax = |src: &str| bare_vex::parse::parse_script(src, Default::default()).err();
            let mut src = &forms[0];
            let mut r = b.script(src);
            // The expression form fails to parse for statements with `await`: that needs no second look.
            let mut bad = if r.is_err() && !wait { syntax(src) } else { None };
            // A script goes on to the async form only for a top-level `return`.
            if r.is_err() && (wait || bad.is_some_and(|e| e.msg == "'return' outside of a function")) {
                src = &forms[1];
                r = b.script(src);
                bad = if r.is_err() { syntax(src) } else { None };
            }
            p.touched();
            let v = match r {
                Ok(v) => v,
                Err(e) => {
                    let m = p.browser().expect("checked").fault_text(&e);
                    let line = bad.map(|e| format!(" (line {})", e.location(src).line)).unwrap_or_default();
                    return Err(format!("the script threw: {m}{line}"));
                }
            };
            let end = bare_net::vclock::instant() + limit;
            let doc = p.generation();
            let mut v = v;
            let out = loop {
                // The code started a navigation, and the promise went with the old document: its handle is not valid in the new one.
                if p.generation() != doc {
                    let _ = p.wait_load(end.saturating_duration_since(bare_net::vclock::instant()));
                    return Err(format!("the page navigated before the promise settled\nnavigated: {}", safe_url(&p.url().unwrap_or_default())));
                }
                let b = p.browser().ok_or("no document")?;
                match b.promise_step(&v, EVAL_MAX) {
                    bare::browser_any::Step::Done(s) => break s,
                    bare::browser_any::Step::Next(x) => v = x,
                    bare::browser_any::Step::Rejected(m) => return Err(format!("rejected: {m}")),
                    bare::browser_any::Step::Pending => {
                        if cancelled() {
                            return Err("cancelled".into());
                        }
                        if bare_net::vclock::instant() >= end {
                            return Err(format!("the promise is still pending after {} ms", limit.as_millis()));
                        }
                        let (more, next) = p.tick();
                        if !more {
                            p.nap(next, Duration::from_millis(5), Duration::from_millis(20));
                        }
                    }
                }
            };
            // The code started a navigation (a new address, a link `click()`, `form.submit()`, `history.back()`): the ticks follow it
            // until the next document has loaded, as after an `act`. A `#hash` change loads nothing.
            let started = |p: &mut Page| p.loading() || p.browser().map(|b| b.navigation_stats()).is_some_and(|n| n.pending_requests + n.pending_tasks > 0);
            while started(p) && bare_net::vclock::instant() < end && !cancelled() {
                let (more, next) = p.tick();
                if !more {
                    p.nap(next, Duration::from_millis(5), Duration::from_millis(20));
                }
            }
            // Only a new document is waited for: a page that has not loaded (a parsed script on its way) does not hold each eval.
            if p.generation() != doc {
                let _ = p.wait_load(end.saturating_duration_since(bare_net::vclock::instant()));
            }
            // The line names the URL without its fragment (`safe_url`), so a `#hash` change gives no line.
            let (before, after) = (safe_url(&before.unwrap_or_default()), safe_url(&p.url().unwrap_or_default()));
            Ok(if after != before { format!("{out}\nnavigated: {after}") } else { out })
        })?
    }

    /// The page facts for `diag::report`, after a tick that collects what arrived.
    pub fn diagnose(&mut self, red: &Redactor, sections: &crate::diag::Sections) -> Result<String, String> {
        let f = self.with_refs(|p, _| {
            crate::snap::settle(p);
            let cpu = thread_cpu_ns();
            let (nodes, shown, challenge, password) = crate::diag::signals(p, true);
            crate::diag::Facts { url: p.url().unwrap_or_default(), load_error: p.load_error().map(str::to_string), stopped: p.stopped(), nodes, shown, cpu_ms: cpu as f64 / 1e6, pending: p.pending(), facts: crate::diag::facts(p), loading: p.loading(), challenge, password }
        })?;
        // The logs that the tick made are in the history after `with_refs`: read the report from it now.
        Ok(crate::diag::report(&self.hist, &f, sections, &|s| red.clean(s)))
    }

    /// The state of the page (`diag::state`), for a receipt: `ready`, `loading`, `empty`, `error(N)`, `blocked(captcha)`, `login` or `unknown`.
    pub fn page_state(&mut self) -> String {
        let f = self.with_refs(|p, _| {
            let (nodes, shown, challenge, password) = crate::diag::signals(p, false);
            crate::diag::Facts { url: p.url().unwrap_or_default(), load_error: p.load_error().map(str::to_string), stopped: None, nodes, shown, cpu_ms: 0.0, pending: Vec::new(), facts: Vec::new(), loading: p.loading(), challenge, password }
        });
        f.map_or_else(|_| "unknown".into(), |f| crate::diag::state(&self.hist, &f))
    }

    /// What the live page waits for (`Page::pending`), after a tick that collects what arrived.
    pub fn pending(&mut self) -> Result<Vec<bare::page::Waiting>, String> {
        self.with_refs(|p, _| {
            p.tick();
            p.pending()
        })
    }

    /// Collect what the page logged and requested since the last call (a tick), into the history.
    pub fn collect(&mut self) -> Result<(), String> {
        self.with_refs(|p, _| {
            let _ = p.tick();
        })
    }

    /// Answer the dialogs of the next actions (`bare::agent`). `events` ends it.
    pub fn set_dialog(&mut self, accept: bool, text: Option<String>) {
        let _ = self.host.run(move |_| bare::agent::set_policy(accept, text));
    }

    /// The dialogs and the tab requests since `set_dialog`, and no dialog policy after it.
    pub fn events(&mut self) -> Vec<bare::agent::Event> {
        self.host.run(|_| bare::agent::take()).unwrap_or_default()
    }

    /// Remove the cookie `name` (all its domains and paths), or every cookie of the jar. Gives how many cookies it removed.
    pub fn clear_cookies(&mut self, name: Option<String>) -> Result<usize, String> {
        self.host.run(move |p| {
            let jar = p.storage().ok_or("the page has no session")?.jar();
            let mut j = jar.lock().unwrap_or_else(|e| e.into_inner());
            let hit: Vec<_> = j.list().into_iter().filter(|c| name.as_ref().is_none_or(|n| *n == c.name)).map(|c| (c.name.clone(), c.domain.clone(), c.host_only, c.path.clone())).collect();
            if name.is_none() {
                j.clear();
            }
            for (n, d, host_only, path) in &hit {
                let text = format!("{n}=; Path={path}; Max-Age=0{}", if *host_only { String::new() } else { format!("; Domain={d}") });
                let at = bare_net::cookie::At { secure: true, host: d, path };
                let now = j.now();
                j.set(&at, &text, bare_net::cookie::Via::Http { third: false }, now);
            }
            Ok(hit.len())
        })?
    }

    /// Set (or with `None`, remove) the decision for permission `name` of `origin` (`None`: the origin of the page). The page's
    /// `PermissionStatus` objects get `change`; a profile saves the decision. Gives the origin.
    pub fn set_permission(&mut self, origin: Option<String>, name: String, to: Option<bare::browser_navigation::Permission>) -> Result<String, String> {
        self.host.run(move |p| {
            let b = p.browser().ok_or("the page has no document")?;
            let origin = origin.unwrap_or_else(|| b.document_origin());
            if origin == "null" {
                return Err("the page has no origin: give origin".to_string());
            }
            b.set_permission(&origin, &name, to).map_err(|e| format!("{e:?}"))?;
            Ok(origin)
        })?
    }

    /// The notification events that no agent read (this drains them), and the live notifications of the page.
    pub fn notifications(&mut self) -> Result<(Vec<bare::NotificationEvent>, Vec<bare::NotificationInfo>), String> {
        self.host.run(|p| match p.browser() {
            Some(b) => Ok((b.take_notification_events(), b.notifications())),
            None => Err(p.no_document()),
        })?
    }

    /// The live notifications of the page, without a drain of the events.
    pub fn live_notifications(&mut self) -> Vec<bare::NotificationInfo> {
        self.host.run(|p| p.browser().map(|b| b.notifications())).ok().flatten().unwrap_or_default()
    }

    /// The user clicks (`close` false) or closes the live notification `id`. A click with `action` clicks that button of a service
    /// worker notification. `Ok(None)`: no live notification `id` (or no such button). A click gives whether the page cancelled it.
    pub fn act_on_notification(&mut self, id: u64, close: bool, action: String) -> Result<Option<bool>, String> {
        self.host.run(move |p| {
            let Some(b) = p.browser() else { return Err(p.no_document()) };
            let r = if close { b.close_notification(id).map(|ok| ok.then_some(false)) } else { b.click_notification_action(id, &action) };
            let r = r.map_err(|e| format!("{e:?}"));
            p.touched();
            r
        })?
    }

    /// Put the page in the background (`on`) or bring it back, as a switch of tabs (`Browser::set_background`). A new document
    /// starts in front.
    pub fn set_background(&mut self, on: bool) -> Result<(), String> {
        self.host.run(move |p| {
            let Some(b) = p.browser() else { return Err(p.no_document()) };
            let r = b.set_background(on).map_err(|e| format!("{e:?}"));
            p.touched();
            r
        })?
    }

    /// The URL of the page of now.
    pub fn url(&mut self) -> Option<String> {
        self.host.run(|p| p.url()).ok().flatten()
    }

    /// Why the last document did not load, if it did not.
    pub fn load_error(&mut self) -> Option<String> {
        self.host.run(|p| p.load_error().map(str::to_string)).ok().flatten()
    }

    /// A copy of the storage of the open page (it holds live credentials). `None` with no page.
    pub fn export_state(&mut self) -> Option<StorageState> {
        self.host.run(|p| p.storage().map(|s| s.export())).ok().flatten()
    }

    /// The state of a tab that the open page opened: it shares the live `localStorage` and cookies of the page (`WebStorage::share`).
    pub fn tab_state(&mut self) -> Option<StorageState> {
        self.host.run(|p| p.storage().map(|s| s.share())).ok().flatten()
    }

    /// A recording or a replay (`bare_net::replay`) is a benchmark: the pictures that the page started to load finish before the next step, and at the
    /// end (`Page::settle_images`: no timer or script of the page runs for it). Without it the work of a run depends on a race between a step (a click
    /// that leaves the page) and the queue of pictures. One look at a document that has no picture costs nothing.
    fn settle_pictures(&mut self) {
        if bare_net::replay::Tape::from_env().is_some() {
            let _ = self.host.run(|p| p.settle_images());
        }
    }

    /// Run one step, and add its result to `rep`. False when it failed (`rep.failure` says why).
    pub fn step(&mut self, step: &Step, opt: &Options, red: &mut Redactor) -> bool {
        if bare_observe::process::enabled() { self.observe_step += 1; }
        let _context = bare_observe::process::enter(bare_observe::Ids { session: self.observe_id, step: Some(self.observe_step), ..Default::default() });
        let _observe = bare_observe::process::span("driver", "step");
        self.settle_pictures();
        let Session { host, net, memo, timeout, window_cpu, nav_first, rep, preload, popup_opener, emulation, profile, hist, downloads, wake, ready_wait, events, bundle, fail_shot, .. } = self;
        memo.js = None;
    let t0 = Instant::now();
    if let Some(events) = events
        && !matches!(step.action, Action::Expect(_) | Action::ExpectEvent { .. } | Action::Shot(_) | Action::Timeout(_) | Action::SaveState(_) | Action::Route(_) | Action::Unroute(_))
    {
        events.action = t0;
    }
    let capture_tabs = events.as_ref().is_some_and(|e| e.tabs.is_some());
    // The limits of the step are on the benchmark clock when it is on (`bare_net::vclock`): a step ends at the same point of the page in every run.
    let deadline = bare_net::vclock::instant() + *timeout;
    let (mut tries, mut busy, mut waited, mut ticks) = (0u32, Duration::ZERO, Duration::ZERO, Ticks::default());
    // With `ready_wait`, an `open`, `goto` or `reload` waits until the page is ready (`ready`); `calm` counts the looks that found it so.
    // So does an action that started a navigation: a link click, `back`, `forward`, or a script that changed the address.
    let (mut navigating, mut calm) = (false, 0u8);
    // When a look first found the page ready. A page whose timers always run is ready `IDLE_GRACE` after that look.
    let mut idle_since: Option<Instant> = None;
    // For an action that navigated: the document before it. A page that stays the same document keeps its old HTTP status, so the
    // status is checked only for a new document.
    let mut doc0: Option<usize> = None;
    // When the tries began to fail as `covered` without a break.
    let mut covered: Option<Instant> = None;
    let (cpu0, net0) = (thread_cpu_ns(), bare_net::trace::blocked_us());
    let (log0, net_at) = (rep.logs.len(), rep.net.len());
    if matches!(step.action, Action::Open(..) | Action::Goto(_) | Action::Reload | Action::Back | Action::Forward) {
        *nav_first = rep.net.len();
    }
    // A `shot` first waits for the page by the rule of an `open` with `ready_wait`; a page that is not ready at the limit still gets its picture.
    let mut late = None;
    if matches!(step.action, Action::Shot(_)) {
        // If the page thread is gone, the first try of the step says so.
        if let Ok((note, logs)) = host.run(move |p| settle(p, deadline, true)) {
            late = note;
            rep.logs.extend(logs.into_iter().map(|l| (step.line, l)));
        }
    }
    let result: Result<Option<String>, Fail> = loop {
        // Between two tries only: a try that already sent input to the page is never undone or run again, and its outcome stays unknown.
        if cancelled() {
            break Err(fail("cancelled", "the request was cancelled"));
        }
        tries += 1;
        // On the benchmark clock (`bare_net::vclock`) each try of a step takes a fixed time: the round trip of an input event.
        if bare_net::vclock::on() {
            bare_net::vclock::advance_by(bare_net::vclock::ACTION_MS);
        }
        let (t, seen) = (Instant::now(), host.work_count());
        let (tried, wait) = match &step.action {
            Action::Timeout(ms) => {
                *timeout = Duration::from_millis(*ms);
                break Ok(None);
            }
            Action::Route(spec) => match net.routes().expect("with_client sets it").add(spec.clone()) {
                Ok(id) => break Ok(Some(format!("route #{id}"))),
                Err(e) => break Err(fail("route", e)),
            },
            Action::Unroute(id) => {
                let routes = net.routes().expect("with_client sets it");
                break match id {
                    None => Ok(Some(format!("removed {} routes", routes.clear()))),
                    Some(id) if routes.remove(*id) => Ok(Some(format!("removed route #{id}"))),
                    Some(id) => Err(fail("route", format!("no route #{id}: see the route tool, op list"))),
                };
            }
            Action::ExpectEvent { check, since_test } => {
                let Some(events) = events else { break Err(fail("expect", "event tracking was not enabled")); };
                let (wait, logs, tabs) = match host.run(move |p| {
                    if capture_tabs { bare::agent::set_policy(false, None); }
                    let wait = p.tick();
                    (wait, p.take_logs(), if capture_tabs { bare::agent::take() } else { Vec::new() })
                }) {
                    Ok(r) => r,
                    Err(e) => break Err(fail("page", e)),
                };
                events.record_tabs(t, tabs);
                rep.logs.extend(logs.into_iter().map(|l| (step.line, l)));
                let tried = events.check(check, *since_test, host, net, downloads.as_ref(), opt.size);
                let soon = bare_net::vclock::instant() + Duration::from_millis(10);
                (tried, (wait.0, Some(wait.1.map_or(soon, |next| next.min(soon)))))
            }
            _ if navigating => {
                let at_end = bare_net::vclock::instant() >= deadline;
                match host.run(move |p| ready(p, at_end)) {
                    Ok(r) => {
                        let ms = t0.elapsed().as_millis();
                        let now = bare_net::vclock::instant();
                        let soon = now + Duration::from_millis(5);
                        let pending = |n: usize| format!("{n} request{} pending", if n == 1 { "" } else { "s" });
                        let state = match (r.fail, r.idle) {
                            (Some(f), _) => Err(f),
                            (None, idle) if (idle.is_ok() || r.loaded) && r.status >= 400 && doc0 != Some(r.doc) => Err(fail("page", format!("status {}: {} (title {:?}): {}", r.status, r.url, r.title, r.text))),
                            (None, idle) => Ok(idle),
                        };
                        let done = match state {
                            Err(f) => Some(Err(f)),
                            Ok(_) if r.stopped.is_some() => Some(Ok(Some(format!("not ready: the page stopped after {ms} ms ({}), body {}", r.stopped.as_deref().unwrap_or(""), if r.text.is_empty() { "empty" } else { "has content" })))),
                            Ok(Ok(())) if !r.text.is_empty() => {
                                calm = if r.ran { 0 } else { calm + 1 };
                                let since = *idle_since.get_or_insert(now);
                                (calm >= 2 || now >= since + IDLE_GRACE).then_some(Ok(None))
                            }
                            // `load` ran in a new document, but requests that the page started after it still wait (a beacon, a module).
                            // The step ends after `LOAD_GRACE` and one look with no task, as a browser driver ends at `load`: a reply that
                            // comes at once still renders, and a later step waits for its own target.
                            Ok(Err(_)) if r.loaded && !r.text.is_empty() && doc0 != Some(r.doc) => {
                                calm = if r.ran { 0 } else { calm + 1 };
                                let since = *idle_since.get_or_insert(now);
                                (now >= since + LOAD_GRACE && (calm >= 1 || now >= since + LOAD_GRACE + IDLE_GRACE)).then_some(Ok(None))
                            }
                            // Empty and nothing can change it: no task, no request, no timer.
                            Ok(Ok(())) if !r.ran && r.next.is_none() => Some(Ok(Some(format!("not ready: body empty after {ms} ms, {}", pending(0))))),
                            Ok(_) => {
                                (calm, idle_since) = (0, None);
                                at_end.then(|| Ok(Some(format!("not ready: {} after {ms} ms, {}", if r.text.is_empty() { "body empty" } else { "still loading" }, r.waits))))
                            }
                        };
                        match done {
                            Some(Ok(note)) => break Ok(note),
                            Some(Err(f)) => break Err(f),
                            None => {
                                rep.logs.extend(r.logs.into_iter().map(|l| (step.line, l)));
                                (Try::Again(fail("page", "not ready")), (r.ran, Some(r.next.filter(|n| *n < soon).unwrap_or(soon))))
                            }
                        }
                    }
                    Err(e) => break Err(fail("page", e)),
                }
            }
            Action::Open(url, file, microphone) => {
                memo.seen.clear();
                let opened = (|| {
                    let mut emulation = emulation.clone();
                    if let Some(path) = microphone {
                        let microphone = bare::FakeMicrophone::read(url, std::path::Path::new(path))?;
                        emulation.get_or_insert_with(Default::default).microphone = Some(microphone);
                    }
                    let state = file.as_deref().map(crate::state::read).transpose()?.or_else(|| preload.take());
                    // A profile with no state shares its live store. It copies nothing from disk.
                    host.open(url, opt.size, opt.window, net, state, downloads.clone(), wake.clone(), profile.clone(), emulation)
                })().and_then(|_| {
                    let opener = popup_opener.take();
                    host.run(move |p| {
                        if let Some(opener) = opener {
                            p.set_popup_opener(opener);
                        }
                        p.take_logs()
                    })
                });
                let d = t.elapsed();
                busy += d;
                if !opt.window {
                    ticks.add(d);
                }
                match opened {
                    Ok(logs) => {
                        rep.logs.extend(logs.into_iter().map(|l| (step.line, l)));
                        if !*ready_wait {
                            break Ok(None);
                        }
                        navigating = true;
                        continue;
                    }
                    Err(e) => break Err(fail("page", e)),
                }
            }
            a => {
                let (a, mut m) = (a.clone(), std::mem::take(memo));
                m.force = step.force;
                let (out, ws) = (opt.out.clone(), red.clone());
                match host.run(move |p| {
                    if capture_tabs { bare::agent::set_policy(false, None); }
                    let before = (p.generation(), p.url());
                    let mut tried = attempt(p, &mut m, &a, out.as_ref(), &ws);
                    // Did the action start a navigation? A document on its way, a new document, a new address (`pushState`), or a link.
                    let moved = matches!(tried, Try::Done(_)) && (std::mem::take(&mut m.link) || matches!(a, Action::Back | Action::Forward) || p.loading() || (p.generation(), p.url()) != before);
                    let wait = p.tick();
                    // The document of the last `open`, `goto` or `reload` did not load: no later try can pass.
                    if let (Try::Again(_), Some(why)) = (&tried, p.load_error()) {
                        tried = Try::Stop(fail("page", format!("the document did not load: {why}")));
                    }
                    // The page stopped for good (a fatal error): say so in the failure. The
                    // step still tries again: the frame of the page that stays can change (a picture, a layout) after the stop.
                    if let (Try::Again(f), Some(why)) = (&mut tried, p.stopped()) {
                        f.message = format!("{} (the page stopped: {why})", f.message);
                    }
                    (m, (tried, moved, before.0), wait, p.take_logs(), if capture_tabs { bare::agent::take() } else { Vec::new() })
                }) {
                    Ok((m, (tried, moved, doc), wait, logs, tabs)) => {
                        if let Some(events) = events { events.record_tabs(t, tabs); }
                        *memo = m;
                        for s in memo.typed.drain(..) {
                            red.add(&s);
                        }
                        rep.logs.extend(logs.into_iter().map(|l| (step.line, l)));
                        if moved {
                            doc0 = Some(doc);
                        }
                        (tried, wait)
                    }
                    Err(e) => break Err(fail("page", e)),
                }
            }
        };
        let d = t.elapsed();
        busy += d;
        if !opt.window {
            ticks.add(d);
        }
        match tried {
            Try::Done(_) if *ready_wait && matches!(step.action, Action::Goto(_) | Action::Reload) => {
                (navigating, doc0) = (true, None);
            }
            Try::Done(_) if *ready_wait && doc0.is_some() => navigating = true,
            Try::Done(note) => break Ok(match (note, late.take()) {
                (Some(n), Some(l)) => Some(format!("{n}; {l}")),
                (n, l) => n.or(l),
            }),
            Try::More => {}
            Try::Stop(f) => break Err(f),
            Try::Again(f) => {
                let (now, real) = (bare_net::vclock::instant(), Instant::now());
                if f.kind != "covered" {
                    covered = None;
                } else if now >= *covered.get_or_insert(now) + COVER_WAIT {
                    break Err(Fail { message: format!("{} (still covered after {} ms)", f.message, COVER_WAIT.as_millis()), ..f });
                }
                let skipped = memo.js_next.take();
                let next = match wait {
                    (true, _) => now,
                    // The page can have changed after the last check: a skipped check comes before a later task of the page.
                    (false, Some(at)) => skipped.map_or(at, |s| s.min(at)),
                    (false, None) if skipped.is_some() => skipped.unwrap_or(now),
                    // A miss says what is near in its message: that is what the agent can act on, not the idle page.
                    (false, None) if f.kind == "not_found" => break Err(f),
                    (false, None) => {
                        break Err(Fail { message: format!("{} (the page is idle: no task is queued, so nothing can change it)", f.message), ..f });
                    }
                };
                // A navigation ends its wait by itself at the limit, with a note and not a failure.
                let end = if f.message == FONTS { deadline + bare::fonts::WAIT } else { deadline };
                if now >= end && !navigating {
                    break Err(Fail { message: format!("{} (time limit {} ms)", f.message, timeout.as_millis()), ..f });
                }
                host.sleep(seen, next.min(end).min(covered.map_or(end, |c| c + COVER_WAIT)), d);
                waited += real.elapsed();
            }
        }
    };
    // In a window the loop counts its rounds and the page runs on its thread; this call ends the step (its own round counts in the
    // next step).
    let mut cpu_ns = thread_cpu_ns().saturating_sub(cpu0);
    if let (true, Ok((t, c))) = (opt.window, host.run(|p| (std::mem::take(&mut p.ticks), thread_cpu_ns()))) {
        ticks.merge(t);
        cpu_ns = c.saturating_sub(*window_cpu);
        *window_cpu = c;
    }
    rep.ticks.merge(ticks);
    let first = rep.net.len();
    rep.net.extend(net.log().expect("with_client sets it").take().into_iter().map(|r| (step.line, r)));
    hist.feed(rep.logs[log0..].iter().map(|(_, l)| l.clone()), rep.net[net_at..].iter().map(|(_, r)| r.clone()));
    // A failed step names the network failures of this step, and of the document that loads since the last `open`, `goto` or
    // `reload`: the page only sees `Failed to fetch`.
    let result = result.map_err(|f| {
        let causes: Vec<String> = rep.net[first.min(*nav_first)..].iter().filter_map(|(_, r)| Some(format!("{}: {}", safe_url(&r.url), r.error.as_ref()?))).take(3).collect();
        if causes.is_empty() { f } else { Fail { message: format!("{} (network failures: {})", f.message, causes.join("; ")), ..f } }
    });
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let ok = result.is_ok();
    if ok && bundle.is_some()
        && let Ok(Some((status, ready))) = host.run(|p| {
            let status = p.http_status();
            (!p.loading() && p.browser().is_some()).then(|| (status, p.idle().is_ok()))
        })
    {
        *bundle = Some(serde_json::json!({ "line": step.line, "http_status": status, "ready": ready }));
    }
    let note = result.as_ref().ok().cloned().flatten();
    let cpu_ms = cpu_ns as f64 / 1e6;
    let net_ms = bare_net::trace::blocked_us().saturating_sub(net0) as f64 / 1000.0;
    rep.steps.push(StepOut { line: step.line, text: step.text.clone(), ok, ms: ms(t0.elapsed()), busy_ms: ms(busy), waited_ms: ms(waited), tries, cpu_ms, net_ms, ticks, note });
    if opt.progress {
        let s = rep.steps.last().expect("pushed");
        let what = match &result {
            Ok(_) => "ok".to_string(),
            Err(f) => format!("FAIL {}: {}", f.kind, f.message),
        };
        let longest = s.ticks.max.as_secs_f64() * 1000.0;
        eprintln!("{}", red.clean(&format!("L{} {} {what} ({:.0} ms, {} tries, longest tick {longest:.1} ms)", s.line, s.text, s.ms, s.tries)));
    }
    if let Err(f) = result {
        rep.ok = false;
        let shot = opt.out.as_ref().filter(|_| f.kind != "cancelled" && *fail_shot).and_then(|dir| {
            let ws = red.clone();
            let canvas = host.run(move |p| shown(p, &ws).then(|| p.capture())).ok()?;
            Some(match canvas {
                Some(c) => save(&c, dir, &format!("fail-L{}", step.line)),
                None => "withheld: a secret is on the page".to_string(),
            })
        });
        rep.failure = Some((step.line, f, shot));
        return false;
    }
        true
    }

    /// The report so far, with the cookie jar of the page. The page stays open.
    pub fn report(&mut self) -> &Report {
        self.rep.cookies = self.host.run(|p| p.storage().map(|s| dump(&s.jar().lock().unwrap_or_else(|e| e.into_inner())))).ok().flatten().unwrap_or_default();
        self.rep.ms = self.start.elapsed().as_secs_f64() * 1000.0;
        &self.rep
    }

    /// Run the tasks of the page that are due (`Page::tick`), as a browser runs a tab while nobody acts. Gives when the next task is
    /// due. A page in a window runs on its own thread, so this does nothing for it.
    pub fn tick(&mut self) -> Option<Instant> {
        let _context = bare_observe::process::enter(bare_observe::Ids { session: self.observe_id, ..Default::default() });
        let rest = self.awake.elapsed() >= REST_AFTER;
        match &mut self.host {
            Host::Local(p) => {
                p.rest(rest);
                p.tick().1
            }
            _ => None,
        }
    }

    /// A call of the caller starts or ends: the page runs at full speed from now until `REST_AFTER` later (`Page::rest`).
    pub fn wake(&mut self) {
        self.awake = Instant::now();
        if let Host::Local(p) = &mut self.host {
            p.rest(false);
        }
    }

    /// Move out the steps, logs, network records and failure so far, and start a new part of the report. The page stays open. A caller
    /// that sends steps one call at a time gives each call its own report, and the session does not keep old records.
    pub fn drain(&mut self) -> Report {
        self.report();
        let ok = std::mem::replace(&mut self.rep.ok, true);
        let r = &mut self.rep;
        Report { ok, steps: std::mem::take(&mut r.steps), failure: r.failure.take(), logs: std::mem::take(&mut r.logs), net: std::mem::take(&mut r.net), ms: r.ms, window: r.window, ticks: std::mem::take(&mut r.ticks), cookies: std::mem::take(&mut r.cookies) }
    }

    /// Close the page (and its window) and give the report. The page first hears that it is hidden, and the requests of its handlers
    /// get up to 2 s (`Page::hide`).
    pub fn finish(mut self) -> Report {
        // The last document of a journey runs to its `load` event (Playwright's `goto` default), as a user who stays on the page waits for it.
        // A step ends at its own condition and does not wait. The bound is a stop for a hang: no journey reaches it.
        let _ = self.host.run(|p| p.wait_load(END_LOAD_WAIT));
        self.settle_pictures();
        let _ = self.host.run(|p| p.hide(Duration::from_secs(2)));
        self.report();
        // A recording or a replay (`bare_net::replay`) is a benchmark: let the pictures that still load and decode finish, so that each run does the same work.
        // The page stays until then: a request that waits for a worker is not sent once its page is gone, and a busy machine would drop it at random.
        let drained = Instant::now();
        if bare_net::replay::Tape::from_env().is_some() {
            self.net.drain(Duration::from_secs(30));
        }
        let drained = drained.elapsed();
        drop(self.host);
        self.rep.ms = (self.start.elapsed() - drained).as_secs_f64() * 1000.0;
        self.rep
    }
}

impl Session {
    /// Close the page in the background: the caller keeps the `Closing` and calls its `tick` while it does other work. It ends as `finish` does
    /// (up to `END_LOAD_WAIT` for `load`, `hide`, up to 2 s for the requests of its handlers), but never blocks. `Err(self)`: the work of `finish` stays in
    /// `finish` for a page in a window (its own thread), and for a benchmark (a tape, or the virtual clock), which counts that work.
    pub fn close_later(self) -> Result<Closing, Session> {
        if !matches!(self.host, Host::Local(_)) || bare_net::replay::Tape::from_env().is_some() || bare_net::vclock::on() {
            return Err(self);
        }
        Ok(Closing { end: Instant::now() + END_LOAD_WAIT, hide: None, s: self })
    }
}

/// A session that closes in the background (`Session::close_later`). Its profile saves when it drops, as after `finish`.
pub struct Closing {
    s: Session,
    /// When the wait for `load` ends.
    end: Instant,
    /// Set when the page was hidden: the start of the wait for the requests of the handlers (`Page::hide_start`). `Some(None)`: nothing to wait for.
    hide: Option<Option<(Instant, Instant)>>,
}

impl Closing {
    /// Run the work that is due. Gives when to call again, or `None` when the page is closed: drop `self` then.
    pub fn tick(&mut self) -> Option<Instant> {
        let _context = bare_observe::process::enter(bare_observe::Ids { session: self.s.observe_id, ..Default::default() });
        let Host::Local(p) = &mut self.s.host else { return None };
        let wait = match self.hide {
            Some(w) => w,
            None => match p.load_step(self.end) {
                Err(None) => return Some(Instant::now()),
                Err(Some(next)) => return Some(next),
                Ok(_) => *self.hide.insert(p.hide_start()),
            },
        };
        if !p.hide_waits(wait?, Duration::from_secs(2)) {
            return None;
        }
        let now = Instant::now();
        let (ran, next) = p.tick();
        if ran { Some(now) } else { next.map(|n| n.min(now + Duration::from_millis(5))) }
    }

    /// Stop the wait for `load`: the page is hidden at the next `tick`. For a process that ends: nobody reads what a late script does, but
    /// the beacons of the page must still go out.
    pub fn hurry(&mut self) {
        self.end = Instant::now();
    }

    /// Close now: the rest of the waits, up to their bounds, on this thread.
    pub fn finish(mut self) {
        while let Some(at) = self.tick() {
            if let Host::Local(p) = &mut self.s.host {
                p.nap(Some(at), Duration::ZERO, Duration::from_millis(5));
            }
        }
    }
}

/// Run the steps in order until one fails. `red` gets the secrets that the steps type into password fields.
pub fn run(steps: &[Step], opt: &Options, red: &mut Redactor) -> Report {
    run_in(steps, opt, red, None)
}

/// `run` that starts from `profile` and saves to it (`Session::use_profile`).
pub fn run_in(steps: &[Step], opt: &Options, red: &mut Redactor, profile: Option<Profile>) -> Report {
    run_in_with_bundle(steps, opt, red, profile, None)
}

pub fn run_in_with_bundle(
    steps: &[Step],
    opt: &Options,
    red: &mut Redactor,
    profile: Option<Profile>,
    bundle: Option<(&std::path::Path, Option<&std::path::Path>)>,
) -> Report {
    // A run with a disk profile keeps its logins between runs already: it shares the HTTP disk cache too. Other runs repeat exactly.
    let mut s = Session::with_client(opt, if profile.is_some() { disk_client() } else { bare_net::http::Client::new() });
    s.track_step_events(steps, opt);
    if bundle.is_some() { s.enable_failure_bundle(); }
    if let Some(p) = profile {
        s.use_profile(p);
    }
    for step in steps {
        if !s.step(step, opt, red) {
            break;
        }
    }
    match bundle {
        Some((dir, tape)) => s.finish_with_bundle(dir, tape),
        None => s.finish(),
    }
}

/// The jar for the result: the names and the flags of each cookie. A value never goes in (a cookie is a credential).
fn dump(j: &bare_net::cookie::Jar) -> Vec<CookieOut> {
    use bare_net::cookie::SameSite;
    j.list()
        .into_iter()
        .map(|c| CookieOut {
            name: c.name.clone(),
            domain: c.domain.clone(),
            host_only: c.host_only,
            path: c.path.clone(),
            secure: c.secure,
            http_only: c.http_only,
            same_site: match c.same_site {
                SameSite::Unset => "unset",
                SameSite::None => "none",
                SameSite::Lax => "lax",
                SameSite::Strict => "strict",
            },
            session: c.expires.is_none(),
        })
        .collect()
}

/// Make the options create a file that only the owner can read (mode 0600 on Unix; elsewhere the default). It is here because
/// `tools/portable_check.sh` allows OS code in this file only.
pub(crate) fn private(o: &mut std::fs::OpenOptions) {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(o, 0o600);
    #[cfg(not(unix))]
    let _ = o;
}

/// Create a new directory accessible to its owner only on Unix.
pub fn private_dir(path: &std::path::Path) -> std::io::Result<()> {
    let mut dir = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
    dir.create(path)
}

/// The CPU time of this thread in nanoseconds, from `/proc/thread-self/schedstat` (0 where it cannot be read).
fn thread_cpu_ns() -> u64 {
    std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|s| s.split(' ').next()?.parse().ok()).unwrap_or(0)
}

/// The failure of a `shot` that waits for web fonts. A page that never rests asks for them at the first layout, which can be the end of the
/// step. So this wait can go past the limit of the step, by `bare::fonts::WAIT` at most: `Page::fonts_pending` ends it.
const FONTS: &str = "fonts are loading";

/// How long an action waits for a cover to go (a spinner, a backdrop that fades) before it fails as `covered`. A cover that stays (a cookie
/// banner) is for the caller to close, so it must not cost the whole time limit.
const COVER_WAIT: Duration = Duration::from_secs(1);

/// How long a navigation waits for two looks with no task once the page is ready (document in, `load` run, no request). A page with a
/// timer that always runs never gives two such looks; it was held to the time limit of the step.
const IDLE_GRACE: Duration = Duration::from_millis(150);

/// How long a `shot` waits for a page whose scripts keep changing it (an entrance animation ends in this time; a counter never does).
/// A shot of the window ends sooner when the changes do not show there.
const MOVING_GRACE: Duration = Duration::from_secs(1);

/// How long a navigation waits after `load` for the requests that the page started after it. A page that is idle sooner ends sooner.
const LOAD_GRACE: Duration = Duration::from_millis(50);

/// How long the end of a journey waits for the last document to reach `load` (`Session::finish`). Page time: on the benchmark clock it is virtual.
const END_LOAD_WAIT: Duration = Duration::from_secs(5);

/// How long after the last call of the caller the animation loops of a page still run at full speed (`Session::tick`).
const REST_AFTER: Duration = Duration::from_secs(2);

/// The most pixels tall that a screenshot is.
const SHOT_MAX: u32 = 8000;

/// The part of `c` under `b`, clipped to the canvas.
fn crop(c: Canvas<'static>, b: (f32, f32, f32, f32)) -> Canvas<'static> {
    let (bx, by, bw, bh) = b;
    let (w, h) = (c.width as i64, c.height as i64);
    let x0 = (bx.floor() as i64).clamp(0, w);
    let y0 = (by.floor() as i64).clamp(0, h);
    let x1 = ((bx + bw).ceil() as i64).clamp(x0, w);
    let y1 = ((by + bh).ceil() as i64).clamp(y0, h);
    let src = c.pixels.into_vec();
    let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for y in y0..y1 {
        out.extend_from_slice(&src[(y * w + x0) as usize..(y * w + x1) as usize]);
    }
    Canvas::from_vec((x1 - x0) as u32, (y1 - y0) as u32, out)
}

fn save(c: &Canvas, dir: &std::path::Path, name: &str) -> String {
    let path = dir.join(format!("{name}.png"));
    match bare_paint::png::write_file(c, &path) {
        Ok(()) => path.display().to_string(),
        Err(e) => format!("not written: {e}"),
    }
}

/// May the page be captured: no secret in its text or in a field that is not a password field?
fn shown(p: &mut Page, red: &Redactor) -> bool {
    let fields = p.query_all("input, textarea").unwrap_or_default();
    for h in fields {
        if !p.is_password(h) && p.value(h).is_some_and(|v| red.hits(&v)) {
            return false;
        }
    }
    p.inspect(|doc, _| {
        let mut stack = vec![doc.root()];
        while let Some(n) = stack.pop() {
            if let bare_html::dom::NodeData::Text(span) = doc.data(n)
                && red.hits(doc.text(*span))
            {
                return false;
            }
            stack.extend(doc.children(n));
            stack.extend(doc.shadow_root(n));
        }
        true
    })
    .unwrap_or(true)
}

/// The URL for a message: no fragment (it can hold a token), and the value of a query parameter hidden when its name looks secret.
pub fn safe_url(u: &str) -> String {
    let u = u.split('#').next().unwrap_or("");
    // A `data:` URL holds its page: show the type and the size, not the payload.
    if u.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) {
        let (head, body) = u[5..].split_once(',').unwrap_or((&u[5..], ""));
        return format!("data:{},…({} bytes)", head.chars().take(60).collect::<String>(), body.len());
    }
    let Some((path, q)) = u.split_once('?') else { return u.to_string() };
    let secret = |k: &str| {
        let k = k.to_ascii_lowercase();
        ["token", "key", "code", "password", "secret", "auth", "session", "sig"].iter().any(|w| k.contains(w))
    };
    let pairs: Vec<String> = q.split('&').map(|kv| match kv.split_once('=') {
        Some((k, _)) if secret(k) => format!("{k}=…"),
        _ => kv.to_string(),
    }).collect();
    format!("{path}?{}", pairs.join("&"))
}

/// The most characters of an `eval` value; a longer value is cut, with its full length.
const EVAL_MAX: usize = 4000;

/// True when `code` holds the word `await`.
fn has_await(code: &str) -> bool {
    let id = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    code.match_indices("await").any(|(i, w)| !code[..i].chars().next_back().is_some_and(id) && !code[i + w.len()..].chars().next().is_some_and(id))
}

fn short(s: &str) -> String {
    let s = locate::norm(s);
    if s.chars().count() > 120 { s.chars().take(120).collect::<String>() + "…" } else { s }
}

/// The elements of `loc`, with a ref resolved from the memo.
fn found_in(p: &mut Page, m: &mut Memo, loc: &Locator) -> Result<locate::Found, Try> {
    if let Locator::Ref(r) = loc {
        let h = m.refs.get(*r, p.generation()).map_err(|e| Try::Stop(fail("stale_ref", e)))?;
        let shown = if p.connected(h) && p.visible_box(h).is_ok() { vec![h] } else { vec![] };
        return Ok(locate::Found { hidden: usize::from(shown.is_empty()), shown });
    }
    m.find(p, loc).map_err(|e| Try::Again(fail("page", e)))
}

/// The one element that `loc` names now.
fn one(p: &mut Page, m: &mut Memo, loc: &Locator) -> Result<Handle, Try> {
    if let Locator::Ref(r) = loc {
        let h = m.refs.get(*r, p.generation()).map_err(|e| Try::Stop(fail("stale_ref", e)))?;
        if !p.connected(h) {
            return Err(Try::Stop(fail("detached", format!("{loc} ({}) left the document: take a new snapshot", p.describe(h)))));
        }
        return Ok(h);
    }
    let found = m.find(p, loc).map_err(|e| if e.contains("not valid") { Try::Stop(fail("not_found", e)) } else { Try::Again(fail("page", e)) })?;
    let key = loc.to_string();
    match found.shown.as_slice() {
        [h] => {
            m.seen.insert(key, *h);
            Ok(*h)
        }
        [] => Err(match m.seen.get(&key) {
            Some(&old) if old.doc == p.generation() && !p.connected(old) => Try::Again(fail("detached", format!("{loc} matched {} before; it left the document", p.describe(old)))),
            _ if found.hidden > 0 => Try::Again(fail("hidden", format!("{loc}: {} element(s) match, none is rendered (display: none, visibility: hidden or aria-hidden)", found.hidden))),
            // A rendered element with a near name: the locator is wrong, so waiting would not help.
            _ => match m.near(p, loc) {
                Some((near, true)) => Try::Stop(fail("not_found", format!("no element matches {loc}; {near}"))),
                Some((near, false)) => Try::Again(fail("not_found", format!("no element matches {loc}; {near}"))),
                None => Try::Again(fail("not_found", format!("no element matches {loc}"))),
            },
        }),
        many => {
            // A hidden twin does not make the target ambiguous: with exactly one rendered match, that one is meant.
            let seen: Vec<Handle> = many.iter().copied().filter(|&h| p.visible_box(h).is_ok()).collect();
            if let [h] = seen[..] {
                m.seen.insert(key, h);
                return Ok(h);
            }
            let list: Vec<String> = many.iter().take(5).map(|&h| p.describe(h)).collect();
            Err(Try::Stop(fail("duplicate", format!("{loc} matches {} elements: {}{}; add nth=0 for the first, or use a ref", many.len(), list.join(", "), if many.len() > 5 { ", …" } else { "" }))))
        }
    }
}

/// `one`, or the text field that has the focus when the element that `loc` named before left the document (`Page::replaced`). A page that
/// swaps its search field (Wikipedia) leaves the old locator with no match; a person's keys go to the new field. Only for the steps that
/// send keys (`type`, `press`): a click, a select, a check or an upload on a field that is gone must fail.
fn one_or_replaced(p: &mut Page, m: &mut Memo, loc: &Locator) -> Result<Handle, Try> {
    let err = match one(p, m, loc) {
        Ok(h) => return Ok(h),
        Err(e) => e,
    };
    let old = match loc {
        Locator::Ref(r) => m.refs.get(*r, p.generation()).ok(),
        _ => m.seen.get(&loc.to_string()).copied().filter(|h| h.doc == p.generation()),
    };
    old.and_then(|h| p.replaced(h)).ok_or(err)
}

fn refused(p: &mut Page, h: Handle, r: Refusal) -> Try {
    let what = p.describe(h);
    match r {
        Refusal::Detached => Try::Again(fail("detached", format!("{what} left the document"))),
        Refusal::Hidden(why) => Try::Again(fail("hidden", format!("{what} is hidden: {why}"))),
        Refusal::Disabled if !p.disabled_control(h) => Try::Again(fail("disabled", format!("{what} is aria-disabled (force acts on it anyway)"))),
        Refusal::Disabled => Try::Again(fail("disabled", format!("{what} is disabled"))),
        Refusal::Covered { by, top, at } => {
            let note = top.map(|t| format!("; {}", p.cover_layout(h, t))).unwrap_or_default();
            let by = top.and_then(|t| locate::cover(p, h, t)).unwrap_or(by);
            Try::Again(fail("covered", format!("{what} is covered by {by} at ({}, {}){note}", at.0, at.1)))
        }
        Refusal::NotEditable => Try::Stop(fail("not_editable", format!("{what} is not a text field"))),
        Refusal::NoFocus => Try::Stop(fail("no_focus", format!("{what} did not take the focus after the click"))),
        Refusal::NoPage(e) => Try::Again(fail("page", e)),
        Refusal::Wrong(kind, why) => Try::Stop(fail(kind, why)),
    }
}

/// What one look at a page that a navigation started tells.
struct Look {
    /// A task ran in this look; when the next one is due.
    ran: bool,
    next: Option<Instant>,
    /// `Ok`: loaded, and nothing waits. `Err`: the requests that wait.
    idle: Result<(), usize>,
    /// The document is in and `load` ran. Requests that started after `load` can still wait.
    loaded: bool,
    /// The document did not load, or the page stopped.
    fail: Option<Fail>,
    /// Why the page stopped for good (a script made a fatal error), if it did: it cannot get ready any more.
    stopped: Option<String>,
    /// The number of the document (`Page::generation`).
    doc: usize,
    status: u16,
    url: String,
    /// Only read for an error status.
    title: String,
    /// The start of the text of the body (`body_text`): empty when the page shows nothing. Only read when the page is idle or `at_end`.
    text: String,
    /// What holds the page, as `waits` says it. Only read when the page is not idle at `at_end`.
    waits: String,
    logs: Vec<Log>,
}

/// The text of the page for a person, white space collapsed: no script, no style, and the shadow trees of components. A control or a picture counts as
/// content. It stops after about `max` characters, so 1 asks only if the page shows anything. It reads the tree and runs no script: a page is asked at each look.
pub(crate) fn body_text(p: &mut Page, max: usize) -> String {
    use bare_html::dom::NodeData;
    let Some(b) = p.browser() else { return String::new() };
    let doc = b.document();
    let doc = doc.borrow();
    let html = doc.children(doc.root()).find(|&n| matches!(doc.data(n), NodeData::Element { .. }));
    let Some(html) = html else { return String::new() };
    let body = doc.children(html).find(|&n| doc.is_html(n, "body") || doc.is_html(n, "frameset")).unwrap_or(html);
    fn add(out: &mut String, word: &str) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    let (mut out, mut open) = (String::new(), vec![doc.children(body)]);
    while out.len() < max && let Some(nodes) = open.last_mut() {
        let Some(n) = nodes.next() else {
            open.pop();
            continue;
        };
        match doc.data(n) {
            // A byte order mark is white space too, as in script.
            NodeData::Text(t) => {
                for word in doc.text(*t).split(|c: char| c.is_whitespace() || c == '\u{feff}').filter(|w| !w.is_empty()) {
                    add(&mut out, word);
                    if out.len() >= max {
                        break;
                    }
                }
            }
            NodeData::Element { .. } => match doc.element_name(n) {
                "script" | "style" | "noscript" | "template" => {}
                name => {
                    if matches!(name, "img" | "input" | "textarea" | "select" | "button" | "canvas" | "svg" | "video" | "iframe") {
                        add(&mut out, &format!("[{name}]"));
                    }
                    open.extend(doc.shadow_root(n).map(|r| doc.children(r)));
                    open.push(doc.children(n));
                }
            },
            _ => {}
        }
    }
    out
}

/// One look: run the tasks that are due, then ask if the page is ready.
fn ready(p: &mut Page, at_end: bool) -> Look {
    let (ran, next) = p.tick();
    let idle = p.idle();
    let loaded = !p.loading() && p.browser().is_some_and(|b| b.loaded());
    let fail = p.load_error().map(|why| fail("page", format!("the document did not load: {why}")));
    let stopped = p.stopped();
    bare_observe::process::emit("driver", "readiness", || {
        use bare_observe::{Field, Scalar::Bool};
        [Field("idle", Bool(idle.is_ok())), Field("stopped", Bool(stopped.is_some())), Field("load_failed", Bool(fail.is_some())), Field("at_end", Bool(at_end))]
    });
    let (status, url) = (p.http_status(), p.url().unwrap_or_default());
    let (mut title, mut text) = (String::new(), String::new());
    if idle.is_ok() || loaded || at_end || stopped.is_some() {
        // Only the report of an error status shows them.
        let report = status >= 400;
        title = if report { p.title() } else { String::new() };
        text = body_text(p, if report { 200 } else { 1 });
    }
    let waits = if at_end && idle.is_err() { waits(&p.pending()) } else { String::new() };
    Look { ran, next, idle, loaded, fail, stopped, doc: p.generation(), status, url: safe_url(&url), title, text, waits, logs: p.take_logs() }
}

/// Wait until the page is ready, by the rule of `ready`: the document is in, `load` ran, nothing waits and no picture loads, on two looks
/// in a row. Stops at `end`. Gives a `not ready` note when it stopped before, and the logs of the page that the looks took. `window`: the
/// picture is of the window only, so what moves outside the window is not waited for.
fn settle(p: &mut Page, end: Instant, window: bool) -> (Option<String>, Vec<Log>) {
    let (t0, mut calm, mut logs) = (Instant::now(), 0u8, Vec::new());
    // When a look first found the page quiet, when its document last changed after that, and the revisions of that change. A page whose
    // timers always run is ready `IDLE_GRACE` after the last change, and `MOVING_GRACE` after the first quiet look at the latest.
    let mut quiet_since: Option<(Instant, Instant, (u64, u64))> = None;
    // `window`, once a quiet page changed: when its window was last painted, a hash of those pixels, and how often it was painted.
    let mut seen_window: Option<(Instant, u64, u8)> = None;
    let note = loop {
        let at_end = bare_net::vclock::instant() >= end;
        let r = ready(p, at_end);
        let ms = t0.elapsed().as_millis();
        logs.extend(r.logs);
        // A document that did not load is not waited for: the picture shows what there is.
        if r.fail.is_some() {
            break None;
        }
        if r.stopped.is_some() {
            break Some(format!("not ready: the page stopped after {ms} ms ({}), body {}", r.stopped.as_deref().unwrap_or(""), if r.text.is_empty() { "empty" } else { "has content" }));
        }
        let quiet = r.idle.is_ok() && !p.images_pending() && !p.fonts_pending();
        if quiet && !r.text.is_empty() {
            calm = if r.ran { 0 } else { calm + 1 };
            let (now, seen) = (bare_net::vclock::instant(), (p.revision(), p.text_revision()));
            // A page that moved for the whole `MOVING_GRACE` before this call had its wait.
            let (first, last, rev) = quiet_since.get_or_insert((p.moving_since().unwrap_or(now), now, seen));
            if *rev != seen {
                (*last, *rev) = (now, seen);
            }
            if calm >= 2 || now >= *last + IDLE_GRACE || now >= *first + MOVING_GRACE {
                break None;
            }
            // Scripts change the page. The picture is ready when the window shows the same pixels `IDLE_GRACE` later. It is painted 3 times
            // at most: a window that still moves then gets the whole `MOVING_GRACE`.
            if window && *last > *first && seen_window.is_none_or(|(at, _, n)| n < 3 && now >= at + IDLE_GRACE) {
                let hash = p.capture().pixels.iter().fold(0u64, |h, &px| (h ^ u64::from(px)).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29));
                if seen_window.is_some_and(|(_, old, _)| old == hash) {
                    break None;
                }
                seen_window = Some((now, hash, seen_window.map_or(1, |s| s.2 + 1)));
            }
        } else if quiet && !r.ran && r.next.is_none() {
            // Empty and nothing can change it: no task, no request, no timer.
            break Some(format!("not ready: body empty after {ms} ms, 0 requests pending"));
        } else {
            (calm, quiet_since, seen_window) = (0, None, None);
            if at_end {
                break Some(format!("not ready: {} after {ms} ms, {}", if r.text.is_empty() { "body empty" } else { "still loading" }, if r.waits.is_empty() { waits(&p.pending()) } else { r.waits }));
            }
        }
        if !r.ran {
            if r.idle.is_err() {
                p.look_ahead();
            }
            p.nap(r.next, Duration::from_millis(5), Duration::from_millis(20));
        }
    };
    (note, logs)
}

/// What holds a page that is not ready, for the `not ready` note: the number of requests, then up to 2 of the things that hold it,
/// the oldest first. For example `1 request pending: fetch GET https://x/api (19.4 s)`.
fn waits(all: &[bare::page::Waiting]) -> String {
    let held: Vec<&bare::page::Waiting> = all.iter().filter(|w| w.holds).collect();
    let n = held.iter().filter(|w| !w.url.is_empty()).count();
    let mut out = format!("{n} request{} pending", if n == 1 { "" } else { "s" });
    if !held.is_empty() {
        let named: Vec<String> = held.iter().take(2).map(|w| crate::diag::waiting(w)).collect();
        out += &format!(": {}", named.join(", "));
        if held.len() > 2 {
            out += &format!(", {} more", held.len() - 2);
        }
    }
    out
}

/// One try of a step, on the page thread.
/// The locator of an action that looks at an element, if it has one.
fn locator_of(a: &mut Action) -> Option<&mut Locator> {
    match a {
        Action::Click(l) | Action::Type(l, _) | Action::Fill(l, ..) | Action::Select(l, _) | Action::Check(l, _) | Action::Hover(l) | Action::DblClick(l) | Action::Upload(l, _) => Some(l),
        Action::Press(Some(l), _) | Action::Scroll(Some(l), _) => Some(l),
        Action::Expect(Check::El(l, _)) => Some(l),
        _ => None,
    }
}

/// The frame that an action is for, and the action to run there: a `frame=f1` locator (with that part taken off), or a ref that a frame holds.
/// `None`: the action is for the top page.
fn frame_action(p: &mut Page, m: &Memo, a: &Action) -> Option<(Vec<u32>, Action)> {
    let mut inner = a.clone();
    let loc = locator_of(&mut inner)?;
    match loc {
        Locator::Frame(path, l) => {
            let path = path.clone();
            *loc = (**l).clone();
            Some((path, inner))
        }
        Locator::Ref(r) => {
            let path = crate::snap::frame_of(p, &m.refs, None, Some(*r)).ok().filter(|path| !path.is_empty())?;
            Some((path, inner))
        }
        _ => None,
    }
}

/// Run `f` on the page of a frame with the refs of that frame in the memo. A frame with no page that runs (it loads) is a miss that waits.
fn in_frames(p: &mut Page, m: &mut Memo, path: &[u32], f: impl FnOnce(&mut Page, &mut Memo) -> Try) -> Try {
    let mut top = std::mem::take(&mut m.refs);
    let mut f = Some(f);
    let r = crate::snap::within_path(p, &mut top, path, &mut |cp, kid| {
        std::mem::swap(&mut m.refs, kid);
        let t = f.take().expect("runs once")(cp, m);
        std::mem::swap(&mut m.refs, kid);
        t
    });
    m.refs = top;
    r.unwrap_or_else(|e| Try::Again(fail("frame", e)))
}

/// The point of the target of a pointer action in the page of its frame (`path`), moved up through each iframe to the page `p`. At each
/// level the iframe, and not a cover, must be the topmost element at the point, and the iframe scrolls into view first. The first
/// refusal is the error that a covered or hidden target of the top page gets. Done: the point is open. The page of the frame is not acted on.
fn reach(p: &mut Page, m: &mut Memo, path: &[u32], a: &Action, pt: &mut (f64, f64)) -> Try {
    let Some((&id, rest)) = path.split_first() else {
        let (Action::Click(loc) | Action::DblClick(loc) | Action::Hover(loc) | Action::Check(loc, _) | Action::Type(loc, _)) = a else { return Try::Done(None) };
        let h = match one_or_replaced(p, m, loc) {
            Ok(h) => h,
            Err(t) => return t,
        };
        return match p.actionable(h) {
            Ok(at) => {
                *pt = at;
                Try::Done(None)
            }
            Err(r) => refused(p, h, r),
        };
    };
    let t = in_frames(p, m, &[id], |cp, m| reach(cp, m, rest, a, pt));
    if !matches!(t, Try::Done(_)) {
        return t;
    }
    let Some(h) = p.frame_handle(id) else { return Try::Again(fail("frame", "the frame left the page")) };
    match p.through_frame(h, *pt) {
        Ok(at) => {
            *pt = at;
            Try::Done(None)
        }
        Err(r) => refused(p, h, r),
    }
}

fn attempt(p: &mut Page, m: &mut Memo, a: &Action, out: Option<&PathBuf>, red: &Redactor) -> Try {
    p.force_aria = m.force;
    if let Some((path, inner)) = frame_action(p, m, a) {
        // A user's pointer reaches the target through the parent: a cover in the parent, or a frame that is clipped, stops it. A `type`
        // that goes on with its keys has already clicked.
        let pointer = match &inner {
            Action::Type(..) => m.keys.is_none(),
            Action::Click(_) | Action::DblClick(_) | Action::Hover(_) | Action::Check(..) => true,
            _ => false,
        };
        if pointer && let t @ (Try::Again(_) | Try::Stop(_)) = reach(p, m, &path, &inner, &mut (0.0, 0.0)) {
            return t;
        }
        return in_frames(p, m, &path, |cp, m| attempt(cp, m, &inner, out, red));
    }
    let r = (|| -> Result<Option<String>, Try> {
        match a {
            Action::Goto(url) => p.navigate(Some(url)).map_err(|e| Try::Stop(fail("page", e)))?,
            Action::Reload => p.navigate(None).map_err(|e| Try::Stop(fail("page", e)))?,
            Action::Back => p.go(-1).map_err(|e| Try::Stop(fail("page", e)))?,
            Action::Forward => p.go(1).map_err(|e| Try::Stop(fail("page", e)))?,
            Action::Click(loc) => {
                let h = one(p, m, loc)?;
                let link = link_target(p, h);
                p.click(h).map_err(|r| refused(p, h, r))?;
                m.link = link;
            }
            Action::Type(loc, text) => {
                if m.keys.is_none() {
                    // The page may have replaced the field after an earlier `type`: the keys go to the new focused field.
                    let h = one_or_replaced(p, m, loc)?;
                    if p.is_password(h) {
                        m.typed.push(text.clone());
                    }
                    // A date or time field takes no keys: it is filled at once.
                    if p.is_date_input(h) {
                        p.fill_date(h, text).map_err(|r| refused(p, h, r))?;
                        return Ok(None);
                    }
                    // The page can put a new field in the place of `h` on the click: the keys go to that one.
                    let h = p.type_start(h, text.is_empty()).map_err(|r| refused(p, h, r))?;
                    m.keys = Some((h, text.chars().rev().collect()));
                }
                let (h, keys) = m.keys.as_mut().expect("set");
                // A field that the page replaced while it was typed (it loads its widget on focus): the keys go on in the new one.
                if !p.focused(*h)
                    && let Some(new) = p.replaced(*h)
                {
                    *h = new;
                }
                let h = *h;
                // A page script can hand the focus to another field: the keys would go there. Stop, and say where the text went.
                let lost = |p: &mut Page, done: bool| {
                    let now = p.active().map_or_else(|| "nothing".to_string(), |a| p.describe(a));
                    Try::Stop(fail("focus_lost", format!("{} lost the focus to {now} {}: the text is not all in it", p.describe(h), if done { "while it was typed" } else { "before the next key" })))
                };
                // A line feed is Enter: it can submit the form and take the field away, so a text with one is not checked.
                let watch = !text.contains('\n');
                if watch && !p.focused(h) {
                    m.keys = None;
                    return Err(lost(p, false));
                }
                if let Some(c) = keys.pop() {
                    p.type_char(c);
                }
                if watch && !p.focused(h) && p.replaced(h).is_none() {
                    m.keys = None;
                    return Err(lost(p, true));
                }
                if !keys.is_empty() {
                    return Err(Try::More);
                }
                m.keys = None;
                p.after_action();
            }
            Action::Fill(loc, text, last_key) => {
                // The rule of `type`: a field that the page replaced goes on in the new focused field.
                let h = one_or_replaced(p, m, loc)?;
                if p.is_password(h) {
                    m.typed.push(text.clone());
                }
                p.fill_text(h, text, *last_key).map_err(|r| refused(p, h, r))?;
            }
            Action::Select(loc, wanted) => {
                let h = one(p, m, loc)?;
                p.select(h, wanted).map_err(|r| refused(p, h, r))?;
            }
            Action::Check(loc, on) => {
                let h = one(p, m, loc)?;
                p.set_checked(h, *on).map_err(|r| refused(p, h, r))?;
            }
            Action::Hover(loc) => {
                let h = one(p, m, loc)?;
                p.hover(h).map_err(|r| refused(p, h, r))?;
            }
            Action::DblClick(loc) => {
                let h = one(p, m, loc)?;
                p.dblclick(h).map_err(|r| refused(p, h, r))?;
            }
            Action::Drag(from, to) => {
                let (a, b) = (one(p, m, from)?, one(p, m, to)?);
                p.drag(a, b).map_err(|r| refused(p, b, r))?;
            }
            Action::Upload(loc, paths) => {
                let h = one(p, m, loc)?;
                p.upload(h, paths).map_err(|r| refused(p, h, r))?;
            }
            Action::Press(loc, key) => {
                // The rule of `type`: when the page put a new text field in the place of the target, the key goes to that field.
                let h = match loc {
                    Some(l) => Some(one_or_replaced(p, m, l)?),
                    None => None,
                };
                let h = match h {
                    Some(h) => match p.focus(h) {
                        Ok(()) => Some(h),
                        // The focus itself made the page swap the field (it loads its widget on focus).
                        Err(r) => Some(p.replaced(h).ok_or_else(|| refused(p, h, r))?),
                    },
                    None => None,
                };
                let before = (p.generation(), p.url(), p.revision(), p.text_revision(), p.active());
                p.press(key).map_err(|e| Try::Stop(fail("not_found", e)))?;
                // A page that took the key changed (its tree, a field, the focus) or began to load another one.
                if (p.generation(), p.url(), p.revision(), p.text_revision(), p.active()) == before && !p.loading() {
                    return Ok(Some(format!("no effect: {key} changed nothing{}", h.map_or_else(String::new, |h| format!(" at {}", p.describe(h))))));
                }
            }
            Action::Scroll(loc, dy) => {
                let h = loc.as_ref().map(|l| one(p, m, l)).transpose()?;
                if !p.wheel(h, 0.0, *dy).map_err(|r| refused(p, h.expect("a refusal is about an element"), r))? {
                    return Ok(Some("nothing scrolled".into()));
                }
            }
            Action::Expect(c) => check(p, m, c)?,
            Action::CookieSet { name, value, domain, path } => cookie_set(p, name, value, domain.as_deref(), path.as_deref())?,
            Action::Shot(name) => {
                let Some(dir) = out else { return Ok(Some("no --out: not saved".into())) };
                if p.loading() {
                    return Err(Try::Again(fail("shot", "the page is loading")));
                }
                if p.images_pending() {
                    return Err(Try::Again(fail("shot", "pictures are loading")));
                }
                if p.fonts_pending() {
                    return Err(Try::Again(fail("shot", FONTS)));
                }
                if !shown(p, red) {
                    return Ok(Some("withheld: a secret is on the page".into()));
                }
                return Ok(Some(save(&p.capture(), dir, name)));
            }
            Action::SaveState(file) => {
                let st = p.storage().ok_or_else(|| Try::Stop(fail("page", "the page has no session")))?.export();
                crate::state::write(file, &st).map_err(|e| Try::Stop(fail("state", e)))?;
                let origins: std::collections::HashSet<&String> = st.local.iter().chain(&st.session).map(|(o, _)| o).collect();
                return Ok(Some(format!("saved {} cookies, {} origins", st.cookies.len(), origins.len())));
            }
            Action::Open(..) | Action::Timeout(_) | Action::ExpectEvent { .. } | Action::Route(_) | Action::Unroute(_) => unreachable!("the driver runs these"),
        }
        Ok(None)
    })();
    match r {
        Ok(note) => Try::Done(note),
        Err(t) => t,
    }
}

/// Is `h` in a link (`<a>` or `<area>` with `href`) that leads to another address of this tab? Not for a new tab (`target`), a
/// download, a `javascript:` URL, or the same address with another fragment.
fn link_target(p: &mut Page, h: Handle) -> bool {
    let Some(here) = p.url() else { return false };
    let Some(b) = p.browser() else { return false };
    let doc = b.document();
    let d = doc.borrow();
    let attr = |n, name: &str| d.find_atom(name).and_then(|a| d.attr(n, a)).map(str::to_string);
    let mut cur = Some(h.node);
    while let Some(n) = cur {
        if !d.is_foreign(n) && matches!(d.element_name(n), "a" | "area") && let Some(href) = attr(n, "href") {
            let other_tab = attr(n, "target").is_some_and(|t| !matches!(t.trim().to_ascii_lowercase().as_str(), "" | "_self" | "_top" | "_parent"));
            if other_tab || attr(n, "download").is_some() || href.trim_start().to_ascii_lowercase().starts_with("javascript:") {
                return false;
            }
            let base = |u: &str| u.split('#').next().unwrap_or("").to_string();
            // `Url::join` resolves the href against the page, as `new URL(href, location)` does in JS.
            return bare_url::Url::parse(&here).ok().and_then(|u| u.join(&href).ok()).is_some_and(|to| base(&to.to_string()) != base(&here));
        }
        cur = d.parent(n);
    }
    false
}

/// The host and the path of the page, for the jar.
fn page_at(p: &mut Page) -> Option<(String, String)> {
    let u = bare_url::Url::parse(p.url()?.split('#').next()?).ok()?;
    Some((u.host.clone(), u.path.split('?').next().unwrap_or("/").to_string()))
}

/// `cookie set`: put a cookie in the jar of the session as a response of the host would. The value is never in a message.
fn cookie_set(p: &mut Page, name: &str, value: &str, domain: Option<&str>, path: Option<&str>) -> Result<(), Try> {
    let jar = p.storage().ok_or_else(|| Try::Stop(fail("page", "the page has no session")))?.jar();
    let host = match domain {
        Some(d) => d.trim_start_matches('.').to_ascii_lowercase(),
        None => page_at(p).ok_or_else(|| Try::Stop(fail("page", "cookie set needs a page: the first step must be open")))?.0,
    };
    let text = format!("{name}={value}; Path={}", path.unwrap_or("/"));
    let at = bare_net::cookie::At { secure: true, host: &host, path: path.unwrap_or("/") };
    let mut j = jar.lock().unwrap_or_else(|e| e.into_inner());
    let now = j.now();
    j.set(&at, &text, bare_net::cookie::Via::Http { third: false }, now);
    if j.lookup(&at, name, now).is_none() {
        return Err(Try::Stop(fail("cookie", format!("the jar refused the cookie {name} for {host} (a public suffix, a bad name or a bad prefix)"))));
    }
    Ok(())
}

fn check(p: &mut Page, m: &mut Memo, c: &Check) -> Result<(), Try> {
    let no = |msg: String| Err(Try::Again(fail("expect", msg)));
    match c {
        Check::Cookie(name, state) => {
            let Some((host, path)) = page_at(p) else { return Err(Try::Again(fail("page", p.no_document()))) };
            let Some(jar) = p.storage().map(|s| s.jar()) else { return Err(Try::Stop(fail("page", "the page has no session"))) };
            let j = jar.lock().unwrap_or_else(|e| e.into_inner());
            let secure = p.url().is_some_and(|u| u.starts_with("https:")) || bare_net::cookie::loopback(&host);
            let found = j.lookup(&bare_net::cookie::At { secure, host: &host, path: &path }, name, j.now());
            // A message names the cookie and what was asked, never the value of the cookie.
            match (state, found) {
                (CookieState::Present, None) => return no(format!("no cookie {name} would go to this page")),
                (CookieState::Absent, Some(_)) => return no(format!("the cookie {name} goes to this page, and it should not")),
                (CookieState::Value(t), Some(c)) if !t.matches(&c.value) => return no(format!("the value of the cookie {name} is not {t}")),
                (CookieState::Value(t), None) => return no(format!("no cookie {name} would go to this page (expected value{t})")),
                _ => {}
            }
        }
        Check::Notification(c) => {
            let Some(b) = p.browser() else { return Err(Try::Again(fail("page", p.no_document()))) };
            if c.new {
                if b.notification_event_count() == 0 {
                    return no("no notification event that an agent did not read".into());
                }
            } else if !b.notifications().iter().any(|n| c.title.as_ref().is_none_or(|t| t.matches(&n.title)) && c.body.as_ref().is_none_or(|t| t.matches(&n.body))) {
                let want = [c.title.as_ref().map(|t| format!("title{t}")), c.body.as_ref().map(|t| format!("body{t}"))].into_iter().flatten().collect::<Vec<_>>().join(" ");
                return no(format!("no live notification {want}").trim_end().to_string());
            }
        }
        Check::Url(t) => {
            let url = p.url().unwrap_or_default();
            if !t.matches(&url) {
                return no(format!("expected url{t}, the URL is {}", safe_url(&url)));
            }
        }
        Check::Title(t) => {
            let title = locate::title(p).unwrap_or_default();
            if !t.matches(&title) {
                return no(format!("expected title{t}, the title is {:?}", short(&title)));
            }
        }
        Check::Js(code) => {
            if p.browser().is_none() {
                return Err(Try::Again(fail("page", p.no_document())));
            }
            let now = bare_net::vclock::instant();
            let last = m.js.as_ref().filter(|j| j.code == *code);
            if let Some(j) = last.filter(|j| now < j.next) {
                m.js_next = Some(j.next);
                return Err(Try::Again(j.fail.clone()));
            }
            let (first, start) = (last.map_or(now, |j| j.first), Instant::now());
            let b = p.browser().expect("checked");
            let r = b.script_true(&format!("!!({code}\n)"));
            p.touched();
            let f = match r {
                Ok(true) => {
                    m.js = None;
                    return Ok(());
                }
                Ok(false) => fail("expect", format!("the script gave false: {code}")),
                Err(e) => {
                    let t = p.browser().expect("checked").fault_text(&e);
                    fail("expect", format!("the script threw: {}", short(&t)))
                }
            };
            // The next run comes after an eighth of the time that the step waits already, so the step sees the page at most that much late.
            // It comes after 4 times the cost of this run at least, so the checks take a fifth of the time at most.
            let rest = ((now - first) / 8).max(start.elapsed() * 4).clamp(Duration::from_millis(1), JS_CHECK_EVERY);
            m.js = Some(JsCheck { code: code.clone(), first, next: bare_net::vclock::instant() + rest, fail: f.clone() });
            return Err(Try::Again(f));
        }
        Check::El(loc, State::Hidden) => {
            let found = found_in(p, m, loc)?;
            let shown: Vec<Handle> = found.shown.into_iter().filter(|&h| p.visible_box(h).is_ok()).collect();
            if let Some(&h) = shown.first() {
                return no(format!("expected {loc} hidden, {} is rendered", p.describe(h)));
            }
        }
        Check::El(loc, State::Count(n)) => {
            let found = found_in(p, m, loc)?;
            if found.shown.len() != *n {
                return no(format!("expected {n} of {loc}, found {}", found.shown.len()));
            }
        }
        Check::El(loc, state) => {
            let h = one(p, m, loc)?;
            let what = p.describe(h);
            let (good, got) = match state {
                State::Visible => match p.visible_box(h) {
                    Ok(_) => (true, String::new()),
                    Err(Refusal::Hidden(why)) => (false, format!("hidden: {why}")),
                    Err(r) => return Err(refused(p, h, r)),
                },
                State::Enabled => (!p.disabled(h), "disabled".into()),
                State::Disabled => (p.disabled(h), "enabled".into()),
                State::Checked => (p.checked(h), "unchecked".into()),
                State::Unchecked => (!p.checked(h), "checked".into()),
                State::Focused => (p.focused(h), "not focused".into()),
                State::Text(t) => {
                    let s = locate::text(p, h).unwrap_or_default();
                    (t.matches(&s), format!("its text is {:?}", short(&s)))
                }
                State::Value(t) => {
                    let s = p.value(h).unwrap_or_default();
                    (t.matches(&s), format!("its value is {:?}", short(&s)))
                }
                State::Hidden | State::Count(_) => unreachable!("above"),
            };
            if !good {
                return no(format!("expected {loc} {}: {what} is {got}", state_name(state)));
            }
        }
    }
    Ok(())
}

fn state_name(s: &State) -> String {
    match s {
        State::Visible => "visible".into(),
        State::Hidden => "hidden".into(),
        State::Enabled => "enabled".into(),
        State::Disabled => "disabled".into(),
        State::Checked => "checked".into(),
        State::Unchecked => "unchecked".into(),
        State::Focused => "focused".into(),
        State::Count(n) => format!("count {n}"),
        State::Text(t) => format!("text{t}"),
        State::Value(t) => format!("value{t}"),
    }
}

/// A JSON string.
fn q(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The fields of `t` for a JSON object.
fn ticks_json(t: &Ticks) -> String {
    format!("\"ticks\":{},\"tick_max_ms\":{:.1},\"ticks_over_16\":{},\"ticks_over_50\":{}", t.n, t.max.as_secs_f64() * 1000.0, t.over_16, t.over_50)
}

impl Report {
    /// The result as JSON. Each text goes through `red` here, so a secret learned late is also hidden in the earlier records.
    pub fn json(&self, red: &Redactor) -> String {
        let s = |t: &str| q(&red.clean(t));
        let steps: Vec<String> = self
            .steps
            .iter()
            .map(|x| {
                format!(
                    "{{\"line\":{},\"step\":{},\"ok\":{},\"ms\":{:.1},\"busy_ms\":{:.1},\"waited_ms\":{:.1},\"cpu_ms\":{:.1},\"net_ms\":{:.1},\"tries\":{},{}{}}}",
                    x.line,
                    s(&x.text),
                    x.ok,
                    x.ms,
                    x.busy_ms,
                    x.waited_ms,
                    x.cpu_ms,
                    x.net_ms,
                    x.tries,
                    ticks_json(&x.ticks),
                    x.note.as_ref().map_or(String::new(), |n| format!(",\"note\":{}", s(n)))
                )
            })
            .collect();
        let failure = self.failure.as_ref().map_or("null".to_string(), |(line, f, shot)| {
            format!("{{\"line\":{line},\"kind\":{},\"message\":{},\"capture\":{}}}", q(f.kind), s(&f.message), shot.as_ref().map_or("null".into(), |c| s(c)))
        });
        let logs: Vec<String> = self.logs.iter().map(|(line, l)| format!("{{\"line\":{line},\"level\":{},\"text\":{}}}", q(l.level), s(&l.text))).collect();
        let net: Vec<String> = self
            .net
            .iter()
            .map(|(line, r)| {
                format!(
                    "{{\"line\":{line},\"url\":{},\"status\":{},\"bytes\":{},\"ms\":{:.1},\"at_ms\":{:.1},\"phases_ms\":[{:.1},{:.1},{:.1},{:.1},{:.1},{:.1}],\"reused\":{},\"h2\":{}{}{}}}",
                    s(&r.url),
                    r.status,
                    r.bytes,
                    (r.wait + r.dns + r.tcp + r.tls + r.ttfb + r.body) as f64 / 1000.0,
                    r.at as f64 / 1000.0,
                    r.wait as f64 / 1000.0,
                    r.dns as f64 / 1000.0,
                    r.tcp as f64 / 1000.0,
                    r.tls as f64 / 1000.0,
                    r.ttfb as f64 / 1000.0,
                    r.body as f64 / 1000.0,
                    r.reused,
                    r.h2,
                    if r.cached { ",\"cached\":true" } else { "" },
                    r.error.as_ref().map_or(String::new(), |e| format!(",\"error\":{}", s(e)))
                )
            })
            .collect();
        let cookies: Vec<String> = self
            .cookies
            .iter()
            .map(|c| {
                format!(
                    "{{\"name\":{},\"domain\":{},\"host_only\":{},\"path\":{},\"secure\":{},\"http_only\":{},\"same_site\":{},\"session\":{}}}",
                    s(&c.name),
                    s(&c.domain),
                    c.host_only,
                    s(&c.path),
                    c.secure,
                    c.http_only,
                    q(c.same_site),
                    c.session
                )
            })
            .collect();
        format!(
            "{{\"ok\":{},\"window\":{},\"ms\":{:.1},{},\"steps\":[{}],\"failure\":{},\"console\":[{}],\"network\":[{}],\"cookies\":[{}]}}",
            self.ok,
            self.window,
            self.ms,
            ticks_json(&self.ticks),
            steps.join(","),
            failure,
            logs.join(","),
            net.join(","),
            cookies.join(",")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction() {
        let mut r = Redactor::default();
        r.add("Pa ss@1");
        r.add("Admin@Example.test");
        assert_eq!(r.clean("x Pa ss@1 y pa ss@1"), "x [secret] y [secret]");
        assert_eq!(r.clean("q=Pa%20ss%401&f=Pa+ss%401"), "q=[secret]&f=[secret]");
        assert_eq!(r.clean("hello admin@example.test"), "hello [secret]");
        assert!(r.hits("ADMIN@EXAMPLE.TEST") && !r.hits("admin"));
        r.add("Ünï");
        assert_eq!(r.clean("x Ünï y ünï"), "x [secret] y ünï");
        assert_eq!(Redactor::default().clean("a"), "a");
        assert_eq!(safe_url("http://a.test/x?token=s3cr3t&b=2&Auth_Key=z#t"), "http://a.test/x?token=…&b=2&Auth_Key=…");
    }

    #[test]
    fn not_ready_names_what_holds_the_page() {
        let w = |kind, url: &str, ms, holds| bare::page::Waiting { kind, method: if url.is_empty() { "" } else { "GET" }, url: url.into(), age: Duration::from_millis(ms), holds, state: "" };
        assert_eq!(waits(&[]), "0 requests pending");
        // A picture never holds the page: it is not named.
        assert_eq!(waits(&[w("image", "http://a.test/p.png", 9000, false)]), "0 requests pending");
        assert_eq!(waits(&[w("fetch", "http://a.test/api?token=s", 19400, true)]), "1 request pending: fetch GET http://a.test/api?token=… (19.4 s)");
        let three = [w("xhr", "http://a.test/a", 3000, true), w("script", "http://a.test/b.js", 2000, true), w("inline script", "", 0, true)];
        assert_eq!(waits(&three), "2 requests pending: xhr GET http://a.test/a (3.0 s), script GET http://a.test/b.js (2.0 s), 1 more");
        assert_eq!(waits(&three[2..]), "0 requests pending: inline script");
        let mut done = w("fetch", "http://a.test/api", 5800, true);
        done.state = "reply in";
        assert_eq!(waits(&[done]), "1 request pending: fetch GET http://a.test/api (5.8 s, reply in)");
    }
}
