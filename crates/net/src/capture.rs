//! Bodies that an agent reads back (`docs/internal/design-network-control.md`, Design 1, option A).
//!
//! Off by default: a request then costs one relaxed load. While on, `Client::start` copies the request body and wraps the reply body
//! (the decoded text that the page sees). The copy of one body has at most `max` bytes. Finished copies go into a ring of `RING` bytes in all;
//! the oldest copy goes first. Nothing goes to disk. A session has one `Capture`, and its forks share it.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The bytes that all copies hold, at most.
pub const RING: usize = 8 << 20;
/// The bytes of one body, by default.
pub const DEFAULT_MAX: usize = 1 << 20;
/// A copy costs this much more than its bytes: it stops a million tiny bodies from costing nothing.
const OVERHEAD: usize = 256;
/// The numbers of the copies that the ring dropped, to name the cause when a reader asks for one.
const GONE: usize = 1024;

/// One side of a request: its first bytes, and what was seen.
#[derive(Clone, Default, Debug)]
pub struct Part {
    pub bytes: Vec<u8>,
    /// The bytes that passed, also those that were not kept.
    pub total: u64,
    /// The body came to its end. False: the page left, or the read failed.
    pub ended: bool,
    pub content_type: String,
}

impl Part {
    /// The copy holds less than the body had.
    pub fn truncated(&self) -> bool {
        (self.bytes.len() as u64) < self.total
    }
}

#[derive(Clone, Default, Debug)]
pub struct Entry {
    pub id: u64,
    pub method: String,
    pub status: u16,
    pub req: Option<Part>,
    pub res: Option<Part>,
}

impl Entry {
    fn held(&self) -> usize {
        OVERHEAD + self.req.iter().chain(&self.res).map(|p| p.bytes.len()).sum::<usize>()
    }
}

struct State {
    max: usize,
    contains: Option<String>,
    /// The first request number that capture saw while on.
    from: u64,
    ring: VecDeque<Entry>,
    held: usize,
    gone: VecDeque<u64>,
}

pub struct Capture {
    on: AtomicBool,
    st: Mutex<State>,
}

impl Default for Capture {
    fn default() -> Self {
        Capture { on: AtomicBool::new(false), st: Mutex::new(State { max: DEFAULT_MAX, contains: None, from: 0, ring: VecDeque::new(), held: 0, gone: VecDeque::new() }) }
    }
}

/// Which side of a request.
#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Request,
    Response,
}

impl Capture {
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Turn capture on for the requests that start from now. `max` is the bytes kept of each body (at most `RING`). `contains` keeps only
    /// URLs with this text. Calling it again changes both and keeps what the ring holds.
    pub fn arm(&self, max: Option<usize>, contains: Option<String>, from: u64) {
        let mut st = self.st();
        st.max = max.unwrap_or(DEFAULT_MAX).clamp(1, RING);
        st.contains = contains.filter(|c| !c.is_empty());
        if !self.on() {
            st.from = from;
        }
        self.on.store(true, Ordering::Relaxed);
    }

    /// Turn capture off and drop every copy. Gives the bytes that it held.
    pub fn disarm(&self) -> usize {
        self.on.store(false, Ordering::Relaxed);
        let mut st = self.st();
        let held = st.held;
        st.ring.clear();
        st.gone.clear();
        st.held = 0;
        held
    }

    /// The bytes that the ring holds.
    pub fn held(&self) -> usize {
        self.st().held
    }

    /// The bytes kept of each body, if a request with this URL is captured now.
    pub fn wants(&self, url: &str) -> Option<usize> {
        let st = self.st();
        st.contains.as_deref().is_none_or(|c| url.contains(c)).then_some(st.max)
    }

    /// Add one side of request `id` to the ring.
    pub fn put(&self, id: u64, method: &str, status: u16, side: Side, part: Part) {
        let mut st = self.st();
        let at = match st.ring.iter().rposition(|e| e.id == id) {
            Some(at) => at,
            None => {
                st.ring.push_back(Entry { id, method: method.to_string(), ..Entry::default() });
                st.ring.len() - 1
            }
        };
        let before = st.ring[at].held();
        let e = &mut st.ring[at];
        if status != 0 {
            e.status = status;
        }
        match side {
            Side::Request => e.req = Some(part),
            Side::Response => e.res = Some(part),
        }
        let after = e.held();
        st.held = st.held + after - before;
        while st.held > RING {
            let Some(old) = st.ring.pop_front() else { break };
            st.held -= old.held();
            st.gone.push_back(old.id);
            if st.gone.len() > GONE {
                st.gone.pop_front();
            }
        }
    }

    /// The copy of request `id`, or why there is none.
    pub fn get(&self, id: u64) -> Result<Entry, String> {
        let st = self.st();
        if let Some(e) = st.ring.iter().rfind(|e| e.id == id) {
            return Ok(e.clone());
        }
        Err(if st.gone.contains(&id) {
            format!("no body for #{id}: the ring dropped it (it holds {} MiB at most; read bodies sooner or use a smaller max_bytes)", RING >> 20)
        } else if id < st.from || st.from == 0 {
            format!("no body for #{id}: capture was off when the request ran")
        } else {
            format!("no body for #{id}: its URL did not match url_contains, or the request had no body")
        })
    }
}
