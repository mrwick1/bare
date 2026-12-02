//! One-way callbacks between the initial popup document and the document that opened it.
//! Each realm owns its endpoint. An MCP session name never identifies a message destination.
use crate::browser::*;
use crate::browser_child::Out;
use crate::browser_remote_window::Side;
use crate::eng::{Eng, Ops};
use std::cell::{Cell, OnceCell};
use std::sync::{Arc, Mutex, Weak};

const MAX_PENDING: usize = 32;
const MAX_BYTES: usize = 1024 * 1024;

type Inbox = Mutex<Vec<(Weak<()>, Out)>>;

/// A tab request holds a weak reference to the document that opened it.
#[derive(Clone)]
pub struct PopupOpener {
    inbox: Weak<Inbox>,
    origin: String,
}

impl std::fmt::Debug for PopupOpener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PopupOpener").finish_non_exhaustive()
    }
}

impl PartialEq for PopupOpener {
    fn eq(&self, other: &Self) -> bool {
        self.inbox.ptr_eq(&other.inbox)
    }
}

#[derive(Default)]
pub(crate) struct Popup {
    pub allowed: Cell<bool>,
    opener: OnceCell<(PopupOpener, Arc<()>)>,
    inbox: OnceCell<Arc<Inbox>>,
}

impl Popup {
    pub(crate) fn request<E: Eng>(d: &Dom<E>, url: &str) -> Option<PopupOpener> {
        if !d.popup.allowed.get() || !crate::agent::popup_callbacks() {
            return None;
        }
        let origin = d.window_origin();
        if origin == "null" || crate::browser_navigation_url::parse(url, None).ok()?.origin() != origin {
            return None;
        }
        let inbox = Arc::downgrade(d.popup.inbox.get_or_init(Default::default));
        Some(PopupOpener { inbox, origin })
    }

    pub(crate) fn attach(&self, opener: PopupOpener, url: &str) {
        if self.allowed.get() && opener.inbox.strong_count() > 0
            && crate::browser_navigation_url::parse(url, None).is_ok_and(|u| u.origin() == opener.origin)
        {
            let _ = self.opener.set((opener, Arc::new(())));
        }
    }

    pub(crate) fn attached(&self) -> bool {
        self.opener.get().is_some()
    }

    pub(crate) fn connected(&self) -> bool {
        self.opener.get().is_some_and(|(opener, _)| opener.inbox.strong_count() > 0)
    }

    /// Returns false if the receiver's message budget is full.
    pub(crate) fn send(&self, m: Out) -> bool {
        let Some((opener, alive)) = self.opener.get() else { return true };
        if m.origin != opener.origin || (m.target_origin != "*" && m.target_origin != opener.origin) {
            return true;
        }
        let Some(inbox) = opener.inbox.upgrade() else { return true };
        let mut pending = inbox.lock().unwrap();
        pending.retain(|(sender, _)| sender.strong_count() > 0);
        let bytes = pending.iter().map(|(_, m)| m.cloned.cost()).sum::<usize>();
        if pending.len() >= MAX_PENDING || bytes.saturating_add(m.cloned.cost()) > MAX_BYTES {
            return false;
        }
        pending.push((Arc::downgrade(alive), m));
        drop(pending);
        bare_net::parallel::wake();
        true
    }

    pub(crate) fn pending(&self) -> bool {
        self.inbox.get().is_some_and(|inbox| !inbox.lock().unwrap().is_empty())
    }

    pub(crate) fn deliver<E: Eng>(&self, d: &Dom<E>, it: &mut E::Vm, turn: &mut crate::browser_child::Turn) {
        let Some(inbox) = self.inbox.get() else { return };
        let pending = std::mem::take(&mut *inbox.lock().unwrap());
        for (sender, m) in pending {
            if sender.strong_count() == 0 || m.origin != d.window_origin() {
                continue;
            }
            debug_assert_eq!(m.to, Side::Opener);
            match it.host_scope_o(|it| d.deliver(it, m, None)) {
                Ok(()) => turn.work += 1,
                Err(e) => turn.diags.push(format!("a popup message was dropped: {e:?}")),
            }
        }
    }
}
