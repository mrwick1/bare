//! `bare-mcp`: an MCP server over stdio for end-to-end tests in `bare`.
//!
//! An agent (Claude Code, Codex) starts this program and talks JSON-RPC 2.0 to it: one JSON object on each line of stdin and stdout.
//! The tools use the test driver (`bare-drive`), so each click and key goes through the same hit testing and input path as a user.
//!
//! - `run_steps`: run a whole step file and give its report.
//! - `run_suite`: run a directory of step files with one shared login in K worker processes (`bare-drive --suite`) and give a short summary.
//! - `ensure_session`, `save_state`: a logged-in live page from a saved session (in memory by default), or a new login when it is no longer valid.
//! - `open`, `step`, `close`: a live session. `open profile=NAME` keeps its cookies and `localStorage` on disk (`bare::profile`); the
//!   default is the profile `default`, or memory when another process holds it. `open profile_mode=memory` is a clean session with no profile. `open` loads a page, each `step` call runs more step lines on the same page, and `close`
//!   ends it. Each call gives the report of its own steps only, so the server keeps no old records.
//!
//! Headless by default. With `window: true` the page shows in a Wayland window on the display that `WAYLAND_DISPLAY` names.
//!
//! Only JSON goes to stdout: the protocol owns it. Progress and errors go to stderr. JS: like a Node script that reads `readline`
//! lines from `process.stdin` and writes `JSON.stringify(reply)` lines to `process.stdout`.
#![recursion_limit = "256"]

mod devices;
mod emulation;
mod metrics;
mod recovery;
mod scratch;

use bare_drive::{DownloadState, Downloads};
use recovery::Failure;
use bare_drive::locate::{Locator, Text};
use bare_drive::run::{Event, Options, Redactor, Report, Session, StorageState, cancelled, set_cancel};
use bare_drive::snap::{self, Mode};
use bare_drive::steps;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
mod ranking;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A live session: the page, its options and its secrets, kept between tool calls.
struct Live {
    ranked: HashMap<u32, [f64; 3]>,
    session: Session,
    opt: Options,
    red: Redactor,
    vars: HashMap<String, String>,
    /// Step lines run so far: each new call numbers its lines after them, so the line numbers in reports stay unique.
    lines: usize,
    /// The files that the session saved from downloads (see `bare::downloads`).
    dl: Downloads,
    /// The downloads that an `act` receipt already named.
    told: std::collections::HashSet<usize>,
    /// The highest notification id that an `act` receipt already named.
    told_note: u64,
    /// The cookies (name, domain, path) that the session started with: those of the profile and of the saved state.
    base: std::collections::HashSet<(String, String, String)>,
    /// What the receipt of `close` says about the profile: its name, or that the session is in memory.
    profile: String,
}

/// What is known independently of the text receipt, including errors after dispatch.
struct ActionOutcome {
    action_status: &'static str,
    page_status: &'static str,
    verification: &'static str,
    changes: Option<snap::Changes>,
}

/// The tools that one worker thread runs for one live session, and also the one-shot calls (`run_steps`, `run_suite`, `sessions`), each on
/// a thread of its own with an empty `live`. A page is not `Send`: it is built on the thread that owns it and never leaves it. Only JSON
/// and plain data cross between threads.
struct Server {
    shared: Arc<Shared>,
    /// A session worker holds its one session here, by name (`session`, default `main`).
    live: HashMap<String, Live>,
    /// The queue of this worker, for the wake of its pages (`Session::wake_on_done`). Weak, so that the worker still ends when its slot goes.
    queue: Weak<SyncSender<Job>>,
}

/// What every thread shares. No lock is held while a page runs: each lock guards a short read or write of a map.
struct Shared {
    /// Saved sessions by name: cookies and storage, in this process only. A file is written only when a call gives `file`.
    saved: Mutex<HashMap<String, StorageState>>,
    /// A counter for the capture folders of this process.
    runs: AtomicU32,
    /// The network client that every `open` forks (see `start`): the connections and the reply cache outlive a session.
    net: Mutex<bare_net::http::Client>,
    /// The writer thread: one complete JSON line at a time.
    out: mpsc::Sender<Out>,
    /// The session workers by name. The only holders of a queue sender, so removing a slot closes its queue.
    sessions: Mutex<HashMap<String, Slot>>,
    /// The cancellation token of each request that has no reply yet, by request id (as JSON text).
    inflight: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// Session workers and one-shot calls, joined at shutdown.
    threads: Mutex<Vec<JoinHandle<()>>>,
    closing: AtomicBool,
}

enum Out {
    Line(String),
    /// Answer when every line before is written.
    Flush(mpsc::Sender<()>),
}

enum Input {
    Line(String),
    Eof,
    WriterGone,
}

/// A tool call on its way: where its reply goes and the token that cancels it.
struct Job {
    /// The request id as JSON text. `None` for an internal job.
    key: Option<String>,
    /// The `params` of the `tools/call` request.
    params: Value,
    cancel: Arc<AtomicBool>,
    /// Whether an owner started this call. Transport refusals cannot have sent input; panics after this point are unknown.
    started: bool,
    /// When the request arrived, for the metrics line.
    t0: Instant,
    done: Box<dyn FnOnce(Value) + Send>,
    /// Not a call: a page of the worker has news (a reply, a WebSocket message). The worker only runs its pages, and clears the flag,
    /// which keeps a second wake out of the queue until then.
    wake: Option<Arc<AtomicBool>>,
}

/// The queue of a session worker. `busy` counts its queued and running jobs; `url` is its last published address or failed-load diagnostic.
struct Slot {
    tx: Arc<SyncSender<Job>>,
    url: Arc<Mutex<String>>,
    busy: Arc<AtomicUsize>,
}

/// The calls that wait for one session. More than this is refused at once with an error, so a client cannot grow the queue without a bound.
const QUEUE: usize = 64;
/// The most one-shot calls at the same time.
const ONESHOT: usize = 16;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn error_result(text: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": text.into()}], "isError": true})
}

fn main() {
    let _monitor = bare_observe::process::Process::from_env(false).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    if std::env::args().nth(1).as_deref() == Some("--stats") {
        return metrics::stats(std::env::args().nth(2));
    }
    // `--file-root DIR` turns on `file:` pages for the files under DIR. Only the user sets it, in the configuration of the server: no tool argument does.
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next(), args.next()) {
        (None, ..) => {}
        (Some("--file-root"), Some(dir), None) => bare_drive::set_file_root(dir),
        _ => return eprintln!("usage: bare-mcp [--stats [FILE]] [--file-root DIR]"),
    }
    bare_net::parallel::limit_malloc_arenas(false);
    scratch::remove_stale();
    // This thread only reads requests and routes them (`Shared::handle_line`), so `ping`, `tools/list` and `notifications/cancelled` are
    // answered while pages work. A thread writes the replies, one whole line at a time. Each live session has a thread of its own that runs
    // its calls in order and its page between calls (#471): timers, replies and the requests that they start, as in a browser tab. A page
    // with work due now runs again after 1 ms at the earliest, so it does not spin a core.
    let (otx, orx) = mpsc::channel::<Out>();
    let (itx, irx) = mpsc::channel::<Input>();
    let gone = itx.clone();
    std::thread::spawn(move || {
        let mut out = std::io::stdout().lock();
        for m in orx {
            match m {
                Out::Line(l) => {
                    if writeln!(out, "{l}").and_then(|_| out.flush()).is_err() {
                        let _ = gone.send(Input::WriterGone);
                        return;
                    }
                }
                Out::Flush(ack) => {
                    let _ = ack.send(());
                }
            }
        }
    });
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            match line {
                Ok(l) => {
                    if itx.send(Input::Line(l)).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = itx.send(Input::Eof);
    });
    let shared = Arc::new(Shared {
        saved: Mutex::new(HashMap::new()),
        runs: AtomicU32::new(0),
        net: Mutex::new(bare_net::http::Client::new()),
        out: otx,
        sessions: Mutex::new(HashMap::new()),
        inflight: Mutex::new(HashMap::new()),
        threads: Mutex::new(Vec::new()),
        closing: AtomicBool::new(false),
    });
    while let Ok(Input::Line(line)) = irx.recv() {
        shared.handle_line(&line);
    }
    shared.shutdown();
    scratch::remove_own();
}

impl Shared {
    fn send(&self, v: Value) {
        let _ = self.out.send(Out::Line(v.to_string()));
    }

    /// Read one line of input. A request gets one reply, except a cancelled one (see `finish`); a notification gets none.
    fn handle_line(self: &Arc<Self>, line: &str) {
        if line.trim().is_empty() {
            return;
        }
        let msg = match serde_json::from_str::<Value>(line) {
            Ok(m) => m,
            Err(e) => return self.send(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}})),
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let Some(id) = msg.get("id").cloned() else {
            // A notification: no `id`, and no reply. The id of the request to cancel is `params.requestId`. An unknown id, a request that
            // already ended and a malformed notification are ignored, as the protocol says.
            if method == "notifications/cancelled"
                && let Some(t) = msg.pointer("/params/requestId").and_then(|r| lock(&self.inflight).get(&r.to_string()).cloned()) {
                    t.store(true, Ordering::SeqCst);
                }
            return;
        };
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        let result = match method {
            "initialize" => Ok(json!({
                // Answer with the version that the client asked for: this server uses only the tools part, which has not changed.
                "protocolVersion": params.get("protocolVersion").cloned().unwrap_or(json!("2025-06-18")),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "bare-mcp", "version": env!("CARGO_PKG_VERSION")},
                "instructions": instructions(),
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools()})),
            "tools/call" => return self.dispatch(id, params),
            m => Err(json!({"code": -32601, "message": format!("unknown method {m}")})),
        };
        self.send(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        });
    }

    /// Start a tool call. It runs on the thread of its session, or on one of its own for the tools that need no session.
    fn dispatch(self: &Arc<Self>, id: Value, params: Value) {
        let tool = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let key = id.to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        lock(&self.inflight).insert(key.clone(), cancel.clone());
        let sh = self.clone();
        let done = Box::new(move |v: Value| sh.send(json!({"jsonrpc": "2.0", "id": id, "result": v})));
        let job = Job { key: Some(key), params, cancel, started: false, t0: Instant::now(), done, wake: None };
        if !tool_list().as_array().is_some_and(|t| t.iter().any(|t| t["name"] == tool.as_str())) {
            let failure = Failure::unknown_tool(&tool);
            let result = json!({"content": [{"type": "text", "text": failure.text}], "isError": true,
                "structuredContent": recovery::structured(&failure, &Redactor::default())});
            return self.finish(job, result);
        }
        match tool.as_str() {
            "run_steps" | "run_suite" | "sessions" => self.oneshot(job),
            _ => self.route(job),
        }
    }

    /// Deliver the result of a job, once. A cancelled job gets no reply: the protocol asks a server to stop and to send none.
    fn finish(&self, job: Job, mut result: Value) {
        if let Some(k) = &job.key {
            lock(&self.inflight).remove(k);
        }
        if job.cancel.load(Ordering::SeqCst) {
            return;
        }
        // Queue refusals and caught panics do not pass through Server::call. Preserve the same error contract here.
        if result["isError"] == true {
            if !result["structuredContent"].is_object() {
                result["structuredContent"] = json!({});
            }
            if result["structuredContent"].get("failure").is_none() {
                let text = result["content"][0]["text"].as_str().unwrap_or("tool failed").to_string();
                let mut failure = Failure::from(text);
                failure.input = if job.started { "unknown" } else { "no" };
                result["structuredContent"]["failure"] = recovery::structured(&failure, &Redactor::default())["failure"].clone();
            }
            if job.params["name"] == "act" && result["structuredContent"].get("action_status").is_none() {
                let status = &mut result["structuredContent"];
                status["action_status"] = json!(if job.started { "unknown" } else { "not_started" });
                status["page_status"] = json!("unknown");
                if job.started {
                    status["next_action"] = json!("inspect_page");
                }
                status["verification"] = json!(if job.params.pointer("/arguments/expect").is_none() { "not_requested" } else if job.started { "unknown" } else { "not_run" });
                let text = status.to_string();
                result["content"].as_array_mut().expect("tool content").push(json!({"type": "text", "text": text}));
            }
        }
        if job.key.is_some() {
            metrics::record(&job.params, job.t0.elapsed(), &result);
        }
        (job.done)(result);
    }

    /// Queue a job on the worker of its session, in arrival order. `open` and `ensure_session` start the worker when there is none. The
    /// queue sender is used under the lock of the map, so a worker that retires (`retire`) cannot lose a job between the two.
    fn route(self: &Arc<Self>, job: Job) {
        let tool = job.params.get("name").and_then(Value::as_str).unwrap_or("");
        let name = session_name(job.params.get("arguments").unwrap_or(&Value::Null));
        let creates = matches!(tool, "open" | "ensure_session");
        if self.closing.load(Ordering::SeqCst) {
            return self.finish(job, error_result("the server is shutting down"));
        }
        let mut map = lock(&self.sessions);
        if let Some(slot) = map.get(&name) {
            slot.busy.fetch_add(1, Ordering::SeqCst);
            return match slot.tx.try_send(job) {
                Ok(()) => {}
                Err(TrySendError::Full(job)) => {
                    slot.busy.fetch_sub(1, Ordering::SeqCst);
                    drop(map);
                    self.finish(job, error_result(format!("session {name} has {QUEUE} calls queued: wait for their replies")));
                }
                Err(TrySendError::Disconnected(job)) => {
                    map.remove(&name);
                    drop(map);
                    self.finish(job, error_result(format!("the worker of session {name} ended: call open first")));
                }
            };
        }
        if !creates {
            drop(map);
            let result = Server { shared: self.clone(), live: HashMap::new(), queue: Weak::new() }.call(&job.params);
            return self.finish(job, result);
        }
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let tx = Arc::new(tx);
        let (url, busy) = (Arc::new(Mutex::new(String::new())), Arc::new(AtomicUsize::new(1)));
        let (sh, n, u, b, q) = (self.clone(), name.clone(), url.clone(), busy.clone(), Arc::downgrade(&tx));
        match std::thread::Builder::new().name(format!("bare-mcp {name}")).spawn(move || worker(sh, n, rx, q, u, b, None)) {
            Ok(h) => {
                self.keep(h);
                let _ = tx.try_send(job);
                map.insert(name, Slot { tx, url, busy });
            }
            Err(e) => {
                drop(map);
                self.finish(job, error_result(format!("cannot start a thread for session {name}: {e}")));
            }
        }
    }

    /// A call that has no session of its own: a thread for this call alone.
    fn oneshot(self: &Arc<Self>, job: Job) {
        // Session creation takes sessions before threads. Do not hold either lock while acquiring the other.
        let sessions = lock(&self.sessions).len();
        let running = lock(&self.threads).iter().filter(|h| !h.is_finished()).count();
        if running >= ONESHOT + sessions {
            return self.finish(job, error_result(format!("{ONESHOT} calls of run_steps, run_suite or sessions are running: wait for one")));
        }
        let sh = self.clone();
        let slot = Arc::new(Mutex::new(Some(job)));
        let moved = slot.clone();
        match std::thread::Builder::new().name("bare-mcp call".into()).spawn(move || {
            if let Some(job) = lock(&moved).take() {
                Server { shared: sh, live: HashMap::new(), queue: Weak::new() }.run_job(job, None);
            }
        }) {
            Ok(h) => self.keep(h),
            Err(e) => {
                if let Some(job) = lock(&slot).take() {
                    self.finish(job, error_result(format!("cannot start a thread: {e}")));
                }
            }
        }
    }

    fn keep(&self, h: JoinHandle<()>) {
        let mut t = lock(&self.threads);
        t.retain(|h| !h.is_finished());
        t.push(h);
    }

    /// An empty worker drains its own pending calls before freeing the name. Checking the queue and removing the slot share the routing
    /// lock, so a newer call cannot jump ahead of calls queued before close.
    fn retire(&self, name: &str, rx: &Receiver<Job>) -> Option<Job> {
        let mut sessions = lock(&self.sessions);
        if let Ok(job) = rx.try_recv() {
            return Some(job);
        }
        sessions.remove(name);
        None
    }

    /// Call `tool` on session `name` with no client request behind it, and wait for the result text. `None` when the session is gone.
    fn ask(self: &Arc<Self>, name: &str, tool: &str) -> Option<Result<String, String>> {
        let (tx, rx) = mpsc::channel();
        let done = Box::new(move |v: Value| {
            let text = v["content"][0]["text"].as_str().unwrap_or("").to_string();
            let _ = tx.send(if v["isError"] == true { Err(text) } else { Ok(text) });
        });
        let params = json!({"name": tool, "arguments": {"session": name}});
        self.route(Job { key: None, params, cancel: Arc::new(AtomicBool::new(false)), started: false, t0: Instant::now(), done, wake: None });
        // A busy worker is not asked (`sessions`), so this returns when one call ends; a cancellation of the caller stops the wait.
        loop {
            match rx.recv_timeout(Duration::from_millis(25)) {
                Ok(r) => return Some(r),
                Err(RecvTimeoutError::Timeout) if !cancelled() => {}
                Err(_) => return None,
            }
        }
    }

    /// Start the worker of a tab of `base` under a free name `BASE~N`, and give the name.
    fn start_tab(self: &Arc<Self>, base: &str, tab: Tab) -> Result<String, String> {
        if self.closing.load(Ordering::SeqCst) {
            return Err("the server is shutting down".into());
        }
        let mut map = lock(&self.sessions);
        let name = (2..).map(|n| format!("{base}~{n}")).find(|n| !map.contains_key(n)).expect("a free name");
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let tx = Arc::new(tx);
        let (url, busy) = (Arc::new(Mutex::new(String::new())), Arc::new(AtomicUsize::new(1)));
        let (sh, n, u, b, q) = (self.clone(), name.clone(), url.clone(), busy.clone(), Arc::downgrade(&tx));
        let h = std::thread::Builder::new().name(format!("bare-mcp {name}")).spawn(move || worker(sh, n, rx, q, u, b, Some(tab))).map_err(|e| format!("cannot start a thread: {e}"))?;
        self.keep(h);
        map.insert(name.clone(), Slot { tx, url, busy });
        Ok(name)
    }

    fn run_no(&self) -> u32 {
        self.runs.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Stop at the end of input: cancel every request, close every queue, wait for the threads (a suite kills and reaps its workers when
    /// it sees the token), and let the writer finish. A thread inside a native call that does not end is left to the exit of the process.
    fn shutdown(&self) {
        self.closing.store(true, Ordering::SeqCst);
        for t in lock(&self.inflight).values() {
            t.store(true, Ordering::SeqCst);
        }
        drop(std::mem::take(&mut *lock(&self.sessions)));
        let end = Instant::now() + Duration::from_secs(10);
        while lock(&self.threads).iter().any(|h| !h.is_finished()) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        let (ack, wait) = mpsc::channel();
        if self.out.send(Out::Flush(ack)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(2));
        }
    }
}

/// The thread of one live session: it runs the calls of its queue in order, and the page between calls. It ends when its session is gone
/// (`close`, or a failed open) or when the queue closes. A tab starts with `tab`: it opens its page first and reports to its opener.
fn worker(shared: Arc<Shared>, name: String, rx: Receiver<Job>, queue: Weak<SyncSender<Job>>, url: Arc<Mutex<String>>, busy: Arc<AtomicUsize>, tab: Option<Tab>) {
    bare_drive::run::enable_popup_callbacks();
    let mut server = Server { shared: shared.clone(), live: HashMap::new(), queue };
    if let Some(t) = tab {
        server.begin_tab(&name, t);
        server.publish(&name, &url);
        busy.fetch_sub(1, Ordering::SeqCst);
    }
    loop {
        let job = if server.live.is_empty() {
            match shared.retire(&name, &rx) {
                Some(job) => job,
                None => return,
            }
        } else {
            match server.tick_live() {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now()).max(Duration::from_millis(1))) {
                    Ok(j) => j,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                None => match rx.recv() {
                    Ok(j) => j,
                    Err(_) => return,
                },
            }
        };
        if let Some(pending) = &job.wake {
            pending.store(false, Ordering::SeqCst);
            continue;
        }
        server.run_job(job, Some(&busy));
        server.publish(&name, &url);
        if server.live.is_empty() {
            scratch::trim();
        }
    }
}

/// The start of a tab session: what it copies from its opener, and where it reports the result of its first load.
struct Tab {
    opt: Options,
    red: Redactor,
    vars: HashMap<String, String>,
    state: Option<StorageState>,
    url: String,
    opener: Option<bare_drive::run::PopupOpener>,
    done: mpsc::Sender<Result<(), String>>,
}

impl Server {
    /// The pages of `session` wake this worker when they have news: a reply, or a WebSocket message. Then `tick_live` asks for a tick
    /// each second, not every 4 ms. At most one wake waits in the queue, so wakes never fill it. A full queue drops the wake: the worker has calls to run, and it
    /// ticks its pages after them.
    fn wake_on_done(&self, session: &mut Session) {
        let (queue, pending) = (self.queue.clone(), Arc::new(AtomicBool::new(false)));
        session.wake_on_done(move || {
            let Some(tx) = queue.upgrade() else { return };
            if pending.swap(true, Ordering::SeqCst) {
                return;
            }
            let done: Box<dyn FnOnce(Value) + Send> = Box::new(|_| {});
            let job = Job { key: None, params: Value::Null, cancel: Arc::new(AtomicBool::new(true)), started: false, t0: Instant::now(), done, wake: Some(pending.clone()) };
            if tx.try_send(job).is_err() {
                pending.store(false, Ordering::SeqCst);
            }
        });
    }

    /// One slice of work for each live page. Gives when the next task of a page is due.
    fn tick_live(&mut self) -> Option<Instant> {
        self.live.values_mut().filter_map(|l| l.session.tick()).min()
    }

    /// Run a job on this thread with its token set, and deliver its reply unless it was cancelled. A job cancelled before it starts does
    /// not run. A panic becomes an error reply and does not end the server.
    fn run_job(&mut self, mut job: Job, busy: Option<&AtomicUsize>) {
        let result = if job.cancel.load(Ordering::SeqCst) {
            Value::Null
        } else {
            job.started = true;
            set_cancel(Some(job.cancel.clone()));
            let r = catch_unwind(AssertUnwindSafe(|| self.call(&job.params)));
            set_cancel(None);
            r.unwrap_or_else(|_| error_result("internal error: the call panicked"))
        };
        // `busy` drops before the reply is sent, so a client that has the reply sees an idle session.
        if let Some(b) = busy {
            b.fetch_sub(1, Ordering::SeqCst);
        }
        self.shared.clone().finish(job, result);
    }

    /// Publish the safe page address or diagnostic for `sessions`, which does not wait for a busy session.
    fn publish(&mut self, name: &str, url: &Mutex<String>) {
        *lock(url) = self.live.get_mut(name).map(|l| l.session.url().map(|u| bare_drive::run::safe_url(&u)).unwrap_or_else(|| match l.session.load_error() {
            Some(why) => format!("(no document: the document did not load: {why})"),
            None => "(no document)".into(),
        })).unwrap_or_default();
    }

    /// Run a tool. A tool error is a result with `isError`, not a protocol error, so the agent sees the message.
    fn call(&mut self, params: &Value) -> Value {
        let args = params.get("arguments").cloned().unwrap_or(json!({}));
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        if name == "act" {
            return self.act(&args);
        }
        // The secrets of the session that the call names, for the evidence of a failure; `close` drops the session, so take them first.
        let red = self.live.get(&session_name(&args)).map(|l| l.red.clone()).unwrap_or_default();
        let fail = |f: Failure, red: &Redactor| json!({"content": [{"type": "text", "text": red.clean(&f.text)}], "isError": true, "structuredContent": recovery::structured(&f, red)});
        if let Err(e) = known_args(name, &args) {
            return fail(Failure::args(e), &red);
        }
        // The tools that act on a live session: the lookup of the session is the source of `missing_session`, before any argument is used.
        if matches!(name, "step" | "close" | "snapshot" | "find" | "read" | "links" | "act" | "downloads" | "eval" | "console" | "network" | "route" | "diagnose" | "screenshot" | "storage" | "save_state" | "notifications" | "emulate")
            && !self.live.contains_key(&session_name(&args))
        {
            return fail(Failure::no_session(&session_name(&args)), &red);
        }
        // The failure of a step that did not make the call an error: it is only in the structured part, from this call's own report.
        let mut step_failure = None;
        let mut found = None;
        let done: Result<String, Failure> = match name {
            "run_steps" => self.run_steps(&args),
            "run_suite" => self.run_suite(&args).map_err(Failure::from),
            "open" => self.open(&args).map_err(Failure::from),
            "step" => self.step(&args).map(|(t, f)| { step_failure = f; t }),
            "save_state" => self.save_state(&args).map_err(Failure::from),
            "ensure_session" => self.ensure_session(&args),
            "close" => self.close(&args).map_err(Failure::from),
            "snapshot" => self.snapshot(&args).map_err(Failure::from),
            "find" => self.find(&args).map(|(t, s)| { found = s; t }),
            "read" => self.read(&args).map_err(Failure::from),
            "links" => self.links(&args).map_err(Failure::from),
            "downloads" => self.downloads(&args).map_err(Failure::from),
            "eval" => self.eval(&args).map_err(Failure::from),
            "console" => self.console(&args).map_err(Failure::from),
            "network" => self.network(&args).map_err(Failure::from),
            "route" => self.route(&args).map_err(Failure::from),
            "notifications" => self.notifications(&args).map_err(Failure::from),
            "emulate" => self.emulate(&args).map_err(Failure::from),
            "diagnose" => self.diagnose(&args).map_err(Failure::from),
            "sessions" => Ok(self.sessions()),
            "sessions_probe" => self.live_mut(&args).and_then(|l| l.session.collect()).and_then(|_| self.late(&args)).map_err(Failure::from),
            "storage" => self.storage(&args).map_err(Failure::from),
            "screenshot" => return self.screenshot(&args).unwrap_or_else(|e| fail(Failure::from(e), &red)),
            n => Err(Failure::unknown_tool(n)),
        };
        // A step can learn a new password. Use the redactor after execution for its evidence.
        let red = self.live.get(&session_name(&args)).map(|l| l.red.clone()).unwrap_or(red);
        match done {
            Ok(text) => match step_failure {
                Some(f) => json!({"content": [{"type": "text", "text": text}], "structuredContent": recovery::structured(&f, &red)}),
                None => match found {
                    // The features reach a client that reads only the content, such as the benchmark, as a second block.
                    Some(status) => {
                        let mut content = vec![json!({"type": "text", "text": text})];
                        if status.get("features").is_some() {
                            content.push(json!({"type": "text", "text": status.to_string()}));
                        }
                        json!({"content": content, "structuredContent": status})
                    }
                    None => json!({"content": [{"type": "text", "text": text}]}),
                },
            },
            Err(f) => fail(f, &red),
        }
    }

    fn run_steps(&mut self, args: &Value) -> Result<String, Failure> {
        let src = args.get("steps").and_then(Value::as_str).ok_or("steps (the text of a step file) is required")?;
        let (opt, mut red, vars) = self.options(args)?;
        let list = steps::parse(src, &vars).map_err(|e| Failure::args(red.clean(&e)))?;
        let report = bare_drive::run::run(&list, &opt, &mut red);
        Ok(with_out(report.json(&red), &opt, true))
    }

    /// Run a suite directory through the library entry point of `bare-drive --suite` (`suite::run_report`): the coordinator is a thread of this
    /// server. The workers are `bare-drive --suite-worker` processes: the runner starts a program for each worker, and this program is
    /// not one (its `current_exe` is `bare-mcp`), so it gets the path of `bare-drive` (the `BARE_DRIVE` variable, else the file next to this
    /// one). Own processes, own network client, own temp folder: the live sessions of this server keep their state (pages, cookies,
    /// saved sessions) and a suite does not read or write them. The call runs on a thread of its own, so the live pages and the
    /// control path go on meanwhile. A cancellation kills and reaps the workers of this suite only, and gives no reply.
    fn run_suite(&mut self, args: &Value) -> Result<String, String> {
        let dir = args.get("dir").and_then(Value::as_str).ok_or("dir (a suite folder: setup.steps and NAME.steps) is required")?;
        let workers = match args.get("workers") {
            None => None,
            Some(w) if w == "auto" => None,
            Some(w) => Some(w.as_u64().filter(|&n| n > 0).ok_or("workers: a number over 0, or \"auto\"")? as usize),
        };
        let num = |k: &str| args.get(k).and_then(Value::as_u64);
        let out = std::env::temp_dir().join(format!("bare-mcp-{}-{}", std::process::id(), self.shared.run_no()));
        let mut pass: Vec<String> = vec!["--out".into(), out.display().to_string(), "--var".into(), format!("STATE={}", out.join("state.json").display())];
        pass.extend(["--size".into(), format!("{}x{}", num("width").unwrap_or(1280), num("height").unwrap_or(800)), "--timeout".into(), num("timeout_ms").unwrap_or(10_000).to_string()]);
        if let Some(v) = args.get("vars").and_then(Value::as_object) {
            for (k, v) in v {
                pass.extend(["--var".into(), format!("{k}={}", v.as_str().ok_or(format!("vars.{k} must be a string"))?)]);
            }
        }
        // The values of a secrets file go to the workers as the file: they never get into an argument list.
        if let Some(f) = args.get("secrets_file").and_then(Value::as_str) {
            pass.extend(["--secrets".into(), f.into()]);
        }
        let exe = std::env::var_os("BARE_DRIVE").map(std::path::PathBuf::from).or_else(|| std::env::current_exe().ok()?.with_file_name(format!("bare-drive{}", std::env::consts::EXE_SUFFIX)).into()).filter(|p| p.is_file());
        let cfg = bare_drive::suite::Config {
            dir: dir.into(),
            out: out.clone(),
            workers,
            test_limit: Duration::from_millis(num("test_timeout_ms").unwrap_or(60_000)),
            perf: args.get("perf").and_then(Value::as_bool).unwrap_or(false),
            login_each: false,
            only: args.get("filter").and_then(Value::as_str).map(str::to_string),
            args: pass,
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            avail_kib: mem_available_kib(),
            quiet: true,
            exe: Some(exe.ok_or("bare-drive was not found next to bare-mcp: build it (cargo build -p bare-drive) or set BARE_DRIVE")?),
            cancel: Some(cancel_token()),
        };
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let report = bare_drive::suite::run_report(&cfg);
        let text = report.map(|r| suite_summary(&r, &out));
        // Captures are kept for a failure only; an empty or passed run leaves nothing behind.
        if !matches!(&text, Ok(t) if t.starts_with("FAILED")) {
            let _ = std::fs::remove_dir_all(&out);
        }
        text
    }

    fn open(&mut self, args: &Value) -> Result<String, String> {
        let url = args.get("url").and_then(Value::as_str).ok_or("url is required")?;
        let file = args.get("file").and_then(Value::as_str).filter(|f| std::path::Path::new(f).exists());
        let state = match args.get("state").and_then(Value::as_str) {
            Some(n) => match (lock(&self.shared.saved).get(n).cloned(), file) {
                (Some(st), _) => Some(st),
                (None, Some(f)) => Some(bare_drive::state::read(f)?),
                (None, None) => return Err(format!("no saved session named {n}")),
            },
            None => None,
        };
        // The JSON step report only on request: on a large site it has tens of thousands of characters (#398).
        if args.get("report").and_then(Value::as_bool) == Some(true) {
            let (rep, failure) = self.start(args, url, state)?;
            self.arm(args)?;
            return if failure.is_none() { Ok(rep) } else { Err(rep) };
        }
        let mut a = args.clone();
        a["compact"] = json!(true);
        let (rep, failure) = self.start(&a, url, state)?;
        let rep = rep + &self.state_line(args);
        if failure.is_some() {
            return Err(rep);
        }
        let mark = self.arm(args)?;
        if args.get("snapshot").and_then(Value::as_bool) != Some(true) {
            return Ok(rep);
        }
        let (snap, _) = self.snapshot_diff(args, false, false, card_arg(args)?)?;
        let snap = self.with_late(args, snap)?;
        let errs = self.script_errors(args, mark, &rep)?;
        Ok(rep + &errs + "\n" + &snap)
    }

    /// Start a live session on URL, from a saved session or with an empty profile. One live session at a time: this ends the old one
    /// (and closes its window). Gives the report of the open step and its typed failure, if any.
    fn start(&mut self, args: &Value, url: &str, state: Option<StorageState>) -> Result<(String, Option<Failure>), String> {
        let name = session_name(args);
        let _ = self.close(args);
        let (opt, red, vars) = self.options(args)?;
        // The old session of this name ended above, so its profile is free again.
        let named = args.get("profile").and_then(Value::as_str);
        let (profile, note) = match args.get("profile_mode").and_then(Value::as_str) {
            None | Some("disk") => bare_drive::profile::Profile::choose(named)?,
            Some("memory") if named.is_some() => return Err("profile_mode memory takes no profile".into()),
            Some("memory") => (None, "profile memory (nothing saved)".to_string()),
            Some(other) => return Err(format!("profile_mode {other:?}: allowed values are disk and memory")),
        };
        // One client for the server: a script or a style sheet that an earlier `open` loaded is in its reply cache, and its connections stay
        // open. `fresh` gives this open a clean client. Cookies and storage are the document's own either way.
        let net = if args.get("fresh").and_then(Value::as_bool) == Some(true) { bare_net::http::Client::new() } else { lock(&self.shared.net).fork() };
        let mut session = Session::with_client(&opt, net);
        session.ready_wait = true;
        let (emu, _) = emulation::from_args(args, Default::default(), opt.size)?;
        session.set_emulation(Some(emu))?;
        self.wake_on_done(&mut session);
        let dir = args.get("downloads_dir").and_then(Value::as_str).map_or_else(|| std::env::temp_dir().join(format!("bare-mcp-{}-downloads", std::process::id())), std::path::PathBuf::from);
        let dl = Downloads::new(dir);
        session.set_downloads(dl.clone());
        let mut base = std::collections::HashSet::new();
        let mut keep = |c: &bare_net::cookie::Cookie| base.insert((c.name.clone(), c.domain.clone(), c.path.clone()));
        if let Some(st) = state {
            st.cookies.iter().for_each(|c| _ = keep(c));
            session.preload(st);
        }
        if let Some(p) = profile {
            p.load().iter().flat_map(|st| &st.cookies).for_each(|c| _ = keep(c));
            session.use_profile(p);
        }
        let profile = if note.starts_with("profile ") && !note.contains(" not used") { note.clone() } else { "in memory".into() };
        self.live.insert(name, Live { ranked: HashMap::new(), session, opt, red, vars, lines: 0, dl, told: Default::default(), told_note: 0, base, profile });
        let (mut rep, ok, failure) = self.run_live_typed(args, &format!("open {}", step_url(url)))?;
        // A redirect to another address: the agent must see where the page really is.
        let end = self.live_mut(args)?.session.url().unwrap_or_default();
        let bare = |u: &str| u.split('#').next().unwrap_or("").trim_end_matches('/').to_string();
        if ok && bare(&end) != bare(url) {
            let to = self.live_mut(args)?.red.clean(&bare_drive::run::safe_url(&end));
            if args.get("compact").and_then(Value::as_bool) == Some(true) {
                rep.push_str(&format!("\nredirected: {to}"));
            } else {
                rep.insert_str(rep.len() - 1, &format!(",\"redirected\":{}", json!(to)));
            }
        }
        if !note.is_empty() {
            if args.get("compact").and_then(Value::as_bool) == Some(true) {
                rep.push_str(&format!("\n{note}"));
            } else {
                rep.insert_str(rep.len() - 1, &format!(",\"profile\":{}", json!(note)));
            }
        }
        Ok((rep, failure))
    }

    /// Save the live session under a name, and in a file when asked. Gives counts only: the values never leave this process.
    fn save_state(&mut self, args: &Value) -> Result<String, String> {
        let name = args.get("name").and_then(Value::as_str).ok_or("name is required")?;
        self.store(args, name, args.get("file").and_then(Value::as_str))
    }

    fn store(&mut self, args: &Value, name: &str, file: Option<&str>) -> Result<String, String> {
        if cancelled() { return Err("cancelled".into()); }
        let live = self.live_mut(args)?;
        let st = live.session.export_state().ok_or("the page has no session")?;
        if let Some(f) = file {
            bare_drive::state::write(f, &st).map_err(|e| live.red.clean(&e))?;
        }
        let origins: std::collections::HashSet<&String> = st.local.iter().chain(&st.session).map(|(o, _)| o).collect();
        let reply = json!({"saved": name, "cookies": st.cookies.len(), "origins": origins.len()}).to_string();
        lock(&self.shared.saved).insert(name.to_string(), st);
        Ok(reply)
    }

    /// Restore the saved session and run `check`. With `expired`, a failed check needs a passing expiry assertion before login.
    /// After login, run `check` again and save the session. The live session stays open on the checked page.
    fn ensure_session(&mut self, args: &Value) -> Result<String, Failure> {
        let get = |k: &str| args.get(k).and_then(Value::as_str).ok_or_else(|| Failure::args(format!("{k} is required")));
        let (name, url, login, check) = (get("name")?, get("url")?, get("login")?, get("check")?);
        let expired = if args.get("expired").is_some() {
            let src = get("expired")?;
            let list = steps::parse(src, &HashMap::new()).map_err(Failure::args)?;
            if list.is_empty() || list.iter().any(|s| {
                !matches!(&s.action, steps::Action::Expect(steps::Check::El(..) | steps::Check::Url(_) | steps::Check::Title(_) | steps::Check::Cookie(..)))
            }) {
                return Err(Failure::args("expired needs one or more assertions on an element, URL, title or cookie"));
            }
            Some((list, src.lines().count()))
        } else {
            None
        };
        let file = args.get("file").and_then(Value::as_str);
        let saved = lock(&self.shared.saved).get(name).cloned();
        let found = match saved {
            Some(st) => Some(st),
            None => match file.filter(|f| std::path::Path::new(f).exists()) {
                Some(f) => Some(bare_drive::state::read(f)?),
                None => None,
            },
        };
        let had = found.is_some();
        if had {
            let (_, open_failure) = self.start(args, url, found)?;
            if expired.is_some() && let Some(failure) = open_failure {
                return Err(failure);
            }
            let (rep, _, failure) = self.run_live_typed(args, check)?;
            let Some(failure) = failure else {
                return Ok(with_session(rep, "restored"));
            };
            if let Some((list, lines)) = expired
                && !self.run_live_steps(args, list, lines)?.1
            {
                return Err(failure);
            }
        }
        // The open of a profile with no state, then the login and the check; a failure gives the report of the failing step.
        let (r, failure) = self.start(args, url, None)?;
        if failure.is_some() {
            return Err(r.into());
        }
        let mut rep = String::new();
        // The failure keeps its code: a bad step line is `invalid_arguments`, a failed step the kind of the driver.
        for src in [login, check] {
            let (r, _, failure) = self.run_live_typed(args, src)?;
            if let Some(f) = failure {
                return Err(f);
            }
            rep = r;
        }
        self.store(args, name, file)?;
        Ok(with_session(rep, if had { "recreated" } else { "created" }))
    }

    fn step(&mut self, args: &Value) -> Result<(String, Option<Failure>), Failure> {
        let src = args.get("steps").and_then(Value::as_str).ok_or_else(|| Failure::args("steps (one or more step lines) is required"))?;
        // Compact by default: `report: true` gives the JSON report with the tick telemetry, and `compact: false` too.
        let mut args = args.clone();
        let full = args.get("report").and_then(Value::as_bool) == Some(true) || args.get("compact").and_then(Value::as_bool) == Some(false);
        args["compact"] = json!(!full);
        let (text, _, failure) = self.run_live_typed(&args, src)?;
        Ok((text, failure))
    }

    fn close(&mut self, args: &Value) -> Result<String, String> {
        let name = session_name(args);
        let live = self.live.remove(&name).ok_or(format!("no live session {name}: call open first"))?;
        let rep = live.session.finish();
        if args.get("report").and_then(Value::as_bool) == Some(true) {
            return Ok(with_out(rep.json(&live.red), &live.opt, true));
        }
        // The folder of the captures goes away when it is empty, as in the full report.
        with_out(String::from("{}"), &live.opt, true);
        let new = rep.cookies.iter().filter(|c| !live.base.contains(&(c.name.clone(), c.domain.clone(), c.path.clone()))).count();
        let failed = rep.failure.as_ref().map_or(String::new(), |(_, f, _)| format!("; FAILED {}", f.kind));
        Ok(format!("closed {name} ({new} cookies set this session, {}{failed})", live.profile.chars().take(60).collect::<String>()))
    }

    /// Run step lines on the live session until one fails, and give the report of these lines.
    fn run_live(&mut self, args: &Value, src: &str) -> Result<(String, bool), String> {
        self.run_live_typed(args, src).map(|(t, ok, _)| (t, ok)).map_err(String::from)
    }

    /// `run_live` with the failure of this run: the driver `kind` and message, taken from the report of these steps.
    fn run_live_typed(&mut self, args: &Value, src: &str) -> Result<(String, bool, Option<Failure>), Failure> {
        let live = self.live_mut(args)?;
        let list = steps::parse(src, &live.vars).map_err(|e| Failure::args(live.red.clean(&e)))?;
        self.run_live_steps(args, list, src.lines().count())
    }

    fn run_live_steps(&mut self, args: &Value, mut list: Vec<steps::Step>, lines: usize) -> Result<(String, bool, Option<Failure>), Failure> {
        if list.iter().any(|s| matches!(s.action, steps::Action::ExpectEvent { .. })) {
            return Err(Failure::args("event assertions require run_steps, run_suite, or a bare-drive step file"));
        }
        let live = self.live_mut(args)?;
        // A `timeout` line lasts only for this call: the next call starts from the default of the session, or from `timeout_ms`.
        let limit = args.get("timeout_ms").and_then(Value::as_u64).map_or(live.opt.timeout, Duration::from_millis);
        live.session.set_timeout(limit);
        for s in &mut list {
            s.line += live.lines;
        }
        live.lines += lines;
        for s in &list {
            if cancelled() {
                live.session.drain();
                return Err("cancelled".into());
            }
            if !live.session.step(s, &live.opt, &mut live.red) {
                break;
            }
        }
        let failure = live.session.rep.failure.as_ref().map(|(_, f, _)| (f.kind, f.message.clone()));
        let ok = failure.is_none();
        let text = if args.get("compact").and_then(Value::as_bool) == Some(true) {
            compact(&live.session.drain(), &live.red)
        } else {
            with_out(live.session.drain().json(&live.red), &live.opt, false)
        };
        let failure = failure.map(|(k, m)| Failure::driver(k, m, text.clone()));
        Ok((text, ok, failure))
    }

    fn live_mut(&mut self, args: &Value) -> Result<&mut Live, String> {
        let name = session_name(args);
        self.live.get_mut(&name).ok_or(format!("no live session {name}: call open first"))
    }

    /// The live sessions. A session that is idle first gets its late tabs and dialogs as a call, so they are listed (and a tab becomes a
    /// session); a session that is busy is not asked and keeps its last address, so a slow call does not stall this one.
    fn sessions(&mut self) -> String {
        let sh = self.shared.clone();
        let names = |sh: &Shared| {
            let mut v: Vec<String> = lock(&sh.sessions).keys().cloned().collect();
            v.sort();
            v
        };
        if names(&sh).is_empty() {
            return "no live sessions".into();
        }
        let mut late = String::new();
        for n in names(&sh) {
            let idle = lock(&sh.sessions).get(&n).is_some_and(|s| s.busy.load(Ordering::SeqCst) == 0);
            if idle && let Some(Ok(text)) = sh.ask(&n, "sessions_probe") {
                late.push_str(&text);
            }
        }
        let list = names(&sh)
            .into_iter()
            .filter_map(|n| {
                let u = lock(&lock(&sh.sessions).get(&n)?.url).clone();
                Some(format!("{n}: {u}"))
            })
            .collect::<Vec<_>>()
            .join("\n");

        if late.is_empty() { list } else { format!("{}\n{list}", &late[1..]) }
    }

    fn max(args: &Value, d: usize) -> usize {
        args.get("max_chars").and_then(Value::as_u64).map_or(d, |n| n as usize)
    }

    fn snapshot(&mut self, args: &Value) -> Result<String, String> {
        let (out, _) = self.snapshot_diff(args, false, false, false)?;
        self.with_late(args, out)
    }

    /// Put the lines of `late` before the reply of a read tool.
    fn with_late(&mut self, args: &Value, out: String) -> Result<String, String> {
        let late = self.late(args)?;
        Ok(if late.is_empty() { out } else { format!("{}\n{out}", &late[1..]) })
    }

    /// Answer the dialogs that come between tool calls with dismiss, and record them and the tabs (`late` reports them). Gives the
    /// mark of the console history of the session.
    fn arm(&mut self, args: &Value) -> Result<u64, String> {
        let live = self.live_mut(args)?;
        live.session.set_dialog(false, None);
        Ok(live.session.hist.mark())
    }

    /// The dialogs and the tabs since the last reply, one line each, each after a newline. A tab becomes a session. Arms again.
    fn late(&mut self, args: &Value) -> Result<String, String> {
        let events = self.live_mut(args)?.session.events();
        self.arm(args)?;
        let mut out = String::new();
        for e in events {
            match e {
                Event::Dialog { kind, message, accepted, text } => {
                    let answer = if accepted { "accepted" } else { "dismissed" };
                    out.push_str(&format!("\ndialog: {kind} {message:?} -> {answer}{}", text.map(|t| format!(" {t:?}")).unwrap_or_default()));
                }
                Event::Tab(url, opener) => match self.open_tab(&session_name(args), &url, opener) {
                    Ok(name) => out.push_str(&format!("\nopened tab: {name} {}", bare_drive::run::safe_url(&url))),
                    Err(e) => out.push_str(&format!("\ntab not opened: {e}")),
                },
            }
        }
        Ok(self.live_mut(args)?.red.clean(&out))
    }

    /// Lines `script error: ...` for the uncaught errors that the console history got after `mark`, each after a newline. Leaves out
    /// the lines that `have` holds, and stops at 3 script error lines in all.
    fn script_errors(&mut self, args: &Value, mark: u64, have: &str) -> Result<String, String> {
        let live = self.live_mut(args)?;
        let mut room = 3usize.saturating_sub(have.matches("\nscript error: ").count() + usize::from(have.starts_with("script error: ")));
        let mut out = String::new();
        for line in live.session.hist.logs_since(mark).filter_map(script_error) {
            if room == 0 {
                break;
            }
            if !have.lines().chain(out.lines()).any(|l| l == line) {
                out.push('\n');
                out.push_str(&line);
                room -= 1;
            }
        }
        Ok(live.red.clean(&out))
    }

    /// With `diff`: only what changed since the last snapshot, and its parents.
    fn snapshot_diff(&mut self, args: &Value, diff: bool, summarize: bool, card: bool) -> Result<(String, Option<snap::Changes>), String> {
        if cancelled() { return Err("cancelled".into()); }
        // A `mode` in the call wins; else BARE_MCP_SNAPSHOT_MODE (read once) sets the default for the run.
        static DEFAULT_MODE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let all = *DEFAULT_MODE.get_or_init(|| std::env::var("BARE_MCP_SNAPSHOT_MODE").is_ok_and(|v| v == "all"));
        let mode = match args.get("mode").and_then(Value::as_str) {
            Some("all") => Mode::All,
            Some(_) => Mode::Interactive,
            None if all => Mode::All,
            None => Mode::Interactive,
        };
        let root = ref_arg(args, "root")?;
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let max = Self::max(args, 12_000);
        let (frame, frames) = (frame_arg(args), args.get("frames").and_then(Value::as_str).map(snap::Frames::parse).transpose()?.unwrap_or_default());
        let since = since_arg(args)?;
        if since.is_some() && (root.is_some() || offset != 0) {
            return Err("since cannot be combined with root or offset: it diffs the whole outline".into());
        }
        // After an act on a ref that a frame holds, the diff is the one of that frame.
        let acted = ref_arg(args, "ref").ok().flatten();
        let live = self.live_mut(args)?;
        let (out, changes) = live.session.with_refs(move |p, refs| {
            snap::scoped(p, refs, frame.as_deref(), root.or(acted), &mut |p, refs| snap::snapshot_frames(p, refs, mode, root, offset, max, diff, summarize, since, &frames, card))
        })???;
        Ok((live.red.clean(&out), changes))
    }

    fn find(&mut self, args: &Value) -> Result<(String, Option<Value>), Failure> {
        let get = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_string);
        let exact = args.get("exact").and_then(Value::as_bool) == Some(true);
        let t = |v: String| if exact { Text::Is(v) } else { Text::Has(v) };
        let loc = if let Some(r) = get("role") {
            Locator::Role(r.to_ascii_lowercase(), get("name").map(t))
        } else if let Some(v) = get("label") {
            Locator::Label(t(v))
        } else if let Some(v) = get("text") {
            Locator::Text(t(v))
        } else if let Some(v) = get("placeholder") {
            Locator::Placeholder(t(v))
        } else if let Some(v) = get("css") {
            Locator::Css(v)
        } else if args.get("query").is_some() {
            Locator::Css(snap::ANY_CONTROL.into())
        } else {
            return Err("give one of role (with name), label, text, placeholder, css or query".into());
        };
        // With another locator, css is the part of the page to look in.
        let css_scope = get("css").filter(|_| !matches!(loc, Locator::Css(_)));
        let scope = args.get("scope").map(|v| {
            let invalid = || Failure::args("scope must contain either ref or role (row, form, dialog or region) and exact name");
            let fields = v.as_object().ok_or_else(invalid)?;
            if fields.len() == 1 && let Some(r) = v["ref"].as_str().and_then(|r| r.strip_prefix('e')).filter(|r| r.bytes().all(|b| b.is_ascii_digit())).and_then(|r| r.parse().ok()) {
                return Ok(snap::FindScope::Ref(r));
            }
            if fields.len() == 2 && let (Some(role), Some(name)) = (v["role"].as_str(), v["name"].as_str())
                && matches!(role, "row" | "form" | "dialog" | "region") {
                return Ok(snap::FindScope::Semantic { role: role.to_string(), name: name.to_string() });
            }
            Err(invalid())
        }).transpose()?;
        let max = Self::max(args, 6_000);
        let query = args.get("query").map(|v| v.as_str().filter(|q| q.len() <= 512 && q.chars().any(char::is_alphanumeric)).ok_or("query must contain letters or numbers and be at most 512 bytes")).transpose()?;
        let rank = query.map(|q| ranking::weights().map(|w| (q.to_owned(), w))).transpose()?;
        let live = self.live_mut(args)?;
        live.ranked.clear();
        let frame = frame_arg(args);
        let at = match &scope { Some(snap::FindScope::Ref(r)) => Some(*r), _ => None };
        let (out, ranked, info) = live.session.with_refs(move |p, refs| {
            snap::scoped(p, refs, frame.as_deref(), at, &mut |p, refs| snap::find(p, refs, &loc, css_scope.as_deref(), scope.as_ref(), max, rank.as_ref().map(|(q, w)| (q.as_str(), *w))))
        })???;
        live.ranked.extend(ranked);
        let out = live.red.clean(&out);
        Ok((self.with_late(args, out)?, info.map(|i| ranking::status(&i))))
    }

    fn read(&mut self, args: &Value) -> Result<String, String> {
        let root = ref_arg(args, "ref")?;
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let max = Self::max(args, 8_000);
        let live = self.live_mut(args)?;
        let frame = frame_arg(args);
        let out = live.session.with_refs(move |p, refs| snap::scoped(p, refs, frame.as_deref(), root, &mut |p, refs| snap::read(p, refs, root, offset, max)))???;
        let out = live.red.clean(&out);
        self.with_late(args, out)
    }

    fn links(&mut self, args: &Value) -> Result<String, String> {
        let max = Self::max(args, 8_000);
        let text = args.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()).map(str::to_string);
        let root = ref_arg(args, "root")?;
        let external = args.get("external").and_then(Value::as_bool).unwrap_or(false);
        let live = self.live_mut(args)?;
        let frame = frame_arg(args);
        let out = live.session.with_refs(move |p, refs| snap::scoped(p, refs, frame.as_deref(), root, &mut |p, refs| snap::links(p, refs, max, text.as_deref(), root, external)))???;
        let out = live.red.clean(&out);
        self.with_late(args, out)
    }

    fn eval(&mut self, args: &Value) -> Result<String, String> {
        let code = args.get("js").and_then(Value::as_str).ok_or("js is required")?.to_string();
        let live = self.live_mut(args)?;
        let out = live.session.eval(code);
        out.map(|o| live.red.clean(&o)).map_err(|e| live.red.clean(&e))
    }

    /// The console entries of the live page: since the last call of this tool unless `since_last` is false.
    fn console(&mut self, args: &Value) -> Result<String, String> {
        let level = args.get("level").and_then(Value::as_str).unwrap_or("error");
        if !matches!(level, "error" | "warn" | "all") {
            return Err(format!("level: {level} is not error, warn or all"));
        }
        let (since, max) = (args.get("since_last").and_then(Value::as_bool).unwrap_or(true), args.get("max").and_then(Value::as_u64).unwrap_or(50) as usize);
        let peek = args.get("peek").and_then(Value::as_bool).unwrap_or(false);
        let live = self.live_mut(args)?;
        live.session.collect()?;
        let v = live.session.hist.console(level, since, peek, max);
        Ok(live.red.clean(&if v.is_empty() { "no console entries".to_string() } else { v.join("\n") }))
    }

    /// The network records of the live page: the failed ones, since the last call of this tool, unless the arguments say otherwise.
    fn network(&mut self, args: &Value) -> Result<String, String> {
        let flag = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(true);
        let max = args.get("max").and_then(Value::as_u64).unwrap_or(50) as usize;
        let contains = args.get("url_contains").and_then(Value::as_str).map(str::to_string);
        let live = self.live_mut(args)?;
        live.session.collect()?;
        let n = |k: &str| args.get(k).and_then(Value::as_u64).map(|n| n as usize);
        match args.get("capture").and_then(Value::as_str) {
            Some("on") => {
                let c = live.session.capture();
                c.arm(n("max_bytes"), contains.clone(), bare_net::trace::next_id());
                return Ok(format!("capture on: the bodies of the requests that start now are kept, the first {} bytes of each, in memory, at most {} MiB in all{}. {} bytes held. Read one with network body=N.", n("max_bytes").unwrap_or(bare_net::capture::DEFAULT_MAX).clamp(1, bare_net::capture::RING), bare_net::capture::RING >> 20, contains.map_or(String::new(), |c| format!(", only URLs with {c:?}")), c.held()));
            }
            Some("off") => return Ok(format!("capture off: {} bytes dropped", live.session.capture().disarm())),
            Some(other) => return Err(format!("capture is on or off, not {other:?}")),
            None => {}
        }
        if let Some(id) = args.get("body").and_then(Value::as_u64) {
            let request = match args.get("part").and_then(Value::as_str).unwrap_or("response") {
                "response" => false,
                "request" => true,
                other => return Err(format!("part is response or request, not {other:?}")),
            };
            let max = n("max_bytes").unwrap_or(64 << 10).min(1 << 20);
            let text = bare_drive::diag::body(&live.session.hist, live.session.capture(), id, request, max, n("offset").unwrap_or(0))?;
            return Ok(live.red.clean(&text));
        }
        let mut v = live.session.hist.network(flag("failed_only"), contains.as_deref(), flag("since_last"), args.get("peek").and_then(Value::as_bool).unwrap_or(false), max);
        // The requests on their way: each call shows them again until they end, then their record shows once.
        let pending = live.session.pending()?;
        v.extend(pending.iter().filter(|w| !w.url.is_empty() && contains.as_deref().is_none_or(|c| w.url.contains(c))).take(max).map(|w| format!("pending {}", bare_drive::diag::waiting(w))));
        Ok(live.red.clean(&if v.is_empty() { "no requests".to_string() } else { v.join("\n") }))
    }

    /// Mock the requests of the live session (`docs/internal/design-network-control.md`). `add` (default): a rule; `list`; `remove` with
    /// `id`; `clear`. The rules stay through navigations and go with the session.
    fn route(&mut self, args: &Value) -> Result<String, String> {
        let text = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_string);
        let num = |k: &str| args.get(k).and_then(Value::as_u64);
        let live = self.live_mut(args)?;
        let routes = live.session.routes();
        match args.get("op").and_then(Value::as_str).unwrap_or("add") {
            "list" => {
                let v = routes.list();
                Ok(live.red.clean(&if v.is_empty() { "no routes".to_string() } else { v.join("\n") }))
            }
            "clear" => Ok(format!("removed {} routes", routes.clear())),
            "remove" => {
                let id = num("id").ok_or("op remove needs id (the number from add or list)")?;
                if routes.remove(id) { Ok(format!("removed route #{id}")) } else { Err(format!("no route #{id}: op list shows them")) }
            }
            "add" => {
                let mut headers = Vec::new();
                if let Some(h) = args.get("headers") {
                    for (n, v) in h.as_object().ok_or("headers is an object of names and values")? {
                        headers.push((n.clone(), v.as_str().ok_or("a header value is text")?.to_string()));
                    }
                }
                let parts = bare_net::routes::Parts {
                    url: text("url").ok_or("route needs url (a glob)")?,
                    method: text("method"),
                    action: text("action"),
                    status: num("status").map(|n| n.min(u16::MAX as u64) as u16),
                    headers,
                    body: text("body"),
                    body_file: text("body_file"),
                    content_type: text("content_type"),
                    error: text("error"),
                    delay_ms: num("delay_ms"),
                    times: num("times").map(|n| n.min(u32::MAX as u64) as u32),
                };
                Ok(format!("route #{}", routes.add(parts.spec()?)?))
            }
            other => Err(format!("op is add, list, remove or clear, not {other:?}")),
        }
    }

    /// Web notifications of the live page (`docs/internal/design-notifications.md`). `list` (default): the events that the agent did not
    /// read (this reads them), then the live notifications. `wait`: the same, after the first new event (up to `timeout_ms`). `click`
    /// and `close` with `id`: as the user. `grant`, `deny`, `reset`: the notification permission of `origin` (default: the origin of
    /// the page). A profile keeps it. `background` with `on` (default true): the page goes to the background or comes back.
    fn notifications(&mut self, args: &Value) -> Result<String, String> {
        use bare_drive::Permission;
        let op = args.get("op").and_then(Value::as_str).unwrap_or("list");
        let to = match op {
            "grant" => Some(Permission::Granted),
            "deny" => Some(Permission::Denied),
            "reset" => None,
            "list" | "wait" => return self.note_list(args, op == "wait"),
            "click" | "close" => {
                let id = args.get("id").and_then(Value::as_u64).ok_or(format!("op {op} needs id (a number from list)"))?;
                let action = args.get("action").and_then(Value::as_str).unwrap_or("").to_string();
                let live = self.live_mut(args)?;
                return match live.session.act_on_notification(id, op == "close", action.clone())? {
                    None if !action.is_empty() => Err(format!("no live notification #{id} with action {action:?}: call notifications to see the list")),
                    None => Err(format!("no live notification #{id}: call notifications to see the list")),
                    Some(true) => Ok(format!("clicked #{id}: the page cancelled the click")),
                    Some(false) if op == "click" => Ok(format!("clicked #{id}")),
                    Some(false) => Ok(format!("closed #{id}")),
                };
            }
            "background" => {
                let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
                self.live_mut(args)?.session.set_background(on)?;
                return Ok(if on { "background on: the page is hidden and has no focus; its timers run at whole seconds" } else { "background off: the page is visible and has focus" }.into());
            }
            _ => return Err(format!("op: {op} is not list, wait, click, close, grant, deny, reset or background")),
        };
        // An origin is scheme://host[:port]: a whole URL is cut there.
        let origin = args.get("origin").and_then(Value::as_str).map(|u| match u.find("://") {
            Some(i) => u[..i + 3 + u[i + 3..].find(['/', '?', '#']).unwrap_or(u.len() - i - 3)].to_ascii_lowercase(),
            None => u.to_ascii_lowercase(),
        });
        let live = self.live_mut(args)?;
        let origin = live.session.set_permission(origin, "notifications".into(), to)?;
        let state = match to {
            Some(Permission::Granted) => "granted",
            Some(Permission::Denied) => "denied",
            None => "no decision (the page sees denied)",
        };
        Ok(format!("notifications for {origin}: {state}"))
    }

    /// `emulate`: change the device of the live session (`emulation.rs`). Gives the state in force and the fields that need a reload.
    fn emulate(&mut self, args: &Value) -> Result<String, String> {
        let live = self.live_mut(args)?;
        let old = live.session.emulation().cloned().unwrap_or_default();
        let (new, size) = emulation::from_args(args, old.clone(), live.opt.size)?;
        if let Some((w, h)) = size {
            live.session.resize(w, h)?;
            live.opt.size = (w, h);
        }
        let events = live.session.set_emulation(Some(new.clone()))?;
        let mut reply = json!({"emulation": emulation::state(&new, live.opt.size), "change_events": events});
        let reload = emulation::reload_to_apply(&old, &new);
        if !reload.is_empty() {
            reply["reload_to_apply"] = json!(reload);
        }
        Ok(reply.to_string())
    }

    /// `notifications op=list|wait`. `wait` runs the step `wait notification new`, which ticks the page until an event comes.
    fn note_list(&mut self, args: &Value, wait: bool) -> Result<String, String> {
        if wait && self.live_mut(args)?.session.with_refs(|p, _| p.browser().map_or(0, |b| b.notification_event_count()))? == 0 {
            let mut a = args.clone();
            a["compact"] = json!(true);
            a["timeout_ms"] = json!(args.get("timeout_ms").and_then(Value::as_u64).unwrap_or(30_000));
            if !self.run_live(&a, "wait notification new")?.1 {
                return Err("no notification event before the time limit".into());
            }
        }
        let live = self.live_mut(args)?;
        let (events, list) = live.session.notifications()?;
        let q = |t: &str| json!(t).to_string();
        let mut out: Vec<String> = events
            .iter()
            .map(|e| match e.kind {
                "permission-requested" => format!("permission-requested {}", e.origin),
                k => format!("{k} #{} {} {}{}", e.id, q(&e.title), q(&e.body), if e.tag.is_empty() { String::new() } else { format!(" tag={}", q(&e.tag)) }),
            })
            .collect();
        out.extend(list.iter().map(|n| {
            let actions: String = n.actions.iter().map(|a| format!(" action={}:{}", q(&a.action), q(&a.title))).collect();
            format!("live #{} {} {} {}{actions}", n.id, q(&n.title), q(&n.body), n.origin)
        }));
        Ok(live.red.clean(&if out.is_empty() { "no notification events and no live notifications".to_string() } else { out.join("\n") }))
    }

    /// One `notification:` line for each live notification that no `act` receipt named yet.
    fn new_notes(&mut self, args: &Value) -> Result<String, String> {
        let live = self.live_mut(args)?;
        let mut out = String::new();
        for n in live.session.live_notifications() {
            if n.id > live.told_note {
                live.told_note = n.id;
                out.push_str(&format!("\nnotification: #{} {} {}", n.id, json!(n.title), json!(n.body)));
            }
        }
        Ok(out)
    }

    /// A report of what is wrong with the page, to paste into a bare issue.
    fn diagnose(&mut self, args: &Value) -> Result<String, String> {
        let live = self.live_mut(args)?;
        let red = live.red.clone();
        let mut sections = bare_drive::diag::Sections::default();
        if let Some(v) = args.get("sections") {
            let list = v.as_array().ok_or("sections must be an array of render, console and network")?;
            let has = |n: &str| list.iter().any(|s| s.as_str() == Some(n));
            if let Some(bad) = list.iter().find(|s| !matches!(s.as_str(), Some("render" | "console" | "network"))) {
                return Err(format!("unknown section {bad}: use render, console or network"));
            }
            (sections.render, sections.console, sections.network) = (has("render"), has("console"), has("network"));
            sections.facts = sections.render;
        }
        if let Some(v) = args.get("max_items") {
            sections.max = v.as_u64().ok_or("max_items must be a non-negative integer")? as usize;
        }
        live.session.diagnose(&red, &sections)
    }

    /// `\nstate: X` for a receipt when the page is not `ready`, else nothing.
    fn state_line(&mut self, args: &Value) -> String {
        match self.live_mut(args).map(|l| l.session.page_state()) {
            Ok(s) if s != "ready" => format!("\nstate: {s}"),
            _ => String::new(),
        }
    }

    /// One action on an element or the page, as a step line; gives a short receipt and, unless `snapshot` is false, the new snapshot.
    fn act(&mut self, args: &Value) -> Value {
        let mut outcome = ActionOutcome { action_status: "not_started", page_status: "unknown", verification: if args.get("expect").is_some() { "not_run" } else { "not_requested" }, changes: None };
        let result = known_args("act", args).map_err(Failure::args).and_then(|_| {
            if !self.live.contains_key(&session_name(args)) {
                return Err(Failure::no_session(&session_name(args)));
            }
            let target = ref_arg(args, "ref").map_err(Failure::args)?;
            let correction = ref_arg(args, "corrects").map_err(Failure::args)?;
            if args.get("corrects").is_some() && correction.is_none() {
                return Err(Failure::args("corrects must be a ref string"));
            }
            let live = self.live_mut(args)?;
            let selected = target.and_then(|r| live.ranked.get(&r)).copied();
            let rejected = correction.and_then(|r| live.ranked.get(&r)).copied();
            if correction.is_some() {
                if selected.is_none() || rejected.is_none() || target == correction || args.get("expect").is_none() {
                    return Err(Failure::args("corrects requires two distinct refs from the latest ranked find and an expect check"));
                }
                let rejected_ref = correction.unwrap();
                live.session.with_refs(move |p, refs| refs.get(rejected_ref, p.generation()))
                    .map_err(Failure::args)?.map_err(Failure::args)?;
            }
            let result = self.act_inner(args, &mut outcome);
            if outcome.verification == "passed" && !cancelled() && let Some(selected) = selected {
                self.live_mut(args)?.ranked.clear();
                if let Err(e) = ranking::record(selected, rejected) {
                    eprintln!("bare-mcp ranking feedback: {}", e.kind());
                }
            }
            result
        });
        if !cancelled() && outcome.action_status != "not_started"
            && let Ok(live) = self.live_mut(args) {
                outcome.page_status = live.session.with_refs(|p, _| {
                    if !p.loading() && p.inspect(|_, _| ()).is_some() { "ready" } else { "pending" }
                }).unwrap_or("unknown");
            }
        let error = result.is_err();
        let red = self.live_mut(args).map(|live| live.red.clone()).unwrap_or_default();
        let mut status = json!({"action_status": outcome.action_status, "page_status": outcome.page_status, "verification": outcome.verification});
        if let Some(changes) = outcome.changes {
            let refs = |ids: Vec<u32>| ids.into_iter().map(|r| format!("e{r}")).collect::<Vec<_>>();
            status["page_changes"] = json!({
                "document": format!("d{}", changes.doc), "revision": changes.revision, "reset": changes.reset,
                "added_refs": refs(changes.added_refs), "changed_refs": refs(changes.changed_refs), "removed_refs": refs(changes.removed_refs),
                "element_changes": changes.element_changes, "removed_count": changes.removed_count, "text_changes": changes.text_changes
            });
        }
        if matches!(outcome.verification, "failed" | "unknown") {
            status["next_action"] = json!("inspect_page");
        } else if outcome.action_status == "completed" && (outcome.page_status != "ready"
            || (status.get("page_changes").is_none() && args.get("snapshot").and_then(Value::as_bool) != Some(false))) {
            status["next_action"] = json!("refresh_observation");
        }
        let text = match result {
            Ok(text) => text,
            Err(f) => {
                status["failure"] = recovery::structured(&f, &red)["failure"].clone();
                if outcome.action_status == "unknown" {
                    status["next_action"] = status["failure"]["next_action"].clone();
                }
                f.text
            }
        };
        let mut text = red.clean(&text);
        if outcome.action_status != "not_started" {
            text += &self.state_line(args);
        }
        json!({"content": [{"type": "text", "text": text}, {"type": "text", "text": status.to_string()}], "structuredContent": status, "isError": error})
    }

    fn act_inner(&mut self, args: &Value, outcome: &mut ActionOutcome) -> Result<String, Failure> {
        // Validate every assertion before the operation can change the page.
        let expect = match args.get("expect") {
            None => None,
            Some(v) => {
                let src = v.as_str().ok_or_else(|| Failure::args("expect must be a string of expect steps"))?;
                let live = self.live_mut(args)?;
                let checks = steps::parse(src, &live.vars).map_err(|e| Failure::args(live.red.clean(&e)))?;
                if checks.is_empty() || checks.iter().any(|s| !matches!(&s.action, steps::Action::Expect(c) if !matches!(c, steps::Check::Js(_)))) {
                    return Err(Failure::args("expect needs one or more expect steps, without JavaScript"));
                }
                Some(src)
            }
        };

        let (line, accept) = (|| -> Result<(String, bool), String> {
        let op = args.get("op").and_then(Value::as_str).unwrap_or("click");
        let target = match (args.get("ref").and_then(Value::as_str), args.get("loc").and_then(Value::as_str)) {
            (Some(r), _) => format!("ref={}", r.trim()),
            (None, Some(l)) => match frame_arg(args) {
                Some(f) => format!("frame={f} {l}"),
                None => l.to_string(),
            },
            (None, None) => String::new(),
        };
        let text = args.get("text").and_then(Value::as_str).unwrap_or("");
        // `text` is for the ops that type or pick; on another op it is most likely the answer to a prompt, which is `prompt_text`.
        if args.get("text").is_some() && !matches!(op, "type" | "fill" | "select" | "press" | "wait") {
            return Err(format!("argument \"text\" is not used by op {op}: did you mean \"prompt_text\"?"));
        }
        let q = |t: &str| format!("{t:?}");
        let need = |what: &str| if target.is_empty() { Err(format!("op {what} needs ref (or loc)")) } else { Ok(()) };
        let line = match op {
            "click" => need("click").map(|_| format!("click {target}"))?,
            "type" | "fill" => need(op).map(|_| {
                let last = op == "fill" && args.get("last_key").and_then(Value::as_bool) == Some(true);
                format!("{op} {target} {}{}", q(text), if last { " keys=last" } else { "" })
            })?,
            "select" => need("select").and_then(|_| {
                let opts: Vec<&str> = args.get("options").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                let opts = if opts.is_empty() && !text.is_empty() { vec![text] } else { opts };
                if opts.is_empty() { return Err("op select needs text (the option label or value) or options".to_string()) }
                Ok(format!("select {target} {}", opts.iter().map(|o| q(o)).collect::<Vec<_>>().join(" ")))
            })?,
            "check" | "uncheck" | "hover" | "dblclick" => need(op).map(|_| format!("{op} {target}"))?,
            "drag" => need("drag").and_then(|_| {
                let to = match (args.get("to_ref").and_then(Value::as_str), args.get("to_loc").and_then(Value::as_str)) {
                    (Some(r), _) => format!("ref={}", r.trim()),
                    (None, Some(l)) => l.to_string(),
                    (None, None) => return Err("op drag needs to_ref (or to_loc): the element to drop on".to_string()),
                };
                Ok(format!("drag {target} to {to}"))
            })?,
            "upload" => need("upload").and_then(|_| {
                let files: Vec<&str> = args.get("files").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                if files.is_empty() { return Err("op upload needs files (an array of local paths)".to_string()) }
                Ok(format!("upload {target} {}", files.iter().map(|f| q(f)).collect::<Vec<_>>().join(" ")))
            })?,
            "press" => format!("press {}{}", if target.is_empty() { String::new() } else { format!("{target} ") }, args.get("key").and_then(Value::as_str).unwrap_or(if text.is_empty() { "Enter" } else { text })),
            "scroll" => {
                let dy = args.get("dy").and_then(Value::as_f64).unwrap_or(600.0);
                if target.is_empty() { format!("scroll page {dy}") } else { format!("scroll {target} {dy}") }
            }
            "goto" => format!("goto {}", step_url(args.get("url").and_then(Value::as_str).ok_or("op goto needs url")?)),
            "reload" => "reload".into(),
            "back" => "back".into(),
            "forward" => "forward".into(),
            "wait" => need("wait").map(|_| format!("wait {target} {}", if text.is_empty() { "visible" } else { text }))?,
            o => return Err(format!("unknown op {o}: click, type, select, check, uncheck, hover, dblclick, drag, upload, press, scroll, goto, reload, back, forward, wait")),
        };
        let accept = match args.get("dialog").and_then(Value::as_str) {
            None | Some("accept") => true,
            Some("dismiss") => false,
            Some(_) => return Err("dialog must be accept or dismiss".into()),
        };
        Ok((line, accept))
        })().map_err(Failure::args)?;
        let mut a = args.clone();
        a["compact"] = json!(true);
        let live = self.live_mut(args)?;
        live.session.set_dialog(accept, args.get("prompt_text").and_then(Value::as_str).map(str::to_string));
        let before = live.session.url();
        // A driver failure can happen after input was dispatched. Do not claim it is safe to retry.
        outcome.action_status = "unknown";
        let (receipt, ok, mut failure) = self.run_live_typed(&a, &line).inspect_err(|f| {
            // A step line that does not parse was rejected before any input.
            if f.input == "no" {
                outcome.action_status = "not_started";
            }
        })?;
        if ok {
            outcome.action_status = "completed";
        }
        // The cancelled request has no reply; do not enter another wait.
        if cancelled() {
            return Err("cancelled".into());
        }
        let mark = self.live_mut(args)?.session.hist.mark();
        let mut out = receipt;
        if ok
            && let Some(expect) = expect {
                outcome.verification = "unknown";
                let (receipt, verified, check_failure) = self.run_live_typed(&a, expect)?;
                failure = check_failure;
                outcome.verification = if verified { "passed" } else { "failed" };
                out.push_str("\nverification: ");
                out.push_str(&receipt);
            }
        if cancelled() {
            return Err("cancelled".into());
        }
        let snap = if ok && args.get("snapshot").and_then(Value::as_bool) != Some(false) {
            // `diff: false` asks for the whole outline.
            let diff = args.get("diff").and_then(Value::as_bool) != Some(false);
            let card = card_arg(args)? && diff;
            // The action ran: a page with no layout yet (a style sheet still on its way) does not make it a failure, or the agent acts twice.
            Some(match self.snapshot_diff(args, diff, true, card) {
                Ok((text, changes)) => {
                    outcome.changes = changes;
                    text
                }
                Err(e) => format!("no snapshot: {e}: take one later"),
            })
        } else {
            // No snapshot waits for the page, so let a started navigation finish before the URL check (#382). One tick starts a
            // navigation that the action queued (a link), or a request (a form that a script sends). Without either, a busy page (a
            // timer that always runs) would hold each action up to the 300 ms bound of `settle`.
            self.live_mut(args)?.session.with_refs(|p, _| {
                p.tick();
                if p.loading() || p.browser().is_some_and(|b| b.pending_fetches() > 0) {
                    snap::settle(p);
                }
            })?;
            None
        };
        // A download that started in the action ends first. The page needs ticks for that: a link starts its worker in a tick.
        out.push_str(&self.finish_downloads(args)?);
        // After the snapshot, which waits for the page: a click starts a navigation that ends later.
        let after = self.live_mut(args)?.session.url();
        if before.is_some() && after != before {
            out.push_str(&format!("\nnavigated: {}", bare_drive::run::safe_url(&after.unwrap_or_default())));
        }
        // The errors of the snapshot and the download wait; the receipt has those of the step.
        out.push_str(&self.script_errors(args, mark, &out)?);
        out.push_str(&self.late(args)?);
        out.push_str(&self.new_notes(args)?);
        let out = self.live_mut(args)?.red.clean(&out);
        let mut out = out;
        if let Some(s) = snap {
            out.push('\n');
            out.push_str(&s);
        }
        match failure {
            None => Ok(out),
            // The receipt stays the text of the error; the driver kind and message are the structured part.
            Some(f) => Err(Failure { text: out, ..f }),
        }
    }

    /// Wait up to the step time limit for the downloads that run, and for a page load that may be one. Then say what finished since the last
    /// call: `downloaded: PATH (BYTES bytes, MIME)`, or the failure.
    fn finish_downloads(&mut self, args: &Value) -> Result<String, String> {
        let live = self.live_mut(args)?;
        let end = std::time::Instant::now() + live.opt.timeout;
        while std::time::Instant::now() < end && !cancelled() {
            let loading = live.session.with_refs(|p, _| {
                p.tick();
                p.loading()
            })?;
            if !loading && live.dl.running() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut out = String::new();
        for (i, d) in live.dl.list().into_iter().enumerate() {
            if matches!(d.state, DownloadState::Running | DownloadState::Queued | DownloadState::Paused) || !live.told.insert(i) {
                continue;
            }
            out.push('\n');
            out.push_str(&match &d.state {
                DownloadState::Failed(why) => format!("download failed: {}: {why}", bare_drive::run::safe_url(&d.url)),
                DownloadState::Cancelled => format!("download cancelled: {}", bare_drive::run::safe_url(&d.url)),
                _ => format!("downloaded: {} ({} bytes, {})", d.path.display(), d.bytes, d.mime),
            });
        }
        Ok(live.red.clean(&out))
    }

    /// The files that the session saved, with a number for each; or an operation on one of them: pause, resume, cancel, limit.
    fn downloads(&mut self, args: &Value) -> Result<String, String> {
        let live = self.live_mut(args)?;
        let op = args.get("op").and_then(Value::as_str).unwrap_or("list");
        if op != "list" {
            let n = args.get("id").and_then(Value::as_u64).filter(|&n| n >= 1).ok_or("give id: the number of the download in the list")?;
            let id = n as usize - 1;
            match op {
                "pause" => live.dl.pause(id)?,
                "resume" => live.dl.resume(id)?,
                "cancel" => live.dl.cancel(id)?,
                "limit" => live.dl.limit(id, args.get("bytes_per_second").and_then(Value::as_u64))?,
                _ => return Err(format!("unknown op {op}: use list, pause, resume, cancel or limit")),
            }
            return Ok(format!("ok: {op} #{n}"));
        }
        let list = live.dl.list();
        if list.is_empty() {
            return Ok(format!("no downloads (folder: {})", live.dl.dir().display()));
        }
        let lines: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let url = bare_drive::run::safe_url(&d.url);
                let size = match d.total {
                    Some(t) => format!("{} of {t} bytes", d.bytes),
                    None => format!("{} bytes", d.bytes),
                };
                let line = match &d.state {
                    DownloadState::Queued => format!("queued: {url}"),
                    DownloadState::Running => format!("running: {url} ({size})"),
                    DownloadState::Paused => format!("paused: {url} ({size})"),
                    DownloadState::Failed(why) => format!("failed: {url}: {why}"),
                    DownloadState::Cancelled => format!("cancelled: {url}"),
                    DownloadState::Done => format!("{} ({} bytes, {}) from {url}", d.path.display(), d.bytes, d.mime),
                };
                format!("#{} {line}", i + 1)
            })
            .collect();
        Ok(live.red.clean(&lines.join("\n")))
    }

    /// A new live session `BASE~N` for a tab that the page of session `from` opened: the same size, secrets and variables, and a copy of
    /// its cookies and storage. The load starts at once, on the thread of the new session, and this call waits for its first result.
    /// Gives the name.
    fn open_tab(&mut self, from: &str, url: &str, opener: Option<bare_drive::run::PopupOpener>) -> Result<String, String> {
        let base = from.split('~').next().unwrap_or(from);
        let l = self.live.get_mut(from).ok_or("the opener is gone")?;
        let (size, timeout, window, red, vars, state) = (l.opt.size, l.opt.timeout, l.opt.window, l.red.clone(), l.vars.clone(), l.session.export_state());
        let (mut opt, _, _) = self.options(&json!({"width": size.0, "height": size.1, "timeout_ms": timeout.as_millis() as u64, "window": window}))?;
        opt.progress = false;
        let (done, wait) = mpsc::channel();
        let name = self.shared.start_tab(base, Tab { opt, red, vars, state, url: url.to_string(), opener, done })?;
        loop {
            if cancelled() {
                return Err("cancelled".into());
            }
            match wait.recv_timeout(Duration::from_millis(25)) {
                Ok(Ok(())) => return Ok(name),
                Ok(Err(e)) => return Err(e),
                Err(RecvTimeoutError::Timeout) => {}
                Err(_) => return Err("the tab thread ended".into()),
            }
        }
    }

    /// The first load of a tab, on its own thread. Reports the result to the opener. A failed load leaves no session.
    fn begin_tab(&mut self, name: &str, t: Tab) {
        let Tab { opt, red, vars, state, url, opener, done } = t;
        let mut session = Session::new(&opt);
        if let Some(opener) = opener {
            session.set_popup_opener(opener);
        }
        if let Some(st) = state {
            session.preload(st);
        }
        session.ready_wait = true;
        self.wake_on_done(&mut session);
        let dl = Downloads::new(std::env::temp_dir().join(format!("bare-mcp-{}-downloads", std::process::id())));
        session.set_downloads(dl.clone());
        self.live.insert(name.to_string(), Live { ranked: HashMap::new(), session, opt, red, vars, lines: 0, dl, told: Default::default(), told_note: 0, base: Default::default(), profile: "in memory".into() });
        let args = json!({"session": name, "compact": true});
        let r = match self.run_live(&args, &format!("open {url}")) {
            Ok((_, true)) => self.arm(&args).map(|_| ()),
            Ok((r, false)) | Err(r) => {
                if let Some(l) = self.live.remove(name) {
                    let _ = l.opt.out.map(std::fs::remove_dir);
                }
                Err(r)
            }
        };
        let _ = done.send(r);
    }

    /// Read, set or clear the cookies, `localStorage` or `sessionStorage` of a session. Values go through the redactor.
    fn storage(&mut self, args: &Value) -> Result<String, String> {
        let get = |k: &str| args.get(k).and_then(Value::as_str);
        let (area, key, action) = (get("area").unwrap_or("local"), get("key"), get("action").unwrap_or("get"));
        if !["local", "session", "cookies"].contains(&area) {
            return Err("area must be local, session or cookies".into());
        }
        if !["get", "set", "clear"].contains(&action) {
            return Err("action must be get, set or clear".into());
        }
        let cap = |v: &str| if v.chars().count() > 300 { format!("{}...", v.chars().take(300).collect::<String>()) } else { v.to_string() };
        let live = self.live_mut(args)?;
        let out = match (area, action) {
            ("cookies", "get") => {
                let st = live.session.export_state().ok_or("the page has no session")?;
                let list: Vec<String> = st.cookies.iter().filter(|c| key.is_none_or(|k| k == c.name)).map(|c| format!("{}={}  {}{}{}{}", c.name, cap(&c.value), c.domain, c.path, if c.http_only { "; httponly" } else { "" }, if c.secure { "; secure" } else { "" })).collect();
                if list.is_empty() { "no cookies".into() } else { list.join("\n") }
            }
            ("cookies", "set") => {
                let (k, v) = (key.ok_or("set needs key")?, get("value").ok_or("set needs value")?);
                if k.is_empty() || k.contains(|c: char| c.is_whitespace() || c == '=' || c == '"') {
                    return Err("cookie key must be a name without spaces, = or quotes".into());
                }
                let (rep, ok) = self.run_live(&json!({"session": session_name(args), "compact": true}), &format!("cookie set {k} {v:?}"))?;
                if !ok {
                    return Err(rep);
                }
                format!("cookie {k} set")
            }
            ("cookies", _) => format!("removed {} cookies", live.session.clear_cookies(key.map(str::to_string))?),
            (_, "get") => {
                let js = format!("(() => {{ const s = window.{area}Storage, o = []; for (let i = 0; i < s.length; i++) {{ const k = s.key(i); o.push([k, s.getItem(k)]); }} return JSON.stringify(o); }})()");
                let raw = live.session.eval(js)?;
                let raw = serde_json::from_str::<String>(&raw).unwrap_or(raw);
                let pairs: Vec<(String, String)> = serde_json::from_str(&raw).map_err(|e| format!("storage read: {e}"))?;
                let list: Vec<String> = pairs.iter().filter(|(k, _)| key.is_none_or(|w| w == k)).map(|(k, v)| format!("{k}={}", cap(v))).collect();
                if list.is_empty() { "empty".into() } else { list.join("\n") }
            }
            (_, "set") => {
                let (k, v) = (key.ok_or("set needs key")?, get("value").ok_or("set needs value")?);
                live.session.eval(format!("window.{area}Storage.setItem({}, {})", json!(k), json!(v)))?;
                format!("{area} {k} set")
            }
            (_, _) => {
                live.session.eval(match key {
                    Some(k) => format!("window.{area}Storage.removeItem({})", json!(k)),
                    None => format!("window.{area}Storage.clear()"),
                })?;
                format!("{area} cleared")
            }
        };
        Ok(self.live_mut(args)?.red.clean(&out))
    }

    /// A PNG of the page or of one element: its path, and the picture itself when `inline` is true.
    fn screenshot(&mut self, args: &Value) -> Result<Value, String> {
        let r = ref_arg(args, "ref")?;
        let full = args.get("full_page").and_then(Value::as_bool) == Some(true);
        let inline = args.get("inline").and_then(Value::as_bool) == Some(true);
        let run = self.shared.run_no();
        let dir = std::env::temp_dir().join(format!("bare-mcp-{}-shots", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = match args.get("path").and_then(Value::as_str) {
            Some(p) => std::path::PathBuf::from(p),
            None => dir.join(format!("shot-{run}.png")),
        };
        let live = self.live_mut(args)?;
        let red = live.red.clone();
        let said = live.session.screenshot(path.clone(), r, full, &red)?;
        let said = self.with_late(args, said)?;
        let mut content = vec![json!({"type": "text", "text": said})];
        if inline {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            content.push(json!({"type": "image", "data": base64(&bytes), "mimeType": "image/png"}));
        }
        Ok(json!({"content": content}))
    }

    /// The driver options of a call, its secrets and its variables. Each call gets its own capture folder.
    fn options(&mut self, args: &Value) -> Result<(Options, Redactor, HashMap<String, String>), String> {
        let num = |k: &str| args.get(k).and_then(Value::as_u64);
        let preset = args.get("device").and_then(Value::as_str).and_then(devices::find);
        let size = (num("width").or(preset.map(|d| d.width.into())).unwrap_or(1280) as u32, num("height").or(preset.map(|d| d.height.into())).unwrap_or(800) as u32);
        if size.0 == 0 || size.1 == 0 {
            return Err("width and height must be over 0".into());
        }
        let out = std::env::temp_dir().join(format!("bare-mcp-{}-{}", std::process::id(), self.shared.run_no()));
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let opt = Options {
            size,
            timeout: Duration::from_millis(num("timeout_ms").unwrap_or(10_000)),
            out: Some(out),
            window: args.get("window").and_then(Value::as_bool).unwrap_or(false),
            progress: false,
        };
        let mut vars = HashMap::new();
        if let Some(v) = args.get("vars").and_then(Value::as_object) {
            for (k, v) in v {
                vars.insert(k.clone(), v.as_str().ok_or(format!("vars.{k} must be a string"))?.to_string());
            }
        }
        // Secrets come from a file, as for `bare-drive --secrets`, so their values are never in the arguments that the agent logs.
        let mut red = Redactor::default();
        if let Some(path) = args.get("secrets_file").and_then(Value::as_str) {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
                let (k, v) = line.split_once('=').ok_or(format!("{path}: a line is not NAME=value"))?;
                red.add(v);
                vars.insert(k.trim().to_string(), v.to_string());
            }
        }
        Ok((opt, red, vars))
    }
}

/// The `initialize` text: how to use the tools. The host that runs this server gives its own rules, such as where to report problems.
fn instructions() -> &'static str {
    "Loop: open a URL (a live session; session=NAME runs more beside main); snapshot or find to get refs; act with a fresh ref or a loc such as label=\"Email\"; \
        then check evidence on the page (step expect, read, links, a screenshot), never the click receipt alone. On a failure read the error and the page before you retry a side effect. \
        Refs end at navigation; act type replaces a field's text; a dialog that act opens is accepted unless dialog=dismiss; a tab the page opens is session NAME~2. \
        Use eval to read, not to click or type. Call ensure_session only for a logged-in journey: it restores a saved login (save_state name) or logs in again; a public page needs only open."
}

/// Add the capture folder to a report, so the agent can read the pictures of `shot` steps and failures. At the `end` of a run an empty
/// folder is removed (`remove_dir` fails on a folder with files), so a server that runs for days leaves only folders with pictures.
fn with_out(mut json: String, opt: &Options, end: bool) -> String {
    if let Some(dir) = &opt.out
        && !(end && std::fs::remove_dir(dir).is_ok())
    {
        json.insert_str(json.len() - 1, &format!(",\"out\":{}", Value::from(dir.display().to_string())));
    }
    json
}

/// The tool list, built once on the first call and kept: like a module-level `const` that is computed lazily in JS.
fn tool_list() -> &'static Value {
    static TOOLS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    TOOLS.get_or_init(tools)
}

/// The token of the request that this thread runs, for a worker that this call starts (`run_suite`).
fn cancel_token() -> Arc<AtomicBool> {
    bare_drive::run::current_cancel().unwrap_or_default()
}

/// Refuse an argument that the input schema of tool `name` does not list, and name the closest valid key: a key with a typo would
/// else be dropped without a word. An unknown tool passes: `call` says so.
fn known_args(name: &str, args: &Value) -> Result<(), String> {
    let tools = tool_list();
    let Some(tool) = tools.as_array().and_then(|t| t.iter().find(|t| t["name"] == name)) else { return Ok(()) };
    let valid: Vec<&String> = tool["inputSchema"]["properties"].as_object().map(|p| p.keys().collect()).unwrap_or_default();
    let Some(key) = args.as_object().and_then(|a| a.keys().find(|k| !valid.contains(k))) else { return Ok(()) };
    let close = valid.iter().map(|v| (edits(key, v), *v)).min();
    Err(match close {
        Some((d, v)) if d <= 2.max(key.chars().count() / 3) => format!("unknown argument {key:?}: did you mean {v:?}?"),
        Some(_) => format!("unknown argument {key:?}: {name} takes {}", valid.iter().map(|v| v.as_str()).collect::<Vec<_>>().join(", ")),
        None => format!("unknown argument {key:?}: {name} takes no arguments"),
    })
}

/// The edit distance of two texts: how many characters to insert, delete or change to turn `a` into `b`.
fn edits(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    // One row of the table at a time: `row[j]` is the distance of the part of `a` so far and the first `j` characters of `b`.
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let here = (prev + usize::from(ca != b[j])).min(row[j] + 1).min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = here;
        }
    }
    row[b.len()]
}

/// The session name of a call: `session`, default `main`.
fn session_name(args: &Value) -> String {
    args.get("session").and_then(Value::as_str).unwrap_or("main").to_string()
}

/// A ref argument: `e7` (or `7`).
/// The `frame` argument of a call: a frame path as the iframe line of a snapshot names it.
fn frame_arg(args: &Value) -> Option<String> {
    args.get("frame").and_then(Value::as_str).map(str::to_string)
}

/// `since` as (document, revision): the `d1:7` that a reply printed in its `doc: d1 rev 7` line.
fn since_arg(args: &Value) -> Result<Option<(u32, u32)>, String> {
    let Some(v) = args.get("since").and_then(Value::as_str) else { return Ok(None) };
    let parsed = v.trim().strip_prefix('d').and_then(|r| r.split_once(':')).and_then(|(d, r)| Some((d.parse().ok()?, r.parse().ok()?)));
    parsed.map(Some).ok_or_else(|| format!("since: not a revision: {v} (use d1:7, from the doc: d1 rev 7 line of a reply)"))
}

/// `on_nav` of `act` and `open`: true for a card (the default) and false for the full outline, when the page is a new document.
fn card_arg(args: &Value) -> Result<bool, String> {
    match args.get("on_nav").and_then(Value::as_str) {
        None | Some("card") => Ok(true),
        Some("outline") => Ok(false),
        Some(v) => Err(format!("on_nav: {v:?}: allowed values are card and outline")),
    }
}

fn ref_arg(args: &Value, k: &str) -> Result<Option<u32>, String> {
    match args.get(k).and_then(Value::as_str) {
        None => Ok(None),
        Some(r) => r.trim().trim_start_matches('e').parse().map(Some).map_err(|_| format!("{k}: not a ref: {r} (use e7)")),
    }
}

/// A short receipt of step lines for an agent: ok or the failure with a hint, then new console errors and failed requests.
/// `MemAvailable` in KiB, or 0 when `/proc/meminfo` is not there (the worker rule then has no memory limit).
fn mem_available_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix("kB")?.trim().parse().ok()).unwrap_or(0)
}

/// The suite report as a few lines: counts, time, logins, each failure with its step and message, the peak RSS of each worker.
/// At most 20 failures and 3000 characters, like the other tools keep their replies short; the full report is `out/suite.json`.
fn suite_summary(r: &Value, out: &std::path::Path) -> String {
    let n = |k: &str| r[k].as_u64().unwrap_or(0);
    let mut s = format!("{} {}/{} passed, {} workers, {:.0} ms", if r["ok"] == true { "ok" } else { "FAILED" }, n("passed"), n("tests"), n("workers"), r["wall_ms"].as_f64().unwrap_or(0.0));
    s.push_str(&format!(", logins {}", n("logins_expected")));
    if let Some(i) = r["instructions"].as_u64() {
        s.push_str(&format!(", {:.0} M instructions", i as f64 / 1e6));
    }
    if r["setup"]["ok"] == false {
        let f = &r["setup"]["failure"];
        s.push_str(&format!("\nsetup FAILED at line {} {}: {}", f["line"], f["kind"].as_str().unwrap_or(""), f["message"].as_str().unwrap_or("")));
    }
    let rows = r["results"].as_array().map(Vec::as_slice).unwrap_or_default();
    let bad: Vec<&Value> = rows.iter().filter(|x| x["ok"] != true).collect();
    for x in bad.iter().take(20) {
        let f = &x["failure"];
        s.push_str(&format!("\nFAIL {} (step line {}, {}): {}", x["test"].as_str().unwrap_or(""), f["line"], f["kind"].as_str().unwrap_or(""), f["message"].as_str().unwrap_or("").chars().take(300).collect::<String>()));
    }
    if bad.len() > 20 {
        s.push_str(&format!("\n... and {} more failures", bad.len() - 20));
    }
    let peaks: Vec<String> = r["worker_stats"].as_array().map(Vec::as_slice).unwrap_or_default().iter().map(|w| format!("w{}:{}M", w["worker"], w["peak_kib"].as_u64().unwrap_or(0) >> 10)).collect();
    s.push_str(&format!("\npeak RSS {}", peaks.join(" ")));
    if !bad.is_empty() || r["ok"] != true {
        s.push_str(&format!("\nout: {}", out.display()));
    }
    s.chars().take(3000).collect()
}

fn compact(rep: &Report, red: &Redactor) -> String {
    let ms: f64 = rep.steps.iter().map(|s| s.ms).sum();
    let mut out = match &rep.failure {
        None => {
            let notes: Vec<&str> = rep.steps.iter().filter_map(|s| s.note.as_deref()).collect();
            format!("ok ({ms:.0} ms){}", if notes.is_empty() { String::new() } else { format!(": {}", notes.join("; ")) })
        }
        Some((_, f, _)) => {
            let hint = match f.kind {
                "not_found" => "take a snapshot: the element may not exist yet, or has another name",
                "stale_ref" | "detached" => "take a new snapshot and use its refs",
                "hidden" => "open the menu, tab or section that holds it, or scroll",
                "covered" => "close the dialog or overlay first (press Escape), or act on the covering element",
                "disabled" => "fill the required fields first, or wait",
                "duplicate" => "add nth=0 (the first match) to the locator, or use a ref from snapshot or find",
                _ => "",
            };
            let script = rep.logs.iter().find(|(_, l)| bare_drive::diag::uncaught(l)).filter(|_| matches!(f.kind, "not_found" | "hidden" | "page"));
            let hint = match script {
                Some((_, l)) => format!("\nhint: the page script failed: {}", l.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>()),
                // The part match of the failed locator: its first `="` (a role is not quoted, so this is the name of `role=x name="y"`).
                None if f.message.contains("; near: ") => match f.message.strip_prefix("no element matches ").and_then(|m| m.split_once("; near: ")) {
                    Some((loc, _)) => format!("\nhint: {} matches a part, in any case", loc.replacen("=\"", "~\"", 1)),
                    None => "\nhint: use ~ instead of = to match a part, in any case".into(),
                },
                None if hint.is_empty() => String::new(),
                None => format!("\nhint: {hint}"),
            };
            format!("FAILED {}: {}{hint}", f.kind, f.message)
        }
    };
    let mut scripts: Vec<String> = Vec::new();
    for s in rep.logs.iter().filter_map(|(_, l)| script_error(l)) {
        if scripts.len() < 3 && !scripts.contains(&s) {
            scripts.push(s);
        }
    }
    let errs: Vec<String> = rep.logs.iter().filter(|(_, l)| matches!(l.level, "error" | "warn") && script_error(l).is_none()).take(5).map(|(_, l)| format!("console {}: {}", l.level, l.text.chars().take(200).collect::<String>())).collect();
    let bad: Vec<String> = rep.net.iter().filter(|(_, r)| r.error.is_some() || r.status >= 400).take(5).map(|(_, r)| format!("request {}: {}", r.error.clone().unwrap_or_else(|| r.status.to_string()), bare_drive::run::safe_url(&r.url))).collect();
    for l in scripts.iter().chain(&errs).chain(&bad) {
        out.push('\n');
        out.push_str(l);
    }
    red.clean(&out)
}

/// An uncaught exception or unhandled rejection of a page script as one line of at most about 200 characters:
/// `script error: MESSAGE (SOURCE:LINE)` when the text names its first stack frame. Other entries give `None`.
fn script_error(l: &bare_drive::diag::Log) -> Option<String> {
    let t = match l.level {
        "exception" => l.text.strip_prefix("listener of ").and_then(|t| t.split_once(": ")).map_or(l.text.as_str(), |(_, m)| m),
        "error" => l.text.strip_prefix("Uncaught ")?,
        _ => return None,
    };
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    // The first stack frame with a line, `at f (src:line:col)` or `at src:line:col`, becomes `(src:line)`; else the first frame.
    let (msg, at) = match t.split_once(" at ") {
        Some((m, frames)) => {
            let places: Vec<&str> = frames.split(" at ").map(|f| f.rsplit_once('(').map_or(f, |(_, p)| p).trim_end_matches(')')).collect();
            let place = places.iter().find_map(|p| p.rsplit_once(':').filter(|(a, c)| c.parse::<u32>().is_ok() && a.rsplit_once(':').is_some_and(|(_, n)| n.parse::<u32>().is_ok())).map(|(a, _)| a)).unwrap_or(places[0]);
            (m.to_string(), format!(" ({place})"))
        }
        None => (t, String::new()),
    };
    let msg: String = msg.chars().take(200usize.saturating_sub(at.chars().count().min(100))).collect();
    let at: String = at.chars().take(100).collect();
    Some(format!("script error: {msg}{at}"))
}

/// Standard base64, for an image in a tool result.
fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// The URL as one step argument. A URL with a space (a `data:` page), a quote or a line break is quoted, so the step parser does not split it.
fn step_url(url: &str) -> String {
    if !url.contains(|c: char| c.is_whitespace() || c == '"') {
        return url.to_string();
    }
    let mut q = String::from("\"");
    for c in url.chars() {
        match c {
            '"' | '\\' => q.extend(['\\', c]),
            '\n' => q.push_str("\\n"),
            c => q.push(c),
        }
    }
    q + "\""
}

/// Add the way the session was made to a report, as `with_out` adds `out`.
fn with_session(mut json: String, how: &str) -> String {
    json.insert_str(json.len() - 1, &format!(",\"session\":\"{how}\""));
    json
}

fn tools() -> Value {
    let common = json!({
        "vars": {"type": "object", "additionalProperties": {"type": "string"}, "description": "Values for ${NAME} in the steps."},
        "secrets_file": {"type": "string", "description": "A file of NAME=value lines. Each value is a variable and is [secret] in all output."},
        "window": {"type": "boolean", "description": "Show the page in a Wayland window. Default: headless."},
        "width": {"type": "integer", "description": "Page width in pixels. Default 1280."},
        "height": {"type": "integer", "description": "Page height in pixels. Default 800."},
        "timeout_ms": {"type": "integer", "description": "Time limit of each step. Default 10000."},
        "session": {"type": "string", "description": "Live session name. Default main. Sessions run side by side."},
        "downloads_dir": {"type": "string", "description": "open: the folder for files that the page downloads. Default: a temp folder of this server."},
    });
    // The fields of `b` added to those of `a`.
    let extend = |mut a: Value, b: Value| {
        a.as_object_mut().expect("object").extend(b.as_object().expect("object").clone());
        a
    };
    let with = |extra: Value, required: &[&str]| {
        let mut p = common.clone();
        p.as_object_mut().expect("object").extend(extra.as_object().expect("object").clone());
        json!({"type": "object", "properties": p, "required": required})
    };
    #[allow(non_snake_case)]
    let S = json!({"type": "string", "description": "Live session name. Default main."});
    let syntax = "Step lines (# starts a comment): open URL, goto URL, reload, click LOC, type LOC \"text\" (one key at a time, one page render per key: use fill for long text; \"\" clears), \
        fill LOC \"text\" [keys=last] (the whole text as one edit, no keys: fast on heavy forms; keys=last types the last character as a key; \"\" clears), \
        select LOC \"label or value\" [\"more\" ...], check LOC, uncheck LOC, hover LOC, dblclick LOC, drag LOC to LOC (press on the first, move the pointer to the second, release: pointer events, and the HTML drag events when the first is draggable), upload LOC \"path\" [\"path2\" ...], \
        press [LOC] KEY (Enter, Tab, Shift+Tab, Control+a), scroll LOC|page DY, \
        expect LOC visible|hidden|enabled|disabled|checked|unchecked|focused|count N|text=\"x\"|value~\"x\", \
        expect url=\"x\"|url~\"x\", expect title=\"x\"|title~\"x\", expect js \"expression\", expect cookie NAME [absent|value=\"x\"], \
        cookie set NAME VALUE, shot NAME (a PNG in the out folder), timeout MS, \
        route URL_GLOB fulfill [status=N] [header=Name:Value] [body=TEXT|file=PATH] [type=MIME] [method=M] [times=N] | abort [error=failed|refused|timeout|reset|dns] | delay ms=N (mock requests of the session; the last rule that matches wins), unroute [ID|all]. \
        LOC: ref=e7 (from snapshot), css=\"...\", role=NAME [name=\"...\"|name~\"...\"], label=\"...\", text=\"...\", placeholder=\"...\"; it must match one element, or exactly one of the matches must be rendered; add nth=N to pick rendered match N (from 0). Put frame=f1 (or f1>f2) before a locator to look in that iframe's page: a ref from a frame needs no frame. \
        A step waits for its condition until its time limit; there are no fixed sleeps.";
    json!([
        {
            "name": "run_steps",
            "description": format!("Run a whole end-to-end journey in the bare browser and return a JSON report: each step, the failure with a capture, console logs and network requests. The first step must be open. {syntax}"),
            "inputSchema": with(json!({"steps": {"type": "string", "description": "The step file text, one step per line. # starts a comment."}}), &["steps"]),
        },
        {
            "name": "run_suite",
            "description": "Run a suite of step files that share one login, in K warm worker processes (like bare-drive --suite). The folder holds setup.steps (the login; its last step is save-state \"${STATE}\") and one NAME.steps for each test; a test starts with open URL state=\"${STATE}\". A test that signs out, changes a password or deletes logs in itself. Gives a short summary: passed and failed counts, wall time, logins, each failure with its test, step line and message, and the peak RSS of each worker. Your live sessions are not used or changed. The call returns when the suite ends.",
            "inputSchema": with(json!({
                "dir": {"type": "string", "description": "The suite folder."},
                "workers": {"description": "A number of worker processes, or \"auto\" (default): the smaller of cores - 4, half of the free memory over one worker's peak, and the number of tests.", "oneOf": [{"type": "integer"}, {"type": "string", "enum": ["auto"]}]},
                "filter": {"type": "string", "description": "Run only the tests whose name holds this text."},
                "perf": {"type": "boolean", "description": "Count the instructions of each worker (needs perf). Default false."},
                "test_timeout_ms": {"type": "integer", "description": "Time limit of one whole test; a test past it fails and its worker is replaced. Default 60000."},
            }), &["dir"]),
        },
        {
            "name": "open",
            "description": "Start a live session: load URL in the bare browser. URL is an http(s) URL, about:blank (an empty page: build it with eval or act), a data: URL (a page in the URL: the first # starts the fragment, so write %23 for a # in the page), or a file: URL (only when the user started this server with --file-root DIR or BARE_FILE_ROOT=DIR: then only the files under DIR open, and the page loads its own scripts, style sheets and pictures from there; no argument of this tool turns it on). A new open ends the old session; it keeps the HTTP cache and the connections of the earlier opens unless fresh is true. Device options (device, color_scheme, reduced_motion, user_agent, device_scale_factor, is_mobile, has_touch, locale, timezone, geolocation, geolocation_permission) make the page a phone, a dark page, a French page in Paris, a page at a position and so on, for this session: change them with emulate. A new open starts a new session with only the options of its own call, so pass them again. Returns a short receipt: ok or the failure, the time, a redirect, not ready, script errors and failed requests.",
            "inputSchema": with(extend(emulation::schema(), json!({"url": {"type": "string", "description": "http(s), about:blank, data: or file: (file: needs --file-root or BARE_FILE_ROOT on the server)."}, "profile": {"type": "string", "description": "The profile on disk that keeps the cookies and localStorage between processes: a name, or a path. Default: the profile default; when another process holds it, the session is in memory and the receipt says so. For a clean session that reads and saves nothing, use profile_mode memory. With state, the saved session wins for this open; the page then saves to the profile."}, "profile_mode": {"type": "string", "enum": ["disk", "memory"], "description": "disk (default): use the profile on disk, as profile says. memory: a clean throwaway session. No profile is opened or locked, and no cookie or storage is read or saved. With state, the page starts from that state and nothing is saved back. It takes no profile."}, "state": {"type": "string", "description": "Start from the session that save_state or ensure_session saved under this name, in this server."}, "file": {"type": "string", "description": "With state: read the session from this file when it is not in memory. It holds live credentials."}, "snapshot": {"type": "boolean", "description": "Add the page snapshot after the receipt."}, "on_nav": {"type": "string", "enum": ["card", "outline"], "description": "With snapshot: the reply for a new document. card (default): url, title, readiness, landmarks, the first headings, forms and dialogs with their fields (refs that act at once), counts and a hint. outline: the whole outline."}, "report": {"type": "boolean", "description": "Return the full JSON report of the open step (steps, console, network) instead of the receipt. It can be large."}, "fresh": {"type": "boolean", "description": "Use a clean network client for this open: no cached replies and no open connections from earlier opens. The default shares one client between opens, so a script or style sheet that an earlier open loaded (with a fresh Cache-Control) is not fetched again. Cookies and storage are always the page's own."}})), &["url"]),
        },
        {
            "name": "step",
            "description": format!("Run one or more step lines on the live session page, until one fails. Returns the report of these steps only. The session stays open after a failure. {syntax}"),
            "inputSchema": {"type": "object", "properties": {"steps": {"type": "string"}, "session": S, "compact": {"type": "boolean", "description": "Default true: a short receipt. false: the JSON report."}, "report": {"type": "boolean", "description": "The JSON report (steps, console, network, tick telemetry) instead of the short receipt."}, "timeout_ms": {"type": "integer", "description": "Time limit of each step of this call. Default: the timeout_ms of open. A `timeout` line in the steps changes it only until the end of this call."}}, "required": ["steps"]},
        },
        {
            "name": "save_state",
            "description": "Save the cookies, localStorage and sessionStorage of the live session in memory under a name, and in a file (mode 0600) when file is given. Returns counts only, never values. Open it again with open state=name.",
            "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}, "session": S, "file": {"type": "string", "description": "Also write the session to this file. It holds live credentials."}}, "required": ["name"]},
        },
        {
            "name": "ensure_session",
            "description": "Get a logged-in live page, like cy.session. Restores the session saved under name (from memory, else from file), opens url and runs the check steps. If there is no saved session or the check fails, opens url with an empty profile, runs login, runs check, and saves the session. Supply expired to require confirmation before logging in after a failed restored check. The live page stays open: go on with step. Returns the report of the check with session: restored, created or recreated. login and check are step lines (see step); use ${NAME} with secrets_file for the credentials.",
            "inputSchema": with(json!({
                "name": {"type": "string"},
                "url": {"type": "string", "description": "The page to open, where the check and the login steps start."},
                "login": {"type": "string", "description": "Step lines that log in (without open)."},
                "check": {"type": "string", "description": "Step lines that pass only when the session is valid, such as expect on a logged-in element."},
                "expired": {"type": "string", "description": "Optional expiry predicate. Give one or more literal expect steps on an element, URL, title or cookie. After a failed restored check, all must pass before login runs. Otherwise the original check failure is returned."},
                "file": {"type": "string", "description": "Also read the session from this file when it is not in memory, and write it there when saved. It holds live credentials."},
            }), &["name", "url", "login", "check"]),
        },
        {
            "name": "close",
            "description": "End the live session, close its window, and return a short receipt: closed NAME (N cookies set this session, profile NAME or in memory). report=true returns the full JSON report instead: the steps, console, network and all the cookies of the jar (names and flags, never values), also those of the profile.",
            "inputSchema": {"type": "object", "properties": {"session": S, "report": {"type": "boolean", "description": "The full JSON report, with the cookie list of the whole jar. It can be large."}}},
        },
        {
            "name": "snapshot",
            "description": "Dialogs and tabs that the page opened after the last reply (from a timer, say) show first, one line each: dialog: confirm \"...\" -> dismissed (such a dialog is always dismissed), or opened tab: main~2 URL. This holds for snapshot, act, find, read, links and screenshot. Read the live page as text: the accessibility outline, one element per line, indented by nesting: [e7] role \"name\" = \"value\" (states). Act on an element with its ref (act ref=e7, or ref=e7 in step lines). * marks an element new or changed since the last snapshot. A link line shows its href only when it has no name: links lists them all. 8 or more links in a row under one parent fold into one line: links x576 (first 3: \"A\", \"B\", \"C\") -> snapshot root=e910; their refs are valid, and snapshot root=e910 (or mode all) lists them. Refs stay valid until the page navigates, and no other page or session gets the same ref. The reply names the document and revision (doc: d3 rev 5); an act diff lists the refs that left the outline (removed: e4, e9), and says reset: when it is the full outline because it has no baseline. (offscreen) marks a control other than a link outside the window: act click scrolls it into view. A table row of plain cells is one line with no ref of its own: row: 1 | $3.99 | [e5]. An iframe shows as one line that names its page: [e2] iframe \"Pay\" (frame=f1). Its content is another page: snapshot frame=f1 reads it (find, read, links and act take frame= too, and a ref from a frame works in act as it is), and snapshot frames=f1 (or all) opens it under that line. A frame that loads or failed says so on the line. Use this instead of a screenshot.",
            "inputSchema": {"type": "object", "properties": {"session": S, "frame": {"type": "string", "description": "An iframe page, as its snapshot line names it: f1, or f1>f2 for a frame in a frame. The call then works on that page: its own refs, its own outline."}, "frames": {"type": "string", "description": "Open these iframes under their iframe lines: all, or a list such as f1,f2. Their lines have refs and no * marks. Default: none (an iframe is one line)."}, "mode": {"type": "string", "enum": ["interactive", "all"], "description": "interactive (default): controls, headings, landmarks, dialogs, alerts. all: also the text between them."}, "root": {"type": "string", "description": "A ref: the outline of that element only."}, "offset": {"type": "integer", "description": "Skip this many outline lines (the cut line gives the next offset)."}, "max_chars": {"type": "integer", "description": "Default 12000. Bounds the whole reply (header included). A longer outline keeps 80% from the top and 20% from the end, and the cut line names the refs that were cut and the calls that give the rest: snapshot root=e9 (the part that holds them) or snapshot offset=N."}, "since": {"type": "string", "description": "d1:7, from the doc: d1 rev 7 line of the last snapshot or act reply. Only what changed since then (no change (d1 rev 8) when nothing did). Another document, or a revision that is not the last, gives the full outline after a reset: line. Not with root or offset."}}},
        },
        {
            "name": "act",
            "outputSchema": {"type": "object", "properties": {
                "action_status": {"type": "string", "enum": ["not_started", "completed", "unknown"], "description": "Completed means the operation succeeded, not that its business result is verified. Unknown may have dispatched input: inspect before retrying."},
                "page_status": {"type": "string", "enum": ["ready", "pending", "unknown"], "description": "Ready means a layout exists and document loading ended; application data may still be pending."},
                "verification": {"type": "string", "enum": ["not_requested", "passed", "failed", "not_run", "unknown"]},
                "next_action": {"type": "string", "description": "A recovery step for an uncertain outcome."},
                "page_changes": {"type": "object", "properties": {
                    "document": {"type": "string"}, "revision": {"type": "integer"},
                    "reset": {"enum": [null, "no_baseline", "document_changed", "mode_changed"]},
                    "added_refs": {"type": "array", "maxItems": 20, "items": {"type": "string"}},
                    "changed_refs": {"type": "array", "maxItems": 20, "items": {"type": "string"}},
                    "removed_refs": {"type": "array", "maxItems": 20, "items": {"type": "string"}},
                    "element_changes": {"type": "integer"}, "removed_count": {"type": "integer"}, "text_changes": {"type": "integer"}
                }, "description": "Counts and refs from the full-page observation used for the receipt."},
                "failure": {"type": "object", "properties": {"code": {"type": "string"}, "message": {"type": "string"}, "next_action": {"type": "string"}, "input_dispatched": {"type": "string", "enum": ["no", "unknown"]}}, "required": ["code", "message", "next_action", "input_dispatched"]}
            }, "required": ["action_status", "page_status", "verification"]},
            "description": "Act on the live page like a user and get a short receipt (ok, or the failure with a hint, up to 3 script error lines for uncaught errors, new console errors and failed requests, navigation, dialogs and the answer given, tabs the page opened: \"opened tab: main~2 URL\" is a new session that you read with session=main~2 and end with close), then what changed on the page (only the lines marked *, with the lines that hold them; the whole outline after a navigation or with diff false). Ops: click (with touch emulation it is one tap: pointerdown, touchstart, pointerup, touchend, then mousedown, mouseup and click, and a listener that cancels touchstart or touchend stops the mouse events), fill (clears the field, then inserts text as one edit with no key events, like Playwright fill: one render on a heavy React form; use it for plain fields; last_key true types the last character as a key, for autocomplete), type (clears the field, then types text one key at a time; \\n is Enter; for fields that need keys: autocomplete, masks; each key runs the page handlers, so on a heavy form a long text costs one render per character: use fill for long text), press (key: Enter, Escape, Tab, Control+a; with ref it acts on that element, and Enter in a form field submits the form), scroll (dy pixels, over ref or the page), goto (url), reload, back, forward (the history), wait (ref until text state: visible, hidden, enabled, checked, text~\"x\"), select (text = the option label or value; options = several for a multiple select; fires input and change), check and uncheck (a checkbox, a radio, or an ARIA role=switch, checkbox or radio with aria-checked; clicks only when the state differs), hover (pointer over the element: :hover and mouseenter; with touch emulation it sends no event), dblclick (two taps with touch emulation), drag (ref or loc is the source, to_ref or to_loc the target: the pointer presses the source, moves to the target in steps and releases; pointerdown, pointermove and pointerup reach the page, as a slider or a sortable list needs; when the source is draggable=\"true\", a link or an image, the page gets the HTML drag events: dragstart, drag, dragenter, dragover, drop and dragend, with a working DataTransfer, and no pointerup, mouseup or click, as in Chrome; a drop needs a dragover listener that calls preventDefault), upload (files = local paths for an <input type=file>, at most 100 MiB each; a hidden input needs loc css=\"input[type=file]\"). The action waits for the element up to the timeout_ms that open set (act takes no timeout_ms).",
            "inputSchema": {"type": "object", "properties": {"session": S, "frame": {"type": "string", "description": "An iframe page, as its snapshot line names it: f1, or f1>f2 for a frame in a frame. The call then works on that page: its own refs, its own outline."}, "corrects": {"type": "string", "description": "An incorrect candidate ref from the latest ranked find. Requires a distinct target ref and a passing expect check to record feedback."}, "expect": {"type": "string", "description": "Optional postconditions: one or more expect step lines (no JavaScript). Validated before the action. A failed check keeps action_status completed: inspect before retrying."}, "op": {"type": "string", "enum": ["click", "fill", "type", "select", "check", "uncheck", "hover", "dblclick", "drag", "upload", "press", "scroll", "goto", "reload", "back", "forward", "wait"]}, "options": {"type": "array", "items": {"type": "string"}, "description": "For select: several options of a multiple select."}, "files": {"type": "array", "items": {"type": "string"}, "description": "For upload: local file paths."}, "dialog": {"type": "string", "enum": ["accept", "dismiss"], "description": "How to answer alert, confirm and prompt dialogs that the action opens. Default accept. The receipt lists each one."}, "prompt_text": {"type": "string", "description": "The answer of an accepted prompt. Default: the default value of the prompt."}, "ref": {"type": "string", "description": "e7 from snapshot or find."}, "to_ref": {"type": "string", "description": "For drag: the ref of the element to drop on."}, "to_loc": {"type": "string", "description": "For drag: a step locator instead of to_ref."}, "loc": {"type": "string", "description": "A step locator instead of ref: role=button name=\"Save\", label=\"Email\", text=\"x\", css=\"...\". Add nth=N to pick rendered match N (from 0) when several match."}, "text": {"type": "string", "description": "For type and fill. A date or time field takes its value format: 2026-11-18, 2026-11, 2026-W47, 10:30 or 2026-11-18T10:30."}, "last_key": {"type": "boolean", "description": "For fill: type the last character as a key (autocomplete sees a key). Default false."}, "key": {"type": "string"}, "dy": {"type": "number"}, "url": {"type": "string"}, "snapshot": {"type": "boolean", "description": "Default true: add the changes of the page after the action."}, "on_nav": {"type": "string", "enum": ["card", "outline"], "description": "When the action lands on a new document (not with diff false, which gives the outline). card (default): url, title, readiness, landmarks, the first headings, forms and dialogs with their fields (refs that act at once), counts of links and buttons, and a hint; snapshot gives the outline. outline: the whole outline."}, "diff": {"type": "boolean", "description": "Default true. False: add the whole outline instead of the changes."}, "mode": {"type": "string", "enum": ["interactive", "all"]}, "max_chars": {"type": "integer"}}, "required": ["op"]},
        },
        {
            "name": "find",
            "description": "Elements that match, as snapshot lines with refs, without a full snapshot. Give role (with name), label, text, placeholder or css. Text matches a part, in any case, unless exact. css with one of the others: only the matches inside it. Scope further restricts the search to a container before ranking.",
            "inputSchema": {"type": "object", "properties": {"session": S, "frame": {"type": "string", "description": "An iframe page, as its snapshot line names it: f1, or f1>f2 for a frame in a frame. The call then works on that page: its own refs, its own outline."}, "role": {"type": "string"}, "name": {"type": "string"}, "label": {"type": "string"}, "text": {"type": "string"}, "placeholder": {"type": "string"}, "css": {"type": "string"}, "exact": {"type": "boolean"}, "scope": {"description": "A live ref or an exact accessible role and name. If several containers match, failure.scope_refs gives up to five choices to inspect.", "oneOf": [
                {"type": "object", "properties": {"ref": {"type": "string", "pattern": "^e[0-9]+$"}}, "required": ["ref"], "additionalProperties": false},
                {"type": "object", "properties": {"role": {"enum": ["row", "form", "dialog", "region"]}, "name": {"type": "string"}}, "required": ["role", "name"], "additionalProperties": false}
            ]}, "query": {"type": "string", "description": "Rank up to five visible matches of the locator using this task phrase; alone, it ranks the controls of the page. The reply has match_status: supported, ambiguous (with the leading matches and the row, form or dialog around each) or insufficient_evidence (no match shares a word with the query)."}, "max_chars": {"type": "integer"}}},
        },
        {
            "name": "read",
            "description": "The rendered text of the page or of one element (ref), one line per block, in pages of max_chars (default 8000) from offset.",
            "inputSchema": {"type": "object", "properties": {"session": S, "frame": {"type": "string", "description": "An iframe page, as its snapshot line names it: f1, or f1>f2 for a frame in a frame. The call then works on that page: its own refs, its own outline."}, "ref": {"type": "string"}, "offset": {"type": "integer"}, "max_chars": {"type": "integer"}}},
        },
        {
            "name": "links",
            "description": "The links of the page: ref, text, URL (the full URL with a text or root filter, else a path for a link on the origin of the page; only ad tracking parameters such as utm_* and fbclid are cut, every other part is exact) and the nearest landmark, such as (navigation \"Top\") or (contentinfo), when a link is in one. To get the URL of one named link, filter: links {text: \"Repository\"}. Filters combine.",
            "inputSchema": {"type": "object", "properties": {"session": S, "frame": {"type": "string", "description": "An iframe page, as its snapshot line names it: f1, or f1>f2 for a frame in a frame. The call then works on that page: its own refs, its own outline."}, "text": {"type": "string", "description": "Only links whose text or URL holds this text (any case)."}, "root": {"type": "string", "description": "A ref: only the links inside that element, or the link itself."}, "external": {"type": "boolean", "description": "True: only links to another origin."}, "max_chars": {"type": "integer"}}},
        },
        {
            "name": "screenshot",
            "description": "A PNG of the live page window, of the whole page (full_page true), or of the whole box of one element (ref), however tall: up to 8000 px, and the reply says when that cut it. Returns its path; with inline true also the image. Waits for pictures to load. Refused when a secret shows on the page. Prefer snapshot to read a page.",
            "inputSchema": {"type": "object", "properties": {"session": S, "ref": {"type": "string"}, "path": {"type": "string", "description": "Where to write the PNG. Default: a temp folder."}, "inline": {"type": "boolean"}, "full_page": {"type": "boolean", "description": "Paint the whole page, not only the window. Ignored with ref."}}},
        },
        {
            "name": "eval",
            "description": "Run JavaScript in the live page and return its value as text. A string shows as is. An array or object shows as compact JSON, cut at 4000 chars (a cycle is \"[Circular]\"). A DOM node shows as <tag#id.class>, a NodeList as a list of those, a function as function name(), a Map or Set as a list, a Date as its ISO string. A Promise is awaited up to the time limit. Statements give the value of the last one; with a top-level await or return, statements need a return. let and const last one call; keep a value for later in window.x. A syntax error names its line. A thrown error shows as Name: message. A navigation the code starts is followed; the reply then ends with navigated: URL.",
            "inputSchema": {"type": "object", "properties": {"session": S, "js": {"type": "string"}}, "required": ["js"]},
        },
        {
            "name": "emulate",
            "description": "Change the device of the live session: the fields of open (device preset, color_scheme, reduced_motion, user_agent, device_scale_factor, is_mobile, has_touch, locale, timezone, geolocation, geolocation_permission) and the page size (width, height). Fields you leave out stay as they are; null clears one; reset clears all first. Media queries and matchMedia change at once and fire change at each MediaQueryList; devicePixelRatio, screen, the User-Agent and Accept-Language of later requests, the time zone and navigator.language change at once (languagechange fires); a new position or permission calls each geolocation watcher again and fires change at the geolocation PermissionStatus. A page that read navigator at boot keeps what it read: the reply names user_agent, is_mobile and has_touch in reload_to_apply when they changed, so reload the page. Returns the state in force. The state lasts until the session ends: a new open does not keep it.",
            "inputSchema": {"type": "object", "properties": extend(emulation::emulate_schema(), json!({"session": S})).as_object().expect("object").clone()},
        },
        {
            "name": "notifications",
            "description": "Web notifications of the live page (new Notification). op list (default): the events since the last list or wait (shown, replaced, closed, clicked, permission-requested), then the live notifications, one line each with #id, title and body. op wait: the same, at the first new event; timeout_ms (default 30000). op click id=N: the user clicks it (a trusted click; the page usually focuses its chat). A service worker notification (registration.showNotification) is in the same list; its buttons show as action=\"name\":\"title\", and op click id=N action=name clicks a button. Its click or close runs notificationclick or notificationclose in the service worker. op close id=N: the user closes it. op grant, deny or reset: the notification permission of origin (default: the origin of the page). With no decision a page sees \"denied\". A profile keeps the decision. A page reads the permission when it asks: reload it or use its own \"turn on\" link after a grant. An act receipt names each new notification. op background on=true (default) or on=false: the page goes to the background (as another tab in front: visibilityState hidden, hasFocus false, blur and visibilitychange; timers run at whole seconds, network messages are not delayed) or comes back. Many chat pages notify only when hidden. A click on a notification that the page does not cancel brings it back. A new document starts in front.",
            "inputSchema": {"type": "object", "properties": {"session": S, "op": {"type": "string", "enum": ["list", "wait", "click", "close", "grant", "deny", "reset", "background"]}, "id": {"type": "integer"}, "action": {"type": "string"}, "origin": {"type": "string"}, "timeout_ms": {"type": "integer"}, "on": {"type": "boolean"}}},
        },
        {
            "name": "console",
            "description": "The console of the live page, one short line per entry: level and text. Defaults: errors only, entries since the last console call. level: error (errors and uncaught exceptions), warn (and warnings) or all. since_last false: the last 500 entries. peek true: read without moving the position that the next since_last call reads from. max: the newest entries to show, default 50.",
            "inputSchema": {"type": "object", "properties": {"session": S, "level": {"type": "string", "enum": ["error", "warn", "all"]}, "since_last": {"type": "boolean"}, "peek": {"type": "boolean"}, "max": {"type": "integer"}}},
        },
        {
            "name": "network",
            "description": "The requests of the live page, one line per request: failure or status, kind (by URL), URL, size, time. Then the requests still on their way, at each call until they end: pending, kind (fetch, xhr, stream, script, stylesheet, preload, image), method, URL, age. Defaults: failed requests only (an error or HTTP 400 and over), since the last network call. failed_only false: all requests. url_contains: keep URLs with this text. since_last false: the last 500 records. peek true: read without moving the position that the next since_last call reads from. max: the newest records to show, default 50. Each line ends with #N, the number of the request. To read bodies: capture=on before the action (off by default, so a page costs no memory) keeps the first max_bytes (default 1 MiB) of each request and reply body that starts later, at most 8 MiB in all, oldest dropped first; url_contains limits it to URLs with that text; capture=off drops them. Then body=N gives the head line (#N method URL status type size complete or cut) and the text of the reply (part=request: of the request), at most max_bytes (default 64 KiB, at most 1 MiB) from offset; a binary body gives its size and a hash. The bodies stay in memory across navigations, never go to disk, and are cleaned of secrets.",
            "inputSchema": {"type": "object", "properties": {"session": S, "failed_only": {"type": "boolean"}, "url_contains": {"type": "string"}, "since_last": {"type": "boolean"}, "peek": {"type": "boolean"}, "max": {"type": "integer"}, "capture": {"type": "string", "enum": ["on", "off"]}, "max_bytes": {"type": "integer"}, "body": {"type": "integer", "description": "The request number (#N) whose body to read."}, "part": {"type": "string", "enum": ["response", "request"]}, "offset": {"type": "integer"}}},
        },
        {
            "name": "route",
            "description": "Mock requests of the live session, with no backend: answer a URL with a status, headers and a body, fail it, or slow it. Test error states, empty states and slow APIs. op add (default): url (required, a glob: ** any characters, * any but /, ? one character but /; a pattern with :// matches the whole URL, one that starts with / the path and query, any other has **/ in front), method (default any), action fulfill (default), abort or delay. fulfill: status (default 200), headers (object), body (text, at most 1 MiB) or body_file (a path to a regular file, read when the route answers, at most 16 MiB), content_type. abort: error failed (default), refused, timeout, reset or dns; the page sees what a real failure gives (fetch rejects with TypeError, XHR fires error, a script or image fires error). delay: delay_ms (at most 30000), then the request goes to the network; at most 2 delayed requests wait at once. times: the route answers this many requests and then goes (default no limit). The last route added that matches wins. It covers every request of the session (fetch, XHR, document, script, style sheet, image, iframe, worker) and stays through navigations. A matching request does not use or fill the cache. A fulfilled cross-origin answer gets access-control-allow-origin unless your headers set it, and a CORS preflight is answered for you. WebSocket is not covered. Add returns route #N; the network tool shows a mocked request with mock #N after its size. op list: one line per route with its hits. op remove: id. op clear: all.",
            "inputSchema": {"type": "object", "properties": {"session": S, "op": {"type": "string", "enum": ["add", "list", "remove", "clear"]}, "url": {"type": "string"}, "method": {"type": "string"}, "action": {"type": "string", "enum": ["fulfill", "abort", "delay"]}, "status": {"type": "integer"}, "headers": {"type": "object", "additionalProperties": {"type": "string"}}, "body": {"type": "string"}, "body_file": {"type": "string"}, "content_type": {"type": "string"}, "error": {"type": "string", "enum": ["failed", "refused", "timeout", "reset", "dns"]}, "delay_ms": {"type": "integer"}, "times": {"type": "integer"}, "id": {"type": "integer"}}},
        },
        {
            "name": "diagnose",
            "description": "A report of what is wrong with the live page, to paste into a bare issue. It starts with `state:` (ready, loading, empty, error(<HTTP status>), blocked(captcha), login or unknown) and a `verdict:` (site problem, bare gap, network or unclear, with the reason) that reads the render first: a page that rendered is not a network failure for a failed subresource. Then three sections, each with its own finding: render (loaded or loading, DOM nodes, visible items, an empty-render check, readiness, missing stylesheets, open WebSockets), console (uncaught exceptions, missing engine features, console errors) and network (the document status, failed requests marked 1p or 3p for first or third party, requests pending over 5 s). Lists are bounded and URLs short. Call it after a step failed. open and act print `state:` in their receipt when it is not ready.",
            "inputSchema": {"type": "object", "properties": {"session": S, "sections": {"type": "array", "items": {"type": "string", "enum": ["render", "console", "network"]}, "description": "The sections to show (default all, without the long facts lines). Naming render adds its facts: documents loaded and why, the URL, frame age, sockets."}, "max_items": {"type": "integer", "description": "The most items in each list (default 3)."}}},
        },
        {
            "name": "downloads",
            "description": "The files that the live session saved from downloads (a response with Content-Disposition: attachment or a type the page cannot show, or a link with a download attribute, also a blob: or data: URL made by a script): #number, path, size, type and source URL, or queued, running (bytes so far), paused, failed or cancelled. A download does not replace the page; act names each one that ends in its receipt. A big file downloads over up to 8 connections and resumes after a cut. op: list (default), pause, resume, cancel (removes the file), limit (bytes_per_second; 0 or absent: no limit), with id = the #number. Only a server that allows ranges lets a download pause. At most 3 downloads run at once; more wait as queued.",
            "inputSchema": {"type": "object", "properties": {"session": S, "op": {"type": "string", "enum": ["list", "pause", "resume", "cancel", "limit"]}, "id": {"type": "integer"}, "bytes_per_second": {"type": "integer"}}},
        },
        {
            "name": "sessions",
            "description": "The live sessions and their URLs. A tab that a page opened is listed, also when no reply named it yet.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "storage",
            "description": "Read, set or clear the cookies, localStorage or sessionStorage of a session (area: local, session, cookies; action: get, set, clear; key; value). Without key, get lists all and clear removes all. Known secrets show as [secret].",
            "inputSchema": {"type": "object", "properties": {"session": S, "area": {"type": "string", "enum": ["local", "session", "cookies"], "description": "Default local."}, "action": {"type": "string", "enum": ["get", "set", "clear"], "description": "Default get."}, "key": {"type": "string"}, "value": {"type": "string"}}},
        },
    ])
}

#[cfg(test)]
mod instructions_tests {
    use super::instructions;

    #[test]
    fn text_names_no_issue_route_or_host() {
        let t = instructions();
        assert!(t.starts_with("Loop: open a URL"));
        for word in ["issue", "report", "GitHub", "offstage", "mrwick1", "docs/"] {
            assert!(!t.contains(word), "{word} in {t}");
        }
    }
}

#[cfg(test)]
mod wake_tests;

#[cfg(test)]
mod step_url_tests;

#[cfg(test)]
mod dispatch_tests {
    use super::*;

    pub(super) fn test_shared() -> Arc<Shared> {
        let (out, _output) = mpsc::channel();
        Arc::new(Shared {
            saved: Mutex::new(HashMap::new()), runs: AtomicU32::new(0),
            net: Mutex::new(bare_net::http::Client::new()), out,
            sessions: Mutex::new(HashMap::new()), inflight: Mutex::new(HashMap::new()),
            threads: Mutex::new(Vec::new()), closing: AtomicBool::new(false),
        })
    }

    #[test]
    fn an_error_after_dispatch_never_claims_input_was_not_sent() {
        let shared = test_shared();
        let (tx, rx) = mpsc::channel();
        let job = Job {
            key: None, params: json!({"name":"act","arguments":{"expect":"expect title=\"Saved\""}}),
            cancel: Arc::new(AtomicBool::new(false)), started: true, t0: Instant::now(),
            done: Box::new(move |result| { let _ = tx.send(result); }), wake: None,
        };
        shared.finish(job, error_result("internal error: the call panicked"));
        let result = rx.recv().unwrap();
        assert_eq!(result["structuredContent"]["action_status"], "unknown", "{result}");
        assert_eq!(result["structuredContent"]["verification"], "unknown", "{result}");
        assert_eq!(result["structuredContent"]["failure"]["input_dispatched"], "unknown", "{result}");
    }

    #[test]
    fn failed_load_diagnostics_preserve_hash_characters() {
        let shared = test_shared();
        let (tx, _rx) = mpsc::sync_channel(QUEUE);
        lock(&shared.sessions).insert("a".into(), Slot {
            tx: Arc::new(tx), url: Arc::new(Mutex::new("(no document: load failed at #target)".into())),
            busy: Arc::new(AtomicUsize::new(1)),
        });
        let mut server = Server { shared, live: HashMap::new(), queue: Weak::new() };
        assert!(server.sessions().contains("#target"), "a diagnostic was treated as a URL");
    }

    #[test]
    fn cancellation_between_lines_is_not_success() {
        let opt = Options { size: (1280, 800), timeout: Duration::from_secs(1), out: None, window: false, progress: false };
        let session = Session::new(&opt);
        let dl = Downloads::new(std::env::temp_dir().join(format!("bare-cancel-unit-{}", std::process::id())));
        let live = Live { ranked: HashMap::new(), session, opt, dl, red: Redactor::default(), vars: HashMap::new(), lines: 0, told: Default::default(), told_note: 0, base: Default::default(), profile: "in memory".into() };
        let mut server = Server { shared: test_shared(), live: HashMap::from([("main".into(), live)]), queue: Weak::new() };
        set_cancel(Some(Arc::new(AtomicBool::new(true))));
        let result = server.run_live_typed(&json!({}), "cookie set should_not_run yes");
        set_cancel(None);
        assert!(result.is_err(), "cancelled steps were reported as successful");
    }

    #[test]
    fn retirement_keeps_pending_calls_on_the_owner_queue() {
        let shared = test_shared();
        let (tx, rx) = mpsc::sync_channel(QUEUE);
        let (done_tx, done_rx) = mpsc::channel();
        tx.send(Job {
            key: None, params: json!({"name": "snapshot", "arguments": {"session": "a"}}),
            cancel: Arc::new(AtomicBool::new(false)), started: false, t0: Instant::now(),
            done: Box::new(move |_| { let _ = done_tx.send(()); }), wake: None,
        }).unwrap();
        lock(&shared.sessions).insert("a".into(), Slot {
            tx: Arc::new(tx), url: Arc::new(Mutex::new(String::new())), busy: Arc::new(AtomicUsize::new(1)),
        });
        // A pending call must stay with this owner, rather than being dispatched through a newly freed name.
        let _ = shared.retire("a", &rx);
        assert!(lock(&shared.sessions).contains_key("a"), "retirement exposed a free name before draining older calls");
        assert!(done_rx.try_recv().is_err(), "a queued call was rerouted during retirement");
    }
}
