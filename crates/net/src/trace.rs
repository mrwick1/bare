//! Timing of each request. Off unless the environment variable `BARE_NET_TRACE` is set.
//!
//! When it is off, a request costs one read of a `OnceLock` and no clock read. A caller prints the records with `dump`.
//! One record per request: the wait before it started, DNS, TCP connect, TLS handshake, time to the first byte (the
//! head of the reply), body time, and whether the connection was reused. The times are in microseconds.
//! Two counters give what the main thread did with nothing to run: `blocked` (inside a network call) and `slept`.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

static ON: OnceLock<bool> = OnceLock::new();

pub fn on() -> bool {
    *ON.get_or_init(|| std::env::var_os("BARE_NET_TRACE").is_some())
}

/// Turn tracing on for this process (a test driver reads the records with `take`). Call it before the first request: after the first
/// `on`, it changes nothing. Gives whether tracing is on.
pub fn enable() -> bool {
    let _ = ON.set(true);
    on()
}

/// The records so far, oldest first. Clears them and the marks (a driver that runs for a long time reads only the records).
pub fn take() -> Vec<Rec> {
    MARKS.lock().unwrap().clear();
    let mut recs = std::mem::take(&mut *RECS.lock().unwrap());
    recs.sort_by_key(|r| r.at);
    recs
}

/// The records of one session. A client that has one (`Client::use_log`) and its forks write here, not in the process-wide list, so
/// a session reads only its own requests.
#[derive(Default, Debug)]
pub struct Log(Mutex<Vec<Rec>>);

impl Log {
    /// The records so far, oldest first. Clears them and the marks, as `take` does.
    pub fn take(&self) -> Vec<Rec> {
        MARKS.lock().unwrap().clear();
        let mut recs = std::mem::take(&mut *self.0.lock().unwrap());
        recs.sort_by_key(|r| r.at);
        recs
    }
}

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// One request. Fields are in microseconds. `at` is the start, from the first trace call of the process.
#[derive(Default, Clone, Debug)]
pub struct Rec {
    /// The number of the request in this process (from 1; 0 when tracing was off). `capture` keys the bodies by it.
    pub id: u64,
    /// The route that answered or failed this request (`routes.rs`), or 0.
    pub mock: u64,
    pub url: String,
    pub at: u64,
    pub wait: u64,
    pub dns: u64,
    pub tcp: u64,
    pub tls: u64,
    pub ttfb: u64,
    pub body: u64,
    pub bytes: u64,
    pub reused: bool,
    pub status: u16,
    /// The reply came over HTTP/2.
    pub h2: bool,
    /// The reply came from the cache of the client: no request went out, and there are no times.
    pub cached: bool,
    /// Why the request failed (`cause::describe`), when it did. A record of a failed try has no status.
    pub error: Option<String>,
    /// The list that `push` writes this record to: the log of the client that made the request. `None`: the process-wide list.
    pub sink: Option<Arc<Log>>,
}

thread_local! {
    static WANTED: Cell<Option<Instant>> = const { Cell::new(None) };
    static LAST: Cell<u64> = const { Cell::new(0) };
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// The number that the next record gets. A body with a number below it was not seen by a reader that asks now.
pub fn next_id() -> u64 {
    NEXT.load(Ordering::Relaxed)
}

/// A new request number, for a request that has no record (tracing is off but a capture is on).
pub fn alloc_id() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The number of the record that this thread began last, or 0 after `forget_last` (or while tracing is off).
pub fn last_id() -> u64 {
    LAST.with(Cell::get)
}

pub fn forget_last() {
    LAST.with(|l| l.set(0));
}

/// The next request of this thread was wanted at `t`: the time between `t` and its start is its queue wait.
pub fn wanted(t: Instant) {
    if on() {
        WANTED.with(|w| w.set(Some(t)));
    }
}

/// A clock for one phase. `lap` gives the time since the last lap, and is zero when tracing is off.
pub struct Clock(Option<Instant>);

impl Clock {
    pub fn new() -> Clock {
        Clock(on().then(Instant::now))
    }
    pub fn lap(&mut self) -> u64 {
        match &mut self.0 {
            Some(t) => {
                let now = Instant::now();
                let us = now.duration_since(*t).as_micros() as u64;
                *t = now;
                us
            }
            None => 0,
        }
    }
}

impl Default for Clock {
    fn default() -> Self {
        Clock::new()
    }
}

/// A record that starts now (None when tracing is off). It takes the wait of `wanted`, and goes to `log` when it is pushed.
pub fn begin(log: Option<&Arc<Log>>, url: impl FnOnce() -> String) -> Option<Box<Rec>> {
    if !on() {
        return None;
    }
    let now = Instant::now();
    let wait = WANTED.with(|w| w.take()).or(*PAGE.lock().unwrap()).map_or(0, |t| now.saturating_duration_since(t).as_micros() as u64);
    let id = alloc_id();
    LAST.with(|l| l.set(id));
    Some(Box::new(Rec { id, sink: log.cloned(), url: url(), at: now.duration_since(epoch()).as_micros() as u64, wait, ..Rec::default() }))
}

static PAGE: Mutex<Option<Instant>> = Mutex::new(None);

/// A page starts now: a request with no `wanted` time counts its wait from here (a script that the parser found).
pub fn page_start() {
    if on() {
        *PAGE.lock().unwrap() = Some(Instant::now());
    }
}

static MARKS: Mutex<Vec<(u64, u64, String)>> = Mutex::new(Vec::new());

/// A named point on the timeline, with the time that the step before it took (`us`). For page code: scripts, parsing.
pub fn mark(name: impl FnOnce() -> String, us: u64) {
    if on() {
        MARKS.lock().unwrap().push((Instant::now().duration_since(epoch()).as_micros() as u64, us, name()));
    }
}

static PROBE: Mutex<Option<String>> = Mutex::new(None);

/// A script that the page loader runs after each round while tracing is on, until it gives `true`. Then the loader marks
/// "probe". A measurement tool sets it to find when the data of an app is in the DOM. `None` clears it.
pub fn set_probe(js: Option<String>) {
    *PROBE.lock().unwrap() = js;
}

/// The probe, while tracing is on.
pub fn probe() -> Option<String> {
    if !on() {
        return None;
    }
    PROBE.lock().unwrap().clone()
}

static RECS: Mutex<Vec<Rec>> = Mutex::new(Vec::new());
static BLOCKED: AtomicU64 = AtomicU64::new(0);
static SLEPT: AtomicU64 = AtomicU64::new(0);

pub fn push(mut rec: Rec) {
    match rec.sink.take() {
        Some(log) => log.0.lock().unwrap().push(rec),
        None => RECS.lock().unwrap().push(rec),
    }
}

/// Run `f` and count its time as blocked in the network. Call it on the thread that would otherwise run page code.
pub fn blocked<T>(f: impl FnOnce() -> T) -> T {
    if !on() {
        return f();
    }
    let t = Instant::now();
    let out = f();
    BLOCKED.fetch_add(t.elapsed().as_micros() as u64, Ordering::Relaxed);
    out
}

/// The time counted by `blocked` so far, in microseconds (it is not cleared).
pub fn blocked_us() -> u64 {
    BLOCKED.load(Ordering::Relaxed)
}

/// Count a sleep of the main thread (it waited for a timer).
pub fn slept(d: Duration) {
    if on() {
        SLEPT.fetch_add(d.as_micros() as u64, Ordering::Relaxed);
    }
}

/// Print the records and the two counters to stderr, one tab separated line each, and clear them. Does nothing when off.
pub fn dump() {
    if !on() {
        return;
    }
    let mut recs = std::mem::take(&mut *RECS.lock().unwrap());
    recs.sort_by_key(|r| r.at);
    eprintln!("net\tat_us\twait_us\tdns_us\ttcp_us\ttls_us\tttfb_us\tbody_us\tbytes\treused\tstatus\tproto\turl");
    for r in recs {
        eprintln!("net\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", r.at, r.wait, r.dns, r.tcp, r.tls, r.ttfb, r.body, r.bytes, r.reused as u8, r.status, if r.h2 { "h2" } else { "h1" }, r.url);
    }
    for (at, us, name) in std::mem::take(&mut *MARKS.lock().unwrap()) {
        eprintln!("mark\t{at}\t{us}\t{name}");
    }
    eprintln!("blocked_us\t{}\nslept_us\t{}", BLOCKED.swap(0, Ordering::Relaxed), SLEPT.swap(0, Ordering::Relaxed));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A driver calls `take` after each step for hours: the marks must not pile up (S5 retention, 9.6 KiB for each journey).
    #[test]
    fn take_clears_the_marks() {
        MARKS.lock().unwrap().push((0, 0, "a".into()));
        let _ = take();
        assert!(MARKS.lock().unwrap().is_empty());
    }
}
