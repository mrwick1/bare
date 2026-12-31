//! Requests on worker threads. A page asks for many files that do not depend on each other. One at a time, each costs a round
//! trip (about 40 ms to the staging server), so 17 files cost 17 round trips. `Client::spawn` runs a request on a worker thread
//! and gives a `Task` to wait on, so the caller can start many and take the results in the order that it wants.
//!
//! - At most `MAX_WORKERS` run at once for a client and all its forks (`Client::fork`). More jobs wait in a queue, which is not
//!   bounded here: the caller bounds what it starts. An HTTP/2 server takes many requests on one connection, up to its
//!   `SETTINGS_MAX_CONCURRENT_STREAMS` (`h2.rs` waits above it). Chrome opens 6 connections for each server with HTTP/1.1, and so
//!   do we (`MAX_PER_SERVER`, in `http.rs`): a worker waits for one of them.
//! - A worker thread waits `PARK` for a job, then ends. A parked worker uses no CPU. A page that asks for files a few at a time
//!   starts at most `MAX_WORKERS` threads, not one for each file.
//! - The workers use the connection pool of the client: a connection that a worker is done with serves the next request.
//! - Callers use workers only after a reply was slow to start (`parallel_pays`): on a fast link the thread costs more than it saves.
//! - At most `MAX_CONNECTING` connections are set up at once for each server (`Gate`). A burst of new connections to one server loses
//!   SYN packets on staging, and each lost one costs a retry after about 1 s. Measured there: 6 at once, 2 to 4 were late; 2 at once,
//!   none. The count is for each server, so a host that never answers holds its own two slots and no other server waits for it. The first set-up to a new https server runs alone.
//! - A waiting caller sleeps on a condition variable. Nothing polls.

use crate::http::{Client, Server};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Worker threads at once for one client and its forks. A worker blocks on its request, so this is the number of requests in flight.
/// A replay of github.com with 400 ms of latency per request loaded in 9.7 s with 6, 5.0 s with 32 and 3.9 s with 128. Peak RSS rose
/// from 151 to 156 MiB.
pub const MAX_WORKERS: usize = 128;

/// HTTP/1.1 connections in use at once to one server, as in Chrome.
pub const MAX_PER_SERVER: usize = 6;

/// Give glibc two malloc arenas, not up to 8 for each core. Each worker thread of a page took an arena of its own, and the memory
/// that it freed there stayed in it: the page thread could not use it, and the next worker took a new arena. In 15 runs of one journey
/// in one process, RSS went from 96 to 121 MiB while the live heap stayed under 2 MiB. With two arenas (the page thread's and one shared
/// by the workers) it stays at about 105 MiB, and a run takes the same time. A window (`window`) gets one arena: its page runs on the
/// window thread, next to the driver thread and the workers, and with two arenas the memory that one of the three freed stayed
/// unused. In 50 runs of the login journey of the fixture app in `cage`, peak RSS fell from 37 to 40 MiB to 28 to 32 MiB (headless:
/// 17 to 18 MiB), and a journey of 1 MB of scripts peaked about 2 MiB lower. The time of a run did not change. Call it first in `main`,
/// before a thread starts. A set `MALLOC_ARENA_MAX` wins, so a measurement can choose another count. Other targets: nothing.
pub fn limit_malloc_arenas(window: bool) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        unsafe extern "C" {
            fn mallopt(param: i32, value: i32) -> i32;
        }
        // SAFETY: glibc; `M_ARENA_MAX` is -8. It sets a limit and touches no memory.
        unsafe { mallopt(-8, if window { 1 } else { 2 }) };
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = window;
}

/// How long a worker with no job waits for one before its thread ends.
const PARK: Duration = Duration::from_secs(1);

/// A reply that takes this long to start (request sent to the first byte) means that the server is far: files asked together gain by running together.
/// On a fast link (loopback, a LAN) a worker thread costs more than the round trip that it hides.
pub const SLOW_HEAD: Duration = Duration::from_millis(10);

/// Connections that may be set up (DNS, TCP and TLS) at once to one server, for one client and its forks.
pub const MAX_CONNECTING: usize = 2;

type Job = Box<dyn FnOnce(&mut Client) + Send>;

#[derive(Default)]
pub struct Workers {
    state: Mutex<State>,
    /// A parked worker waits on it for a job.
    wake: Condvar,
    /// `drain` waits on it until no job is queued or running.
    idle: Condvar,
    /// A reply took `SLOW_HEAD` or more to start. Set once, for this client and its forks.
    slow: AtomicBool,
    pub(crate) connecting: Gate,
}

/// A counter with a limit for each key. `enter` waits while the limit of its key is reached. The map has an entry only for a key that
/// has a holder or a waiter, so it is empty at rest. Each entry has its own condition variable (all on the one mutex): `notify_one`
/// then wakes a waiter for the same key, and a waiter for another key never takes the wake-up.
///
/// `lone` is for a server that may speak HTTP/2 and that has no session yet. The first set-up of a new entry then runs alone. If the server
/// chooses `h2`, the others find its session and open nothing: a page with 20 new origins opens 20 connections, not 40. When the first
/// set-up ends (with a session, a plain connection or an error), the limit of the entry is `MAX_CONNECTING`.
#[derive(Default)]
pub(crate) struct Gate {
    keys: Mutex<HashMap<Server, Entry>>,
}

struct Entry {
    inside: usize,
    waiting: usize,
    limit: usize,
    free: Arc<Condvar>,
}

pub(crate) struct Inside<'a>(&'a Gate, Server);

impl Gate {
    pub(crate) fn enter(&self, key: &Server, lone: bool) -> Inside<'_> {
        let mut keys = self.keys.lock().unwrap();
        loop {
            let entry = match keys.get_mut(key) {
                Some(entry) => entry,
                None => keys.entry(key.clone()).or_insert(Entry { inside: 0, waiting: 0, limit: if lone { 1 } else { MAX_CONNECTING }, free: Arc::default() }),
            };
            if entry.inside < entry.limit {
                entry.inside += 1;
                return Inside(self, key.clone());
            }
            // The entry stays while `waiting` is above 0.
            entry.waiting += 1;
            let free = entry.free.clone();
            keys = free.wait(keys).unwrap();
            keys.get_mut(key).unwrap().waiting -= 1;
        }
    }

    #[cfg(test)]
    pub(crate) fn keys(&self) -> usize {
        self.keys.lock().unwrap().len()
    }
}

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        let mut keys = self.0.keys.lock().unwrap();
        let entry = keys.get_mut(&self.1).unwrap();
        entry.inside -= 1;
        // The first set-up of a lone entry is over: all the slots are free for the waiters.
        let first = std::mem::replace(&mut entry.limit, MAX_CONNECTING) < MAX_CONNECTING;
        if entry.waiting > 0 {
            if first {
                entry.free.notify_all();
            } else {
                entry.free.notify_one();
            }
        } else if entry.inside == 0 {
            keys.remove(&self.1);
        }
    }
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    running: usize,
    /// Workers parked on `wake`.
    parked: usize,
    /// Jobs that are queued or running.
    active: usize,
}

enum Slot<R> {
    Waiting,
    Done(R),
    /// The job panicked, or was dropped before it ran.
    Lost,
}

/// The result of a job that runs on a worker thread. The second field is the due time on the virtual clock (`vclock.rs`), when it is on.
pub struct Task<R>(Arc<(Mutex<Slot<R>>, Condvar)>, Option<f64>);

impl<R: Send> crate::vclock::Ended for (Mutex<Slot<R>>, Condvar) {
    fn wait_ended(&self) {
        let mut slot = self.0.lock().unwrap();
        while matches!(*slot, Slot::Waiting) {
            slot = self.1.wait(slot).unwrap();
        }
    }
}

impl<R> Task<R> {
    /// Has the job ended (with a result, or lost)? Then `wait` does not block. On the virtual clock the job must also be due: the
    /// clock never passes the due time of a job that has not ended, so a job that is due has ended.
    pub fn done(&self) -> bool {
        !matches!(*self.0.0.lock().unwrap(), Slot::Waiting) && self.1.is_none_or(|due| crate::vclock::now() >= due)
    }

    /// Wait for the result. `None` when the job was lost (it panicked, or no thread could start). On the virtual clock the wait moves the
    /// clock to the due time of the job.
    pub fn wait(self) -> Option<R> {
        if let Some(due) = self.1 {
            crate::vclock::advance_to(due);
        }
        let (slot, ready) = &*self.0;
        let mut slot = slot.lock().unwrap();
        loop {
            match std::mem::replace(&mut *slot, Slot::Lost) {
                Slot::Done(r) => return Some(r),
                Slot::Lost => return None,
                Slot::Waiting => *slot = Slot::Waiting,
            }
            slot = ready.wait(slot).unwrap();
        }
    }
}

/// Marks a task as lost when its job ends without a result (a panic, or the job is dropped unrun).
struct Finish<R>(Arc<(Mutex<Slot<R>>, Condvar)>);

impl<R> Finish<R> {
    fn set(&self, to: Slot<R>) {
        *self.0.0.lock().unwrap() = to;
        self.0.1.notify_all();
        ended();
    }
}

type Hook = Arc<dyn Fn() + Send + Sync>;

/// The hooks of `on_end`, with the id of each. One for each page loop that sleeps until a wake.
static ON_END: Mutex<Vec<(u64, Hook)>> = Mutex::new(Vec::new());
static NEXT_HOOK: AtomicU64 = AtomicU64::new(0);

/// A hook of `on_end`. Dropping it removes the hook.
pub struct EndHook(u64);

impl Drop for EndHook {
    fn drop(&mut self) {
        ON_END.lock().unwrap().retain(|(id, _)| *id != self.0);
    }
}

/// Call `f` from the worker thread each time a task ends (with a result, or lost), and at each `wake`. A page loop uses it to wake,
/// so that it need not poll `Task::done`. Each loop has its own hook; it lives as long as the handle. `f` must not block.
pub fn on_end(f: impl Fn() + Send + Sync + 'static) -> EndHook {
    let id = NEXT_HOOK.fetch_add(1, Ordering::Relaxed);
    ON_END.lock().unwrap().push((id, Arc::new(f)));
    EndHook(id)
}

/// Call the hooks of `on_end` from a thread that is not a worker: a WebSocket reader that has a message for the page.
pub fn wake() {
    ended();
}

/// How many times a job ended or `wake` was called, and the lock and condition variable that `wait_end` sleeps on.
static ENDS: AtomicU64 = AtomicU64::new(0);
static ENDS_LOCK: Mutex<()> = Mutex::new(());
static ENDS_WAKE: Condvar = Condvar::new();

/// The count that `wait_end` compares with. Read it before the look that finds the work: an end after it is not lost.
pub fn ends() -> u64 {
    ENDS.load(Ordering::SeqCst)
}

/// Sleep until `until`, or until a job ends or `wake` is called after the count was `seen` (`ends`). Gives false at `until`. A caller that
/// polls the work of a page uses it as its sleep, so that a reply ends the sleep at once. Any end wakes it, also one of another page:
/// the caller looks again, and sleeps again.
pub fn wait_end(seen: u64, until: Instant) -> bool {
    let mut g = ENDS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    while ends() == seen {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        g = ENDS_WAKE.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    true
}

fn ended() {
    // The lock orders the count before the wait of a caller that read the old count: it cannot sleep after this notify.
    ENDS.fetch_add(1, Ordering::SeqCst);
    drop(ENDS_LOCK.lock().unwrap_or_else(|e| e.into_inner()));
    ENDS_WAKE.notify_all();
    let hooks: Vec<Hook> = ON_END.lock().unwrap().iter().map(|(_, f)| f.clone()).collect();
    for f in hooks {
        f();
    }
}

impl<R> Drop for Finish<R> {
    fn drop(&mut self) {
        let mut slot = self.0.0.lock().unwrap();
        if matches!(*slot, Slot::Waiting) {
            *slot = Slot::Lost;
            self.0.1.notify_all();
            drop(slot);
            ended();
        }
    }
}

impl Client {
    /// Has a reply been slow to start (`SLOW_HEAD`)? Then running requests together pays. Callers that choose between a worker and
    /// their own thread read it; `spawn` does not.
    pub fn parallel_pays(&self) -> bool {
        self.workers.slow.load(Ordering::Relaxed)
    }

    /// Note how long a reply took to start.
    pub(crate) fn note_head(&self, took: Duration) {
        if took >= SLOW_HEAD && !self.parallel_pays() {
            self.workers.slow.store(true, Ordering::Relaxed);
        }
    }

    /// Run `job` on a worker thread, with a client that shares the pool of this one. Jobs start in the order given.
    pub fn spawn<R: Send + 'static>(&self, job: impl FnOnce(&mut Client) -> R + Send + 'static) -> Task<R> {
        self.spawn_at(None, job)
    }

    /// Preserve the initiation time of a request that waited in a caller's queue before it could be dispatched.
    pub fn spawn_at<R: Send + 'static>(&self, initiated: Option<Instant>, job: impl FnOnce(&mut Client) -> R + Send + 'static) -> Task<R> {
        let task = Arc::new((Mutex::new(Slot::Waiting), Condvar::new()));
        let finish = Finish(task.clone());
        let due = crate::vclock::start(Arc::downgrade(&(task.clone() as Arc<dyn crate::vclock::Ended>)));
        // A worker is shared by all forks, and it was made for the first one. The job must use the jar and the site of the client that
        // spawned it, or a new profile would send the cookies of an old one. The same holds for the identity: a new session can pretend to be
        // another device.
        let (jar, site, identity) = (self.jar.clone(), self.site.clone(), self.identity.clone());
        let (require_corp, worker_entry) = (self.require_corp.clone(), self.worker_entry.clone());
        // The timing records, the body capture and the mock rules belong to the session that spawned the job, not to the first fork.
        let (log, capture, routes) = (self.log.clone(), self.capture.clone(), self.routes.clone());
        let completions = self.completions.clone();
        // The disk tier too: a session that asked for memory only must not write through the worker of a session that has one.
        let disk = self.disk_tier();
        let queued_at = completions.as_ref().map(|_| self.queued_at.or(initiated).unwrap_or_else(Instant::now));
        let low = self.low;
        let observe_ids = bare_observe::process::context();
        let job: Job = Box::new(move |client| {
            let _context = bare_observe::process::enter(observe_ids);
            client.completions = completions;
            client.queued_at = queued_at;
            client.low = low;
            client.jar = jar;
            client.site = site;
            client.identity = identity;
            client.require_corp = require_corp;
            client.worker_entry = worker_entry;
            client.log = log;
            client.capture = capture;
            client.routes = routes;
            disk(client);
            let r = job(client);
            finish.set(Slot::Done(r));
        });
        let mut st = self.workers.state.lock().unwrap();
        st.active += 1;
        st.queue.push_back(job);
        if st.parked >= st.queue.len() {
            self.workers.wake.notify_one();
        } else if st.running < MAX_WORKERS {
            st.running += 1;
            let mut worker = self.fork();
            // 8 MiB of address space, as the thread of the page: the TLS code needs room. The pages are not used until they are needed.
            // A host serves several agents, each with its own working folder. A pool thread is the thread of no agent: it leaves the folder
            // that it got from the thread that started it. A path that was not made absolute then fails, and never lands in another agent's folder.
            let host = bare_os::ipc::has_own_folder();
            let started = std::thread::Builder::new().stack_size(8 << 20).spawn(move || {
                if host {
                    let _ = bare_os::ipc::own_folder(std::path::Path::new("/"));
                }
                worker.work()
            });
            if started.is_err() {
                st.running -= 1;
                if st.running == 0 {
                    st.active -= st.queue.len();
                    st.queue.clear();
                    // Nobody can run the jobs: drop them, so that their tasks end as lost.
                }
            }
        }
        Task(task, due)
    }

    fn work(&mut self) {
        let workers = self.workers.clone();
        loop {
            let job = {
                let mut st = workers.state.lock().unwrap();
                loop {
                    if let Some(job) = st.queue.pop_front() {
                        break job;
                    }
                    // No job: wait a little for the next one, so that a page that asks for files a few at a time does not start a thread for each.
                    st.parked += 1;
                    let (guard, timeout) = workers.wake.wait_timeout(st, PARK).unwrap();
                    st = guard;
                    st.parked -= 1;
                    if timeout.timed_out() && st.queue.is_empty() {
                        st.running -= 1;
                        return;
                    }
                }
            };
            // A job that panics still ends: `drain` must not wait for it.
            struct Ended<'a>(&'a Workers);
            impl Drop for Ended<'_> {
                fn drop(&mut self) {
                    let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
                    st.active -= 1;
                    if st.active == 0 {
                        self.0.idle.notify_all();
                    }
                }
            }
            let _ended = Ended(&workers);
            job(self);
        }
    }

    /// Wait until every job that `spawn` took (from this client and its forks) has ended, or until `limit` passes. A benchmark that replays
    /// recorded replies calls it before the process ends, so that the work of a picture that is still decoded counts in every run.
    pub fn drain(&self, limit: Duration) {
        let end = Instant::now() + limit;
        let mut st = self.workers.state.lock().unwrap();
        while st.active > 0 {
            let Some(left) = end.checked_duration_since(Instant::now()) else { return };
            st = self.workers.idle.wait_timeout(st, left).unwrap().0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const LATENCY: Duration = Duration::from_millis(100);

    /// A server that waits `LATENCY` before each reply. Gives its port and the number of connections it accepted.
    fn slow_server() -> (u16, Arc<AtomicUsize>) {
        server_after(LATENCY)
    }

    fn server_after(latency: Duration) -> (u16, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let count = accepted.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut seen = Vec::new();
                    let mut piece = [0u8; 1024];
                    loop {
                        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                            match stream.read(&mut piece) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => seen.extend_from_slice(&piece[..n]),
                            }
                        }
                        let at = seen.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                        let path = String::from_utf8_lossy(seen[4..].split(|&b| b == b' ').next().unwrap()).to_string();
                        seen.drain(..at);
                        std::thread::sleep(latency);
                        let body = format!("body of {path}");
                        if stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (port, accepted)
    }

    fn url(port: u16, path: &str) -> bare_url::Url {
        bare_url::Url::parse(&format!("http://127.0.0.1:{port}{path}")).unwrap()
    }

    fn get(client: &mut Client, port: u16, path: &str) -> String {
        String::from_utf8(client.send_once(&crate::http::Request::get(&url(port, path)), 1 << 20).unwrap().body.clone()).unwrap()
    }

    #[test]
    fn many_requests_take_the_latency_times_the_waves_not_the_count() {
        let (port, accepted) = slow_server();
        let client = Client::new();
        let start = Instant::now();
        let tasks: Vec<_> = (0..12).map(|i| client.spawn(move |c| get(c, port, &format!("/{i}")))).collect();
        let bodies: Vec<String> = tasks.into_iter().map(|t| t.wait().unwrap()).collect();
        let took = start.elapsed();
        eprintln!("12 requests at 100 ms: {took:?}");
        // 12 requests, 6 at a time, 100 ms each: two waves.
        assert!(took >= LATENCY * 2 && took < LATENCY * 5, "took {took:?}");
        assert_eq!(bodies, (0..12).map(|i| format!("body of /{i}")).collect::<Vec<_>>());
        // 6 connections, each used twice.
        assert_eq!(accepted.load(Ordering::SeqCst), MAX_PER_SERVER);
    }

    #[test]
    fn the_same_requests_one_by_one_take_the_count_times_the_latency() {
        let (port, _) = slow_server();
        let mut client = Client::new();
        let start = Instant::now();
        for i in 0..4 {
            get(&mut client, port, &format!("/{i}"));
        }
        assert!(start.elapsed() >= LATENCY * 4);
    }

    #[test]
    fn a_fork_reuses_the_connections_of_the_workers() {
        let (port, accepted) = slow_server();
        let client = Client::new();
        let tasks: Vec<_> = (0..6).map(|i| client.spawn(move |c| get(c, port, &format!("/{i}")))).collect();
        tasks.into_iter().for_each(|t| drop(t.wait()));
        assert_eq!(accepted.load(Ordering::SeqCst), 6);
        // A fork shares the cache and the pool: the next request needs no new connection.
        let mut fork = client.fork();
        assert_eq!(get(&mut fork, port, "/x"), "body of /x");
        assert_eq!(accepted.load(Ordering::SeqCst), 6);
    }

    #[test]
    fn a_job_that_panics_is_lost_and_does_not_stop_the_others() {
        let client = Client::new();
        let bad = client.spawn(|_| -> u8 { panic!("a job fails") });
        let good = client.spawn(|_| 7u8);
        assert_eq!(bad.wait(), None);
        assert_eq!(good.wait(), Some(7));
    }

    #[test]
    fn parallel_pays_after_a_slow_reply_and_not_after_a_quick_one() {
        let mut quick = Client::new();
        quick.get(&url(server_after(Duration::ZERO).0, "/a")).unwrap();
        assert!(!quick.parallel_pays());
        let mut slow = Client::new();
        slow.get(&url(slow_server().0, "/a")).unwrap();
        assert!(slow.parallel_pays());
        assert!(slow.fork().parallel_pays(), "a fork shares it");
    }

    #[test]
    fn jobs_that_come_one_by_one_run_on_one_parked_thread() {
        let client = Client::new();
        // A job reports its result before its worker parks again. A job that comes in that gap starts a second thread, so wait for the park.
        let ids: std::collections::HashSet<_> = (0..5)
            .map(|_| {
                let id = client.spawn(|_| std::thread::current().id()).wait().unwrap();
                while client.workers.state.lock().unwrap().parked == 0 {
                    std::thread::yield_now();
                }
                id
            })
            .collect();
        assert_eq!(ids.len(), 1);
    }

    #[test]
    fn no_worker_thread_stays_after_the_park_time_when_the_queue_is_empty() {
        let client = Client::new();
        client.spawn(|_| 1).wait();
        let start = Instant::now();
        while client.workers.state.lock().unwrap().running != 0 {
            assert!(start.elapsed() < Duration::from_secs(2), "a worker did not end");
            std::thread::yield_now();
        }
    }
}
