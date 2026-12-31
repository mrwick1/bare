//! Dedicated workers with isolated heaps, each on its own thread (`Browser::threads_workers`). Structured messages cross the thread boundary,
//! and the worker uses the `indexedDB` stores of its page (`IdbShare`): each host op locks the store of the origin (`browser_idb.rs`).
//!
//! The page cannot look into a page on another thread. So the worker tells it two things: what it does now (`Level`, for the settle rules of the
//! page), and its console records, listener reports and diagnostics (`Note`), after each turn.
//!
//! Stop. `terminate()` and the end of the page set `control` and drop the `ThreadWorker`. The thread ends after the task that it runs, and
//! `EvalLimits::max_steps` bounds an endless loop.
use super::*;
use bare_js_api::clone::AgentCluster;
use bare_vex::shared_memory::Test262AgentControl;
use std::collections::VecDeque;
use std::sync::{Mutex, atomic::{AtomicU8, Ordering::{AcqRel, Acquire, Release}}};
use std::thread::{self, Thread};
use std::time::Duration;

pub(super) struct Mailbox {
    hub: Arc<PortHub>,
    messages: Mutex<(usize, Vec<Out>)>,
    max_messages: usize,
    max_bytes: usize,
}

impl Mailbox {
    fn new(hub: Arc<PortHub>, max_messages: usize, max_bytes: usize) -> Self {
        Self { hub, messages: Mutex::default(), max_messages, max_bytes }
    }

    pub(super) fn push(&self, message: Out) {
        let mut messages = self.messages.lock().unwrap();
        let bytes = messages.0.saturating_add(16).saturating_add(message.cloned.cost());
        if bytes > self.max_bytes || messages.1.len() >= self.max_messages {
            drop(messages);
            self.hub.release(message.cloned.moved());
            return;
        }
        messages.0 = bytes;
        messages.1.push(message);
    }

    pub(super) fn len(&self) -> usize {
        self.messages.lock().unwrap().1.len()
    }

    fn take(&self) -> Vec<Out> {
        std::mem::take(&mut *self.messages.lock().unwrap()).1
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        for message in self.messages.get_mut().unwrap().1.drain(..) {
            self.hub.release(message.cloned.moved());
        }
    }
}

/// What a worker thread does.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
#[repr(u8)]
pub(super) enum Level {
    Idle,
    /// Only an event stream is open.
    Streams,
    /// It waits for the network.
    Waits,
    Runs,
}

/// Output of a worker for its page.
pub(super) enum Note {
    Console(ConsoleLevel, String),
    Report(Report),
    Line(String),
}

/// What the worker tells its page, apart from messages.
struct Status {
    level: AtomicU8,
    notes: Mutex<VecDeque<Note>>,
    max_notes: usize,
}

impl Status {
    /// Set the level, and give whether it moved.
    fn set(&self, to: Level) -> bool {
        self.level.swap(to as u8, AcqRel) != to as u8
    }

    /// Keep a note. The oldest goes when the page takes none.
    fn note(&self, note: Note) {
        let mut notes = self.notes.lock().unwrap();
        if notes.len() >= self.max_notes {
            notes.pop_front();
        }
        notes.push_back(note);
    }

    /// Move the output of the last turn of `b` to the page.
    fn take_from<E: Eng>(&self, b: &mut Browser<E>, lines: Vec<String>) {
        let (records, reports) = (b.take_console_records(), b.take_reports());
        if records.is_empty() && reports.is_empty() && lines.is_empty() {
            return;
        }
        for r in records {
            self.note(Note::Console(r.level, b.format_console_record(&r).unwrap_or_default()));
        }
        reports.into_iter().for_each(|r| self.note(Note::Report(r)));
        lines.into_iter().for_each(|l| self.note(Note::Line(l)));
        bare_net::parallel::wake();
    }
}

pub(super) struct ThreadWorker {
    status: Arc<Status>,
    control: Test262AgentControl,
    thread: Thread,
    inbox: Arc<Mailbox>,
    outbox: Arc<Mailbox>,
    finished: Arc<AtomicU8>,
}

impl ThreadWorker {
    /// Start the thread. Gives the document URL of the worker too.
    pub(super) fn start<E: Eng>(cfg: &Cfg, dom: &Dom<E>, url: &str, of: Of<E::Obj>, from: &str) -> Result<(Self, String), String> {
        let Of::Worker(_, module) = of else { return Err("the child is not a worker".into()) };
        let cluster = dom.agent_cluster.get().cloned();
        let live = dom.fetch.live.get();
        let (url, html, inline) = worker_doc(url, module, from)?;
        let mut cfg = cfg.fork();
        if cfg.client.has_embedder_policy() && inline.is_none() {
            let entry = Url::parse(&url).map_err(|_| "the worker entry URL is invalid")?;
            cfg.client.require_isolated_worker_entry(entry);
        }
        let max_messages = dom.max_messages();
        let max_bytes = dom.sched_max_message_bytes();
        cfg.hub.enable_thread_wake();
        let control = Test262AgentControl::default();
        let inbox = Arc::new(Mailbox::new(cfg.hub.clone(), max_messages, max_bytes));
        let outbox = Arc::new(Mailbox::new(cfg.hub.clone(), max_messages, max_bytes));
        let finished = Arc::new(AtomicU8::new(0));
        let told = Arc::new(Status { level: AtomicU8::new(Level::Runs as u8), notes: Mutex::default(), max_notes: dom.max_messages() });
        let tell = told.clone();
        let doc_url = url.clone();
        let input = Arc::downgrade(&inbox);
        let output = outbox.clone();
        let status = finished.clone();
        let stop = control.clone();
        let engine = crate::browser_wasm::engine(dom);
        // The worker uses the `indexedDB` stores of its page, so a write on either thread is seen on the other one.
        let idb = dom.nav.s.borrow().store.idb_share();
        // The worker thread has its own media features and `navigator`: it takes the emulation of its page.
        let emu = dom.emu.borrow().as_deref().cloned();
        let worker = thread::Builder::new().name("bare-worker".into()).stack_size(16 << 20).spawn(move || {
            struct Done(Arc<AtomicU8>, bool);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.store(if self.1 { 1 } else { 2 }, Release);
                    bare_net::parallel::wake();
                }
            }
            let mut done = Done(status, false);
            done.1 = run_worker::<E>(cfg, url, html, inline, cluster, live, engine, idb, emu, stop, input, output, &tell);
        }).map_err(|e| e.to_string())?;
        Ok((Self { status: told, control, thread: worker.thread().clone(), inbox, outbox, finished }, doc_url))
    }

    pub(super) fn post(&self, message: Out) {
        self.inbox.push(message);
        self.thread.unpark();
    }

    pub(super) fn take(&self) -> Vec<Out> {
        self.outbox.take()
    }

    pub(super) fn finished(&self) -> Option<bool> {
        match self.finished.load(Acquire) {
            0 => None,
            1 => Some(false),
            _ => Some(true),
        }
    }

    #[cfg(test)]
    pub(super) fn status_handle(&self) -> Arc<AtomicU8> {
        self.finished.clone()
    }

    pub(super) fn ready(&self) -> bool {
        self.finished().is_some() || self.outbox.len() != 0 || !self.status.notes.lock().unwrap().is_empty()
    }

    pub(super) fn notes(&self) -> VecDeque<Note> {
        std::mem::take(&mut *self.status.notes.lock().unwrap())
    }

    /// A message that the worker did not take yet is work for it. The inbox first: the worker sets its level before it takes one.
    pub(super) fn level(&self) -> Level {
        let posted = self.inbox.len() > 0;
        match self.status.level.load(Acquire) {
            0 | 1 if posted => Level::Runs,
            0 => Level::Idle,
            1 => Level::Streams,
            2 => Level::Waits,
            _ => Level::Runs,
        }
    }
}

impl Drop for ThreadWorker {
    fn drop(&mut self) {
        self.control.stop();
        self.thread.unpark();
    }
}

fn run_worker<E: Eng>(
    mut cfg: Cfg,
    url: String,
    html: String,
    inline: Option<String>,
    cluster: Option<AgentCluster>,
    live: bool,
    engine: wasmi::Engine,
    idb: crate::browser_navigation_storage::IdbShare,
    emu: Option<crate::emulation::Emulation>,
    control: Test262AgentControl,
    inbox: std::sync::Weak<Mailbox>,
    output: Arc<Mailbox>,
    status: &Status,
) -> bool {
    let Ok(mut browser) = Browser::<E>::make(tree::parse(&html), cfg.browser, cfg.env.eval, cfg.env.heap) else { return false };
    browser.attach_storage(idb.storage());
    if browser.set_document_url(&url).is_err() || browser.set_emulation(emu.as_ref()).is_err() {
        return false;
    }
    if control.is_stopped() { return true; }
    if cluster.is_some() {
        browser.it.start_shared_worker(control.clone());
    }
    let dom = browser.dom.clone();
    crate::browser_wasm::adopt_engine(&dom, engine);
    if cluster.is_some_and(|c| dom.agent_cluster.set(c).is_err()) || dom.kids.worker_parent.set(output).is_err() {
        return false;
    }
    if browser.it.host_scope_o(|it| crate::browser_worker::install_scope(&dom, it)).is_err() {
        return false;
    }
    // In a live page a turn waits for no download, so messages and `terminate()` get through (as in `child_browser`).
    dom.fetch.live.set(live);
    dom.scripts.split.set(live);
    cfg.depth += 1;
    dom.kids.page.set(cfg.hub.new_page());
    cfg.hub.on_thread(dom.kids.page.get());
    *dom.kids.cfg.borrow_mut() = Some(Rc::new(cfg.fork()));
    dom.kids.poll.set(true);
    let current = thread::current();
    let _wake = bare_net::parallel::on_end(move || current.unpark());
    let was_inline = inline.is_some();
    if let Some(text) = inline {
        if browser.configure_fetch(crate::browser_fetch::FetchConfig {
            client: cfg.client.fork(), base_url: Some(url.clone()), limits: cfg.fetch,
        }).is_err() {
            return false;
        }
        if let Err(e) = browser.run_script(&text) {
            status.note(Note::Line(format!("the script threw: {e:?}")));
        }
    }
    let site = crate::browser_doc_url::doc_url(&url).ok().map(|u| bare_net::cookie::site_of(&u));
    let mut result = browser.run_page(PageConfig {
        url, client: cfg.client.fork(), limits: cfg.page.clone(), fetch: Some((cfg.client.fork(), cfg.fetch)),
    });
    let mut script_ran = was_inline || result.scripts_run > 0;
    loop {
        status.take_from(&mut browser, std::mem::take(&mut result.diagnostics));
        if control.is_stopped() || dom.kids.closed.get() { return true; }
        if !matches!(result.stop, Stop::Settled) {
            status.note(Note::Line(format!("stopped: {:?}", result.stop)));
            return false;
        }
        let Some(input) = inbox.upgrade() else { return true };
        // A live worker that waits for its script has no listener yet: its messages stay in the inbox.
        let has_messages = (script_ran || !live) && input.len() > 0;
        let messages = if has_messages {
            status.set(Level::Runs);
            input.take()
        } else {
            Vec::new()
        };
        drop(input);
        for m in messages {
            let _ = browser.it.host_scope_o(|it| dom.deliver(it, m, None));
        }
        let due = browser.next_scheduled_due();
        let work = browser.live_work_of(true);
        if !has_messages && !dom.kids.hub_busy() && work != Some(true) && due.is_none_or(|t| t > browser.now()) {
            if !script_ran && browser.loaded() { return false; }
            let level = match work {
                None => Level::Idle,
                Some(_) if browser.live_work_of(false).is_none() => Level::Streams,
                Some(_) => Level::Waits,
            };
            // The page can be settled now: it looks again.
            if status.set(level) {
                bare_net::parallel::wake();
            }
            // The idle collection of the worker (`Browser::idle_due`) wakes it too.
            let idle = browser.idle_due().map(|d| d.saturating_duration_since(std::time::Instant::now()));
            match due.map(|t| Duration::from_secs_f64(((t - browser.now()) / 1000.0).clamp(0.0, 60.0))) {
                Some(d) => thread::park_timeout(idle.map_or(d, |i| i.min(d))),
                None => match idle {
                    Some(i) => thread::park_timeout(i),
                    None => thread::park(),
                },
            }
            if control.is_stopped() { return true; }
            let _ = browser.idle_collect();
            // Any end of a download wakes each worker: look first, and run a turn only for work of this one.
            if live {
                continue;
            }
        } else {
            status.set(Level::Runs);
        }
        let mut client = cfg.client.fork();
        client.set_site(site.clone());
        result = browser.resume_page(client, cfg.page.clone(), &[]);
        script_ran |= result.scripts_run > 0;
    }
}
