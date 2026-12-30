//! The port hub: where a `MessagePort` pair that is split across pages keeps its messages (step 3c of `docs/internal/design-gmail-frames.md`).
//!
//! One hub is shared by all the pages of one top page (`Cfg::hub` in `browser_child.rs`). It holds data only: no JS object, no `ObjId`.
//! A page has its own heap, so a message to a port of another page cannot be queued in that port. It waits here until the owner page takes it.
//!
//! An end is one side of a port pair that is split across pages. It has an id from the hub, an owner (a page number, or `None` while the
//! port is in flight between two pages) and a queue of wires. A wire is a message as data: the heap-free `State`, the transfer list (it
//! holds no `Transfer::Port`) and the byte cost. The owner page maps the id to its port object (`Sched::ends`). A port in a page has `me`
//! (its own end) and `remote` (the end of its peer).
//!
//! Order. The wires of one end leave in the order they came in. A port that moves keeps its undelivered messages: they go back to the
//! front of its queue.
//!
//! Cost. A page that never moves a port to another page never makes an end. The counters `wires` and `bytes` are the only state that
//! the drivers read for each round.
//!
//! Broadcast. A `BroadcastChannel` of a page with a hub also has an end, listed under its origin and name (`join`). A message goes as one wire
//! to each listed end of another page (`peers`); the wire carries the origin of the sender. The list drops ends that are gone when it is read.
//!
//! Removal. An end goes when its port closes, when the GC drops its port, when its owner page ends, and when a message that carried it is
//! dropped (`release`). A send to a missing end is dropped with no error.
use crate::browser_navigation_state::Transfer;
use bare_js_api::{Cloned, Moved};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed}};

/// A message for an end, as data.
pub(crate) struct Wire {
    pub cloned: Cloned,
    pub error: bool,
    /// The byte cost in the queue of a port (`16 + cloned.cost()`).
    pub bytes: usize,
    /// The origin of the sender of a `BroadcastChannel` message. `None` for a port.
    pub origin: Option<Arc<str>>,
}

struct End {
    /// The page that holds the port. `None`: the port is in flight.
    owner: Option<u32>,
    queue: VecDeque<Wire>,
}

#[derive(Default)]
struct Ends {
    pages: u32,
    next: u64,
    ends: HashMap<u64, End>,
    /// The pages that run on a thread of their own (`browser_child_thread.rs`).
    threads: Vec<u32>,
}

#[derive(Default)]
pub(crate) struct PortHub {
    threaded: AtomicBool,
    /// The wires that wait in all the ends.
    wires: AtomicUsize,
    bytes: AtomicUsize,
    st: Mutex<Ends>,
    /// The ends of the `BroadcastChannel`s, by origin, a newline and the name.
    chans: Mutex<HashMap<Box<str>, Vec<u64>>>,
}

fn ends_of(xf: &[Moved]) -> impl Iterator<Item = u64> + '_ {
    xf.iter().filter_map(|m| match m {
        Moved::Host(b) => match b.downcast_ref::<Transfer>() {
            Some(Transfer::End { me, .. }) => Some(*me),
            _ => None,
        },
        Moved::Buffer(_) | Moved::Data(_) => None,
    })
}

impl PortHub {
    pub(crate) fn enable_thread_wake(&self) {
        self.threaded.store(true, Relaxed);
    }

    pub(crate) fn has_pending_for(&self, page: u32) -> bool {
        self.st.lock().unwrap().ends.values().any(|end| end.owner == Some(page) && !end.queue.is_empty())
    }

    /// The page `page` runs on a thread of its own: it takes its wires itself.
    pub(crate) fn on_thread(&self, page: u32) {
        self.st.lock().unwrap().threads.push(page);
    }

    /// Does each wire that waits go to a page on a thread of its own, or to a port that is on its way to one? Then this thread has nothing
    /// to take.
    pub(crate) fn waits_for_threads(&self) -> bool {
        let s = self.st.lock().unwrap();
        !s.threads.is_empty() && s.ends.values().filter(|e| !e.queue.is_empty()).all(|e| e.owner.is_none_or(|p| s.threads.contains(&p)))
    }

    /// Does a wire wait?
    #[inline]
    pub(crate) fn busy(&self) -> bool {
        self.wires.load(Relaxed) > 0
    }

    pub(crate) fn wires(&self) -> usize {
        self.wires.load(Relaxed)
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes.load(Relaxed)
    }

    /// A number for a new page. The top page is 0 and never asks.
    pub(crate) fn new_page(&self) -> u32 {
        let mut s = self.st.lock().unwrap();
        s.pages += 1;
        s.pages
    }

    pub(crate) fn new_end(&self, owner: Option<u32>) -> u64 {
        let mut s = self.st.lock().unwrap();
        s.next += 1;
        let id = s.next;
        s.ends.insert(id, End { owner, queue: VecDeque::new() });
        id
    }

    pub(crate) fn has(&self, end: u64) -> bool {
        self.st.lock().unwrap().ends.contains_key(&end)
    }

    pub(crate) fn set_owner(&self, end: u64, owner: Option<u32>) {
        if let Some(e) = self.st.lock().unwrap().ends.get_mut(&end) {
            e.owner = owner;
        }
    }

    /// Check limits and queue under one lock. A dropped message gives back its moved items.
    pub(crate) fn push(&self, end: u64, w: Wire, max_messages: usize, max_bytes: usize) -> Result<(), (Wire, Option<&'static str>)> {
        let mut s = self.st.lock().unwrap();
        let Some(e) = s.ends.get_mut(&end) else { return Err((w, None)) };
        if self.wires() >= max_messages {
            return Err((w, Some("messages")));
        }
        if self.bytes().saturating_add(w.bytes) > max_bytes {
            return Err((w, Some("message-bytes")));
        }
        self.wires.fetch_add(1, Relaxed);
        self.bytes.fetch_add(w.bytes, Relaxed);
        e.queue.push_back(w);
        drop(s);
        if self.threaded.load(Relaxed) {
            bare_net::parallel::wake();
        }
        Ok(())
    }

    /// Put wires back in front of the queue, in their order (the undelivered messages of a port that moves).
    pub(crate) fn prepend(&self, end: u64, ws: Vec<Wire>) {
        let mut s = self.st.lock().unwrap();
        let Some(e) = s.ends.get_mut(&end) else { return };
        for w in ws.into_iter().rev() {
            self.wires.fetch_add(1, Relaxed);
            self.bytes.fetch_add(w.bytes, Relaxed);
            e.queue.push_front(w);
        }
    }

    pub(crate) fn pop(&self, end: u64) -> Option<Wire> {
        let mut state = self.st.lock().unwrap();
        let w = state.ends.get_mut(&end)?.queue.pop_front()?;
        self.wires.fetch_sub(1, Relaxed);
        self.bytes.fetch_sub(w.bytes, Relaxed);
        Some(w)
    }

    /// Remove the ends in `todo` and the ends that their queued wires carry.
    fn remove_all(&self, s: &mut Ends, mut todo: Vec<u64>) {
        while let Some(id) = todo.pop() {
            let Some(e) = s.ends.remove(&id) else { continue };
            for w in e.queue {
                self.wires.fetch_sub(1, Relaxed);
                self.bytes.fetch_sub(w.bytes, Relaxed);
                todo.extend(ends_of(w.cloned.moved()));
            }
        }
    }

    pub(crate) fn remove_end(&self, end: u64) {
        let mut s = self.st.lock().unwrap();
        self.remove_all(&mut s, vec![end]);
    }

    /// The ports of a message that is dropped never arrive: their ends go.
    pub(crate) fn release(&self, xf: &[Moved]) {
        if ends_of(xf).next().is_some() {
            let mut s = self.st.lock().unwrap();
            self.remove_all(&mut s, ends_of(xf).collect());
        }
    }

    /// List the end of a `BroadcastChannel`.
    pub(crate) fn join(&self, origin: &str, name: &str, end: u64) {
        self.chans.lock().unwrap().entry(format!("{origin}\n{name}").into()).or_default().push(end);
    }

    /// The live ends of the channels `origin` and `name` in pages other than `page`, oldest first.
    pub(crate) fn peers(&self, origin: &str, name: &str, page: u32) -> Vec<u64> {
        let mut chans = self.chans.lock().unwrap();
        let key = format!("{origin}\n{name}");
        let Some(list) = chans.get_mut(key.as_str()) else { return Vec::new() };
        let s = self.st.lock().unwrap();
        list.retain(|e| s.ends.contains_key(e));
        let out = list.iter().copied().filter(|e| s.ends[e].owner != Some(page)).collect();
        if list.is_empty() {
            chans.remove(key.as_str());
        }
        out
    }

    /// A page ends: its ends go.
    pub(crate) fn drop_page(&self, page: u32) {
        let mut s = self.st.lock().unwrap();
        s.threads.retain(|&p| p != page);
        if s.ends.is_empty() {
            return;
        }
        let gone: Vec<u64> = s.ends.iter().filter(|(_, e)| e.owner == Some(page)).map(|(&id, _)| id).collect();
        self.remove_all(&mut s, gone);
    }
}


#[cfg(test)]
#[path = "browser_port_hub_thread_tests.rs"]
mod thread_tests;
