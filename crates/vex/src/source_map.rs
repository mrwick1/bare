//! The source text of a script: on the heap, or in a read-only file mapping that gives its pages back (`bare_os::spill`).
//!
//! A unit keeps its text for its whole life, but reads it seldom after the load: a lazy compile, `Function.prototype.toString` and a
//! stack line read slices of it. On the heap the text counts as anonymous memory for the life of the realm. A text of at least
//! [`MIN_MAPPED`] bytes goes to the spill file instead: its pages are clean file pages, and [`give_back_all`] (after the load of a unit,
//! and at most once in [`GIVE_BACK_EVERY`] at the end of a collection) takes them out of the process. The next read maps them again
//! from the page cache. A text of at least [`MIN_PACKED`] bytes below that goes to a shared chunk of the spill file instead
//! (`bare_os::spill::pack`): thousands of small texts cost a few mappings, and the same give-back takes their pages out. The file
//! space of a dead small text comes back only when the whole chunk is free. A tiny text, a failed spill and Windows keep the text on
//! the heap.
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// The smallest text that goes to the spill file. A smaller one would waste most of its last page.
pub const MIN_MAPPED: usize = 64 * 1024;
/// The smallest text that goes to a shared chunk. A smaller one costs a system call to write and saves little memory (`eval` of a short
/// string is common).
pub const MIN_PACKED: usize = 256;
/// The least time between two give-backs at the end of a collection.
const GIVE_BACK_EVERY: Duration = Duration::from_secs(2);

/// A source text. A clone shares the text.
#[derive(Clone)]
pub(crate) enum Src {
    Heap(Rc<str>),
    Mapped(Rc<bare_os::spill::Mapped>),
    Packed(Rc<bare_os::spill::Packed>),
}

thread_local! {
    /// The mapped texts of this thread, for [`give_back_all`].
    static LIVE: RefCell<Vec<Weak<bare_os::spill::Mapped>>> = const { RefCell::new(Vec::new()) };
    /// The time of the last [`give_back_due`] that gave back.
    /// This thread made a packed text: the give-back has pages to take.
    static PACKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

impl Src {
    /// A copy of `text`: mapped when it is large and the spill works, packed in a shared chunk when it is small but not tiny, else on
    /// the heap.
    pub(crate) fn new(text: &str) -> Src {
        if text.len() >= MIN_MAPPED
            && let Ok(m) = bare_os::spill::spill(text)
        {
            let m = Rc::new(m);
            LIVE.with_borrow_mut(|live| live.push(Rc::downgrade(&m)));
            return Src::Mapped(m);
        }
        if text.len() >= MIN_PACKED
            && let Ok(p) = bare_os::spill::pack(text)
        {
            PACKED.set(true);
            return Src::Packed(Rc::new(p));
        }
        Src::Heap(text.into())
    }

    #[cfg(test)]
    pub(crate) fn is_mapped(&self) -> bool {
        matches!(self, Src::Mapped(_))
    }

    #[cfg(test)]
    pub(crate) fn is_packed(&self) -> bool {
        matches!(self, Src::Packed(_))
    }

    /// Give the pages of a mapped text back to the OS.
    pub(crate) fn give_back(&self) {
        if let Src::Mapped(m) = self {
            m.give_back();
        }
    }
}

impl std::ops::Deref for Src {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        match self {
            Src::Heap(s) => s,
            Src::Mapped(m) => m.as_str(),
            Src::Packed(p) => p.as_str(),
        }
    }
}

/// Give the pages of every mapped text of this thread, and of every packed text, back to the OS, and forget the texts that are gone.
pub(crate) fn give_back_all() {
    if PACKED.get() {
        bare_os::spill::give_back_packed();
    }
    LIVE.with_borrow_mut(|live| {
        live.retain(|w| match w.upgrade() {
            Some(m) => {
                m.give_back();
                true
            }
            None => false,
        })
    });
}

/// [`give_back_all`] at the end of a collection, at most once in [`GIVE_BACK_EVERY`] for this thread.
pub(crate) fn give_back_due() {
    if LIVE.with_borrow(Vec::is_empty) && !PACKED.get() {
        return;
    }
    let now = Instant::now();
    if LAST.get().is_some_and(|t| now.duration_since(t) < GIVE_BACK_EVERY) {
        return;
    }
    LAST.set(Some(now));
    give_back_all();
}

/// The mapped texts of this thread that are alive.
#[cfg(test)]
pub(crate) fn mapped_on_thread() -> usize {
    LIVE.with_borrow(|live| live.iter().filter(|w| w.strong_count() > 0).count())
}

#[cfg(test)]
#[path = "source_map_packed_tests.rs"]
mod packed_tests;
