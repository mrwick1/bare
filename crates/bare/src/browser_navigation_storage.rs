//! `localStorage` and `sessionStorage`: an in-memory store for each origin, and the JS `Storage` bindings.
//!
//! The data lives in a `WebStorage`, not in the browser. A test (or the future loader) can keep one `WebStorage` and
//! attach it to a new `Browser` (`Browser::attach_storage`), so a "reload" keeps the same session. The store is only
//! memory. It never writes a file. A profile (`profile.rs`) saves the cookies and `localStorage` to disk; it reads `revisions`
//! to see a change. The stores of all sessions that use one open profile share their cookies, `localStorage`, `indexedDB`, caches and
//! permissions (`SharedStorage`); each has its own `sessionStorage` and service worker hub.
//!
//! Keys and values are UTF-16 (`Box<[u16]>`, lone surrogates included). Items keep insertion order, which is the order of
//! `key(n)`. The origin is `scheme://host[:port]` of the document URL. Two origins never see each other's items.
//!
//! Caps (`StorageLimits`), all checked before anything grows:
//! - one origin may hold `max_origin_units` UTF-16 units (keys plus values): `QuotaExceededError`, which a script can
//!   catch, as in a browser. The write is not done;
//! - `max_entries` per origin and `max_total_units` over all origins: `Limit` (a sandbox bound, not a browser behavior);
//! - `max_origins`: a new origin evicts the origin written least recently, as a browser evicts under storage pressure. A
//!   profile loads its origins in name order, so after a load that order is the write order.
//!
//! Named properties (WebIDL `getter`, `setter`, `deleter` of `Storage`; checked against Chrome 155 in
//! `tools/fixtures/ui/storage-cases.txt`): `localStorage.token` is `getItem('token')`, `localStorage.token = v` is `setItem`, `delete`
//! is `removeItem`, `Object.keys`, `in`, `for in`, `JSON.stringify` and `Object.getOwnPropertyDescriptor` see the items (a writable,
//! enumerable, configurable data property). The two objects are host named objects (`Heap::new_named_open`, `heap_named.rs`), and the
//! heap asks `Dom` (`NamedSource`) on every read, so nothing is cached. Each object is made on the first read of `window.localStorage`
//! or `window.sessionStorage` (`area_get`): a named object makes `Heap::has_exotics` true, and that costs every property write. A name does not hide the prototype chain (there is no
//! `[LegacyOverrideBuiltIns]`): `getItem`, `length` and the like stay the methods, and a write to such a name makes an ordinary
//! property on the object, as in Chrome. `Object.defineProperty` with a data descriptor is a `setItem` (the flags are ignored); an
//! accessor descriptor is a `TypeError`. `preventExtensions`, `seal` and `freeze` are refused.
//!
//! Gates: `key(n)` and the order of the names are the insertion order; Chrome uses the order of a hash table, which the Standard leaves
//! open. `Object.keys` and `for in` do not list a name that the prototype chain hides (Chrome lists it, except an accessor such as
//! `length`). Two `Browser`s share a live area only through a shared `WebStorage` (`new_session`, `share`). A write of a script to
//! `localStorage` queues a `storage` event in every other page that shares the area (`notify`); the page fires it on `window` at its
//! next turn (`Dom::deliver_storage`). The event is a `StorageEvent` (`browser_storage_event.rs`). `sessionStorage` fires none.
//! Without a document URL a read finds nothing and a write is `Unsupported`.

use crate::eng::{Eng, Fault, Ops};
use crate::browser::*;
use crate::browser_scoped::*;
use crate::eng::NamedOp;
use bare_js_api::Pending;
use bare_js_api::{Args, Engine as _, Local, Str, Type};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use crate::profile::Profile;

#[derive(Clone, Copy, Debug)]
pub struct StorageLimits {
    pub max_origins: usize,
    pub max_entries: usize,
    pub max_origin_units: usize,
    pub max_total_units: usize,
}

impl Default for StorageLimits {
    fn default() -> Self {
        // 5M UTF-16 units is about the 10 MB of a browser quota. A browser has no bound for the entries: ours keeps the memory of
        // millions of empty items out.
        StorageLimits { max_origins: 64, max_entries: 1 << 17, max_origin_units: 5 << 20, max_total_units: 16 << 20 }
    }
}

/// The items of an origin, in the order of their insertion. Each has a number that grows with the order: a key gives the number, and the
/// number gives the place by a binary search. So a removal moves the items after it, but it changes no number.
#[derive(Default)]
struct Items {
    /// Number, key and value, UTF-16.
    list: VecDeque<(u64, Arc<[u16]>, Box<[u16]>)>,
    numbers: HashMap<Arc<[u16]>, u64>,
}

impl Items {
    fn find(&self, key: &[u16]) -> Option<usize> {
        let n = self.numbers.get(key)?;
        self.list.binary_search_by_key(n, |i| i.0).ok()
    }

    fn push(&mut self, key: &[u16], value: &[u16]) {
        let (n, key) = (self.list.back().map_or(0, |i| i.0 + 1), Arc::<[u16]>::from(key));
        self.numbers.insert(key.clone(), n);
        self.list.push_back((n, key, value.into()));
    }

    /// Remove the item at a place that `find` gave. Gives its size in units.
    fn remove(&mut self, at: usize) -> usize {
        let (_, k, v) = self.list.remove(at).expect("found");
        self.numbers.remove(&k);
        k.len() + v.len()
    }
}

#[derive(Default)]
struct Area {
    items: Items,
    units: usize,
    /// The `rev` of the last write. The least recent origin goes first when a new origin needs a slot.
    used: u64,
}

/// How many `storage` events wait for one page. Later ones are dropped: a page that never runs a turn costs no more memory.
const MAX_CHANGES: usize = 256;

/// A change of `localStorage` that a script of another page made: a `storage` event. `key` `None`: a `clear`.
struct Change {
    origin: String,
    key: Option<Box<[u16]>>,
    old: Option<Box<[u16]>>,
    new: Option<Box<[u16]>>,
    url: String,
}

/// The `storage` events that wait for the page of one `WebStorage`.
type Inbox = Mutex<Vec<Change>>;

#[derive(Default)]
struct Areas {
    /// The inboxes of the pages that share this area (`localStorage` only).
    subs: Vec<std::sync::Weak<Inbox>>,
    by_origin: HashMap<String, Area>,
    total: usize,
    /// Moves at each change of an item (`WebStorage::revisions`).
    rev: u64,
}

/// Why a write failed.
#[derive(Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The origin is over its quota (`QuotaExceededError` in JS).
    Quota,
    /// A sandbox bound (origins, entries or total size).
    Limit(&'static str),
}

/// The items of one origin as text: `(origin, [(key, value)])`.
pub type OriginItems = Vec<(String, Vec<(String, String)>)>;

/// A copy of a whole session as plain text: cookies, `localStorage` and `sessionStorage`. It holds live credentials.
/// The text is lossy: a lone UTF-16 surrogate becomes U+FFFD.
#[derive(Clone, Debug, Default)]
pub struct StorageState {
    pub cookies: Vec<bare_net::cookie::Cookie>,
    pub local: OriginItems,
    pub session: OriginItems,
    /// The permission decisions: `(origin, permission name, decision)`, sorted.
    pub permissions: Vec<(String, String, Permission)>,
    /// The service worker registrations with an active worker (`sw_hub.rs`).
    pub service_workers: Vec<crate::sw_hub::SavedReg>,
    /// The Cache API caches of each origin (`cache_store.rs`).
    pub caches: Vec<crate::cache_store::SavedCache>,
    /// The live `localStorage`, cookies, `indexedDB` and caches of the page that opened a tab (`WebStorage::share`). A page that starts
    /// from this state uses them, not a copy.
    pub shared: Option<SharedStorage>,
}

/// The parts of a `WebStorage` that a tab on another thread, or another session of the same profile, shares.
#[derive(Clone)]
pub struct SharedStorage {
    local: Arc<Mutex<Areas>>,
    cookies: Arc<Mutex<bare_net::cookie::Jar>>,
    idb: Arc<Mutex<Idbs>>,
    caches: Arc<Mutex<crate::cache_store::Caches>>,
    perms: Arc<Mutex<Perms>>,
    /// The open profile that keeps these parts: a store made from them holds it, so a tab keeps the profile open and saves its changes
    /// after its opener ends. `None` in the profile's own copy (it would hold itself).
    profile: Option<Profile>,
}

impl SharedStorage {
    /// The revisions that a profile saves by: cookies, `localStorage`, permissions, caches. Each moves at a change.
    pub(crate) fn revisions(&self) -> (u64, u64, u64, u64) {
        let c = self.cookies.lock().unwrap_or_else(|e| e.into_inner()).revision();
        let l = self.local.lock().unwrap_or_else(|e| e.into_inner()).rev;
        let p = self.perms.lock().unwrap_or_else(|e| e.into_inner()).rev;
        (c, l, p, self.caches.lock().unwrap_or_else(|e| e.into_inner()).rev)
    }

    /// The profile that keeps these parts, if one does.
    pub(crate) fn profile(&self) -> Option<&Profile> {
        self.profile.as_ref()
    }

    /// A store over these parts, with no `storage` inbox and no profile. For the saver of the profile, which only exports.
    pub(crate) fn view(&self) -> WebStorage {
        WebStorage { local: self.local.clone(), session: Default::default(), cookies: self.cookies.clone(), idb: self.idb.clone(), perms: self.perms.clone(), sw: Default::default(), caches: self.caches.clone(), lim: StorageLimits::default(), inbox: Default::default(), profile: None }
    }

    /// Save the `indexedDB` stores of the origins opened from now on to `disk`.
    pub(crate) fn use_idb_disk(&self, disk: Arc<crate::browser_idb::log::Disk>) {
        self.idb.lock().unwrap_or_else(|e| e.into_inner()).disk = Some(disk);
    }

    /// Keep the Cache API caches in the profile `dir` (`cache_log.rs`): an origin is read at its first use.
    pub(crate) fn use_caches_disk(&self, dir: &std::path::Path) {
        self.caches.lock().unwrap_or_else(|e| e.into_inner()).use_disk(dir);
    }

    /// Write the `indexedDB` logs. `sync`: `fsync` too.
    pub(crate) fn flush_idb(&self, sync: bool) {
        let list: Vec<_> = self.idb.lock().unwrap_or_else(|e| e.into_inner()).stores.values().cloned().collect();
        for st in list {
            st.lock().unwrap_or_else(|e| e.into_inner()).flush(sync);
        }
    }

    /// A new store of one more session over these parts, held by `profile`: its own `sessionStorage` and service worker hub.
    pub(crate) fn join(&self, profile: Profile) -> WebStorage {
        WebStorage { profile: Some(profile), ..self.view() }.listen()
    }
}

impl std::fmt::Debug for SharedStorage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedStorage").finish_non_exhaustive()
    }
}

/// The `localStorage` and `sessionStorage` data of all origins. Clones share the data.
#[derive(Clone)]
pub struct WebStorage {
    /// A tab on another thread shares it too (`WebStorage::share`).
    local: Arc<Mutex<Areas>>,
    session: Arc<Mutex<Areas>>,
    /// The cookie jar: the one of the network client (`Client::jar`) and of `document.cookie` (`browser_cookie.rs`). A new tab shares it, as it
    /// shares `localStorage`. It is in memory only.
    cookies: Arc<Mutex<bare_net::cookie::Jar>>,
    /// The `indexedDB` data of each origin (`browser_idb.rs`). A new tab shares it, as it shares `localStorage`.
    idb: Arc<Mutex<Idbs>>,
    /// The permission decisions of each origin (`browser_notification.rs`). A new tab shares them.
    perms: Arc<Mutex<Perms>>,
    /// The service workers of the session (`sw_hub.rs`). A new tab shares them.
    sw: Rc<RefCell<crate::sw_hub::Hub>>,
    /// The Cache API caches of each origin (`cache_store.rs`). A new tab and a worker thread share them.
    caches: Arc<Mutex<crate::cache_store::Caches>>,
    lim: StorageLimits,
    /// The `storage` events for the page of this store. A clone shares it: it is the same page.
    inbox: Arc<Inbox>,
    /// The open profile that saves this store (`SharedStorage::join`). The store keeps it open.
    profile: Option<Profile>,
}

/// A decision of the user for one permission of one origin. No decision is `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Denied,
}

/// The permission decisions: `(origin, permission name, decision)`. The list is short: a linear search is enough.
#[derive(Default)]
struct Perms {
    list: Vec<(String, String, Permission)>,
    /// Moves at each change (`WebStorage::revisions`).
    rev: u64,
}

/// The `indexedDB` stores of the origins that opened it, and the profile that saves them (`browser_idb_log.rs`).
#[derive(Default)]
struct Idbs {
    stores: HashMap<String, crate::browser_idb::Shared>,
    disk: Option<Arc<crate::browser_idb::log::Disk>>,
}

/// The `indexedDB` stores, the caches and the permissions of a session, sent to a worker thread (`WebStorage::idb_share`).
pub(crate) struct IdbShare {
    idb: Arc<Mutex<Idbs>>,
    perms: Arc<Mutex<Perms>>,
    caches: Arc<Mutex<crate::cache_store::Caches>>,
    lim: StorageLimits,
}

impl IdbShare {
    /// The storage of a worker thread: the `indexedDB` stores of the session, and its own empty `localStorage` and cookie jar.
    pub(crate) fn storage(self) -> WebStorage {
        WebStorage { idb: self.idb, perms: self.perms, caches: self.caches, ..WebStorage::new(self.lim) }
    }
}

impl Default for WebStorage {
    fn default() -> Self {
        WebStorage::new(StorageLimits::default())
    }
}

impl WebStorage {
    pub fn new(lim: StorageLimits) -> WebStorage {
        WebStorage { local: Default::default(), session: Default::default(), cookies: Default::default(), idb: Default::default(), perms: Default::default(), sw: Default::default(), caches: Default::default(), lim, inbox: Default::default(), profile: None }.listen()
    }

    /// Get the `storage` events of the pages that share this `localStorage`.
    fn listen(self) -> WebStorage {
        self.areas(false).subs.push(Arc::downgrade(&self.inbox));
        self
    }

    /// Does another live page share this `localStorage`? Only then a write reads the old value and queues events.
    pub(crate) fn watched(&self) -> bool {
        self.areas(false).subs.iter().any(|w| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), Arc::as_ptr(&self.inbox)))
    }

    /// Queue a `storage` event in every other page that shares this `localStorage`, and wake the thread that waits for work.
    fn notify(&self, origin: &str, key: Option<&[u16]>, old: Option<Box<[u16]>>, new: Option<&[u16]>, url: String) {
        let mut a = self.areas(false);
        a.subs.retain(|w| w.strong_count() > 0);
        let mut woke = false;
        for w in &a.subs {
            let Some(inbox) = w.upgrade().filter(|i| !Arc::ptr_eq(i, &self.inbox)) else { continue };
            let mut q = inbox.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < MAX_CHANGES {
                q.push(Change { origin: origin.into(), key: key.map(Into::into), old: old.clone(), new: new.map(Into::into), url: url.clone() });
                woke = true;
            }
        }
        drop(a);
        if woke {
            bare_net::parallel::wake();
        }
    }

    pub(crate) fn changes_pending(&self) -> bool {
        !self.inbox.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    fn take_changes(&self) -> Vec<Change> {
        std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// A store for a page that starts from `st`: the shared parts of `st` when it has them (`share`), empty ones otherwise.
    pub(crate) fn for_state(st: Option<&StorageState>) -> WebStorage {
        match st.and_then(|st| st.shared.clone()) {
            Some(SharedStorage { local, cookies, idb, caches, perms, profile }) => WebStorage { local, cookies, idb, caches, perms, profile, inbox: Default::default(), ..WebStorage::default() }.listen(),
            None => WebStorage::default(),
        }
    }

    /// The state of a tab that this page opens on another thread: the live `localStorage`, cookies, `indexedDB` and caches, and a copy of
    /// the `sessionStorage`, the permissions and the service workers.
    pub fn share(&self) -> StorageState {
        let shared = self.parts();
        StorageState { session: self.export_area(true), permissions: self.export_permissions(), service_workers: self.sw.borrow().export(), shared: Some(shared), ..StorageState::default() }
    }

    /// The same `localStorage` data with a new, empty `sessionStorage` (a new tab).
    pub fn new_session(&self) -> WebStorage {
        WebStorage { local: self.local.clone(), session: Default::default(), cookies: self.cookies.clone(), idb: self.idb.clone(), perms: self.perms.clone(), sw: self.sw.clone(), caches: self.caches.clone(), lim: self.lim, inbox: Default::default(), profile: self.profile.clone() }.listen()
    }

    /// The service workers of this session.
    pub(crate) fn sw_hub(&self) -> Rc<RefCell<crate::sw_hub::Hub>> {
        self.sw.clone()
    }

    /// The Cache API caches of this session.
    pub(crate) fn caches(&self) -> std::sync::MutexGuard<'_, crate::cache_store::Caches> {
        self.caches.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The `indexedDB` stores of this session, for a worker on another thread (`WebStorage` is not `Send`).
    pub(crate) fn idb_share(&self) -> IdbShare {
        IdbShare { idb: self.idb.clone(), perms: self.perms.clone(), caches: self.caches.clone(), lim: self.lim }
    }

    /// The `indexedDB` store of `origin`, made when it is new.
    /// With a profile, the first open of an origin in the process reads its log.
    pub(crate) fn idb(&self, origin: &str) -> crate::browser_idb::Shared {
        let mut g = self.idb.lock().unwrap_or_else(|e| e.into_inner());
        let Idbs { stores, disk } = &mut *g;
        stores
            .entry(origin.into())
            .or_insert_with(|| match disk {
                Some(disk) if !origin.is_empty() => Arc::new(Mutex::new(crate::browser_idb::log::load(disk, origin))),
                _ => Default::default(),
            })
            .clone()
    }

    /// Write the `indexedDB` logs (a profile only). `sync`: `fsync` too.
    #[cfg(test)]
    pub(crate) fn flush_idb(&self, sync: bool) {
        self.parts().flush_idb(sync);
    }

    /// The shared parts of this store.
    pub(crate) fn parts(&self) -> SharedStorage {
        SharedStorage { local: self.local.clone(), cookies: self.cookies.clone(), idb: self.idb.clone(), caches: self.caches.clone(), perms: self.perms.clone(), profile: self.profile.clone() }
    }

    /// The decision for permission `name` of `origin`.
    pub fn permission(&self, origin: &str, name: &str) -> Option<Permission> {
        self.perms.lock().unwrap_or_else(|e| e.into_inner()).list.iter().find(|(o, n, _)| o == origin && n == name).map(|e| e.2)
    }

    /// Set (or with `None`, remove) the decision for permission `name` of `origin`. Gives `true` when it changed.
    pub fn set_permission(&self, origin: &str, name: &str, to: Option<Permission>) -> bool {
        // An opaque origin ("null") is no one origin: nothing is kept for it.
        if origin == "null" {
            return false;
        }
        let mut p = self.perms.lock().unwrap_or_else(|e| e.into_inner());
        let at = p.list.iter().position(|(o, n, _)| o == origin && n == name);
        match (at, to) {
            (Some(i), Some(v)) if p.list[i].2 == v => return false,
            (Some(i), Some(v)) => p.list[i].2 = v,
            (Some(i), None) => drop(p.list.remove(i)),
            (None, Some(v)) => p.list.push((origin.into(), name.into(), v)),
            (None, None) => return false,
        }
        p.rev += 1;
        true
    }

    pub fn jar(&self) -> Arc<Mutex<bare_net::cookie::Jar>> {
        self.cookies.clone()
    }

    /// Use the jar of the network client from now on. Only this value changes: a clone made before keeps the old jar.
    pub fn use_jar(&mut self, jar: Arc<Mutex<bare_net::cookie::Jar>>) {
        self.cookies = jar;
    }

    fn areas(&self, session: bool) -> std::sync::MutexGuard<'_, Areas> {
        if session { &self.session } else { &self.local }.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn get(&self, session: bool, origin: &str, key: &[u16]) -> Option<Box<[u16]>> {
        let a = self.areas(session);
        let items = &a.by_origin.get(origin)?.items;
        items.find(key).map(|p| items.list[p].2.clone())
    }

    pub(crate) fn len(&self, session: bool, origin: &str) -> usize {
        self.areas(session).by_origin.get(origin).map_or(0, |a| a.items.list.len())
    }

    pub(crate) fn keys(&self, session: bool, origin: &str) -> Vec<Box<[u16]>> {
        self.areas(session).by_origin.get(origin).map_or_else(Vec::new, |a| a.items.list.iter().map(|i| (*i.1).into()).collect())
    }

    pub(crate) fn key_at(&self, session: bool, origin: &str, i: usize) -> Option<Box<[u16]>> {
        self.areas(session).by_origin.get(origin)?.items.list.get(i).map(|i| (*i.1).into())
    }

    pub(crate) fn set(&self, session: bool, origin: &str, key: &[u16], value: &[u16]) -> Result<(), StoreError> {
        let mut areas = self.areas(session);
        let areas = &mut *areas;
        let lim = self.lim;
        let (pos, old_units, area_units, n) = match areas.by_origin.get(origin) {
            Some(a) => {
                let pos = a.items.find(key);
                (pos, pos.map_or(0, |p| key.len() + a.items.list[p].2.len()), a.units, a.items.list.len())
            }
            None => (None, 0, 0, 0),
        };
        if let Some(p) = pos {
            if *areas.by_origin[origin].items.list[p].2 == *value {
                return Ok(());
            }
        } else if n >= lim.max_entries {
            return Err(StoreError::Limit("storage-entries"));
        }
        let new_units = key.len() + value.len();
        if area_units - old_units + new_units > lim.max_origin_units {
            return Err(StoreError::Quota);
        }
        if areas.total - old_units + new_units > lim.max_total_units {
            return Err(StoreError::Limit("storage-total"));
        }
        // A full store evicts the origin written least recently, as a browser evicts under storage pressure. A long-lived
        // profile must not refuse every new site.
        if !areas.by_origin.contains_key(origin) && areas.by_origin.len() >= lim.max_origins {
            let Some(old) = areas.by_origin.iter().min_by_key(|(_, a)| a.used).map(|(o, _)| o.clone()) else {
                return Err(StoreError::Limit("storage-origins"));
            };
            let gone = areas.by_origin.remove(&old).map_or(0, |a| a.units);
            areas.total -= gone;
        }
        let used = areas.rev + 1;
        let a = areas.by_origin.entry(origin.to_string()).or_default();
        a.used = used;
        match pos {
            Some(p) => a.items.list[p].2 = value.into(),
            None => a.items.push(key, value),
        }
        a.units = a.units - old_units + new_units;
        areas.total = areas.total - old_units + new_units;
        areas.rev += 1;
        Ok(())
    }

    pub(crate) fn remove(&self, session: bool, origin: &str, key: &[u16]) {
        let mut areas = self.areas(session);
        let areas = &mut *areas;
        let Some(a) = areas.by_origin.get_mut(origin) else { return };
        let Some(p) = a.items.find(key) else { return };
        let gone = a.items.remove(p);
        a.units -= gone;
        areas.total -= gone;
        areas.rev += 1;
        if a.items.list.is_empty() {
            areas.by_origin.remove(origin);
        }
    }

    pub(crate) fn clear(&self, session: bool, origin: &str) {
        let mut areas = self.areas(session);
        if let Some(a) = areas.by_origin.remove(origin) {
            areas.total -= a.units;
            areas.rev += 1;
        }
    }

    // ----- for tests and drivers -----

    /// A copy of the cookies (an expired one is skipped) and of both storage areas. Origins are sorted.
    pub fn export(&self) -> StorageState {
        StorageState { cookies: self.export_cookies(), local: self.export_area(false), session: self.export_area(true), permissions: self.export_permissions(), service_workers: self.sw.borrow().export(), caches: self.caches().export(), shared: None }
    }

    /// The cookies of `export`.
    pub(crate) fn export_cookies(&self) -> Vec<bare_net::cookie::Cookie> {
        let jar = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
        let now = jar.now();
        jar.list().into_iter().filter(|c| c.expires.is_none_or(|e| e > now)).cloned().collect()
    }

    /// One storage area of `export`.
    pub(crate) fn export_area(&self, session: bool) -> OriginItems {
        let a = self.areas(session);
        let mut out: OriginItems = a
            .by_origin
            .iter()
            .map(|(o, a)| (o.clone(), a.items.list.iter().map(|(_, k, v)| (String::from_utf16_lossy(k), String::from_utf16_lossy(v))).collect()))
            .collect();
        out.sort_by(|x, y| x.0.cmp(&y.0));
        out
    }

    /// The permission decisions of `export`, sorted.
    pub(crate) fn export_permissions(&self) -> Vec<(String, String, Permission)> {
        let mut out = self.perms.lock().unwrap_or_else(|e| e.into_inner()).list.clone();
        out.sort_by(|x, y| (&x.0, &x.1).cmp(&(&y.0, &y.1)));
        out
    }

    /// Add a saved state to this storage. Items go through `set`, so the limits hold; the first error stops the import (what was added stays).
    pub fn import(&self, st: &StorageState) -> Result<(), StoreError> {
        {
            let mut jar = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
            let now = jar.now();
            for c in &st.cookies {
                jar.insert(c.clone(), now);
            }
        }
        for (origin, name, v) in &st.permissions {
            self.set_permission(origin, name, Some(*v));
        }
        self.sw.borrow_mut().import(&st.service_workers);
        self.caches().import(&st.caches);
        for (session, list) in [(false, &st.local), (true, &st.session)] {
            for (origin, items) in list {
                for (k, v) in items {
                    self.set_item(session, origin, k, v)?;
                }
            }
        }
        Ok(())
    }

    /// `getItem` as text (lone surrogates become U+FFFD).
    pub fn get_item(&self, session: bool, origin: &str, key: &str) -> Option<String> {
        let k: Vec<u16> = key.encode_utf16().collect();
        self.get(session, origin, &k).map(|v| String::from_utf16_lossy(&v))
    }

    pub fn set_item(&self, session: bool, origin: &str, key: &str, value: &str) -> Result<(), StoreError> {
        let (k, v): (Vec<u16>, Vec<u16>) = (key.encode_utf16().collect(), value.encode_utf16().collect());
        self.set(session, origin, &k, &v)
    }

    pub fn item_count(&self, session: bool, origin: &str) -> usize {
        self.len(session, origin)
    }

    /// Origins that hold at least one item, and the UTF-16 units kept over all of them.
    pub fn origin_count(&self, session: bool) -> usize {
        self.areas(session).by_origin.len()
    }

    pub fn total_units(&self, session: bool) -> usize {
        self.areas(session).total
    }
}

// ------------------------------------------------------------------------------------------ JS bindings

/// Which area `this` is (`true`: `sessionStorage`). A method of another receiver throws "Illegal invocation".
#[inline(always)]
fn area<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, bool> {
    match obj_id::<E>(s, this).and_then(|o| d.storage_area(o)) {
        Some(a) => Ok(a),
        None => Err(s.type_error("Illegal invocation")),
    }
}

/// The getter of `window.localStorage` and `window.sessionStorage`. It makes the object on the first read.
pub(crate) fn area_get<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, session: bool) -> Res<'s, Local<'s>> {
    if d.opaque_origin() {
        let name = if session { "sessionStorage" } else { "localStorage" };
        return Err(d.dom_err_s(s, "SecurityError", &format!("Failed to read the '{name}' property from 'Window': Access is denied for this document.")));
    }
    let cell = &d.nav.areas[session as usize];
    let o = match cell.get() {
        Some(o) => o,
        None => old::<E, _>(s, |it| {
            let proto = d.nav.p.get().map(|p| p.storage_proto);
            let o = d.new_source(it, crate::browser_sources::Source::Storage, proto)?;
            cell.set(Some(o));
            d.nav.area_held.borrow_mut().push(it.persist_value(E::obj_raw(o)));
            Ok(o)
        })?,
    };
    Ok(d.obj_local(s, o))
}

/// `area`, and the origin of the document. `Unsupported` while the document URL is not configured.
fn target<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, (bool, String)> {
    let a = area(d, s, this)?;
    Ok((a, lift::<E, _>(s, origin_of(d))?))
}

/// The origin of the document. `Unsupported` while the document URL is not configured.
fn origin_of<E: Eng>(d: &Dom<E>) -> R<E, String> {
    let origin = d.nav.s.borrow().entries.get(d.nav.s.borrow().cur).map(|e| e.url.origin());
    origin.ok_or_else(|| Fault::Unsupported(crate::browser_navigation::NOURL))
}

impl<E: Eng> Dom<E> {
    /// Is the origin of the document opaque (`about:blank`)? Then no storage, cookie, cache or channel works: nothing is kept under `"null"`.
    pub(crate) fn opaque_origin(&self) -> bool {
        let n = self.nav.s.borrow();
        n.entries.get(n.cur).is_some_and(|e| e.url.opaque())
    }

    /// Which area `o` is (`true`: `sessionStorage`), or `None` when `o` is no `Storage` object.
    pub(crate) fn storage_area(&self, o: E::Obj) -> Option<bool> {
        if self.nav.areas[0].get() == Some(o) { Some(false) } else if self.nav.areas[1].get() == Some(o) { Some(true) } else { None }
    }

    /// `f` with the store and the origin of the document. `None` while the document URL is not configured.
    fn storage_with<T>(&self, f: impl FnOnce(&WebStorage, &str) -> T) -> Result<Option<T>, Pending> {
        let s = self.nav.s.try_borrow().map_err(|_| Pending::Busy)?;
        Ok(s.entries.get(s.cur).map(|e| f(&s.store, &e.url.origin())))
    }

    pub(crate) fn storage_get(&self, session: bool, key: &[u16]) -> Result<Option<Vec<u16>>, Pending> {
        Ok(self.storage_with(|st, o| st.get(session, o, key))?.flatten().map(Vec::from))
    }

    pub(crate) fn storage_len(&self, session: bool) -> Result<usize, Pending> {
        Ok(self.storage_with(|st, o| st.len(session, o))?.unwrap_or(0))
    }

    pub(crate) fn storage_keys(&self, session: bool) -> Result<Vec<Vec<u16>>, Pending> {
        Ok(self.storage_with(|st, o| st.keys(session, o))?.unwrap_or_default().into_iter().map(Vec::from).collect())
    }
}

/// `removeItem` and the named deleter: the removal, and its `storage` event in the other pages.
fn store_remove<E: Eng>(d: &Dom<E>, store: &WebStorage, session: bool, origin: &str, key: &[u16]) {
    let old = if !session && store.watched() { store.get(false, origin, key) } else { None };
    store.remove(session, origin, key);
    if old.is_some() {
        store.notify(origin, Some(key), old, None, doc_url(d));
    }
}

/// The URL of the document, the `url` of the `storage` events that its writes queue.
fn doc_url<E: Eng>(d: &Dom<E>) -> String {
    let n = d.nav.s.borrow();
    n.entries.get(n.cur).map(|e| e.url.href()).unwrap_or_default()
}

impl<E: Eng> Dom<E> {
    /// Do `storage` events wait for this page?
    pub(crate) fn storage_pending(&self) -> bool {
        self.nav.s.try_borrow().is_ok_and(|n| n.store.changes_pending())
    }

    /// Fire the waiting `storage` events of the origin of the document on `window`. Events of another origin are dropped.
    pub(crate) fn deliver_storage(&self, it: &mut E::Vm, turn: &mut crate::browser_child::Turn) {
        let changes = self.nav.s.borrow().store.take_changes();
        if changes.is_empty() || self.opaque_origin() {
            return;
        }
        let origin = self.window_origin();
        for c in changes.into_iter().filter(|c| c.origin == origin) {
            let r = it.host_scope_o(|it| {
                let mut text = |v: &Option<Box<[u16]>>| match v {
                    Some(u) => self.js_str(it, &lossy(u)),
                    None => Ok(E::null()),
                };
                let (key, old, new) = (text(&c.key)?, text(&c.old)?, text(&c.new)?);
                let url = self.js_str(it, &c.url)?;
                let area = run::<E, _>(it, |s| { let l = area_get(self, s, false)?; Ok(obj_id::<E>(s, l)) })?.map_or(E::null(), E::obj_raw);
                let e = crate::browser_storage_event::build(self, it, "storage", [false; 3], [key, old, new, url, area])?;
                self.dispatch(it, Target::Window, e).map(|_| ())
            });
            match r {
                Ok(()) => turn.work += 1,
                Err(e) => turn.diags.push(format!("a storage event was dropped: {e:?}")),
            }
        }
    }
}

/// The text of a key for a message (lone surrogates become U+FFFD).
fn lossy(u: &[u16]) -> String {
    String::from_utf16_lossy(u)
}

/// `Host::named_write` for `localStorage` and `sessionStorage`: the named setter, deleter and `[[DefineOwnProperty]]`.
/// `Ok(false)` when `req.owner` is no `Storage` object (`Dom::named_write` calls this for `Storage` objects only).
pub(crate) fn write<E: Eng>(d: &Dom<E>, it: &mut E::Vm, owner: E::Obj, key: &[u16], op: NamedOp<E>) -> R<E, bool> {
    let Some(session) = d.storage_area(owner) else { return Ok(false) };
    let named = format!("Failed to set a named property '{}' on 'Storage'", lossy(key));
    let value = match op {
        NamedOp::Set(v) => v,
        NamedOp::Define(desc) => {
            if desc.get.is_some() || desc.set.is_some() {
                return Err(it.type_error_o(&format!("{named}: Accessor properties are not allowed.")));
            }
            // WebIDL: only a data descriptor (a `value` or a `writable` field) runs the setter. Its flags are ignored.
            if desc.value.is_none() && desc.writable.is_none() {
                return Ok(false);
            }
            desc.value.unwrap_or(E::undef())
        }
        NamedOp::Delete => {
            let origin = origin_of(d)?;
            let store = d.nav.s.borrow().store.clone();
            store_remove(d, &store, session, &origin, key);
            return Ok(true);
        }
    };
    run::<E, _>(it, |s| {
        let v = s.engine().raw_local(&value);
        let Some(v) = units(d, s, v, &named)? else { return Err(over(d, s, &key, &named, "storage-item")) };
        let origin = lift::<E, _>(s, origin_of(d))?;
        store_set(d, s, session, &origin, &key, &v, &named)
    })
    .map(|()| true)
}

/// The `QuotaExceededError` of a write that does not fit. A sandbox bound of bare (`bound`) fails the one call in the same way: a browser
/// throws this error from a full store and never stops the page. The message names the bound, so an agent sees which one it was.
fn over<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, k: &[u16], who: &str, bound: &str) -> bare_js_api::Error<'s> {
    let k = lossy(k);
    let why = if bound.is_empty() { String::new() } else { format!(" (bare bound {bound})") };
    d.dom_err_s(s, "QuotaExceededError", &format!("{who}: Setting the value of '{k}' exceeded the quota{why}."))
}

/// The write of `setItem` and of the named setter. `who` starts the quota message.
fn store_set<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, session: bool, origin: &str, k: &[u16], v: &[u16], who: &str) -> Res<'s, ()> {
    let store = d.nav.s.borrow().store.clone();
    s.charge(1)?;
    let watched = !session && store.watched();
    let old = if watched { store.get(false, origin, k) } else { None };
    match store.set(session, origin, k, v) {
        Ok(()) => {
            if watched && old.as_deref() != Some(v) {
                store.notify(origin, Some(k), old, Some(v), doc_url(d));
            }
            Ok(())
        }
        Err(StoreError::Quota) => Err(over(d, s, k, who, "")),
        Err(StoreError::Limit(w)) => Err(over(d, s, k, who, w)),
    }
}

/// The argument `i` that `need` has checked.
fn at<'s>(a: Args<'s>, i: usize) -> Local<'s> {
    a.get(i).expect("checked by need")
}

fn need<'s, E: Eng>(s: &mut Sc<'s, E>, a: Args<'s>, n: usize, name: &str) -> Res<'s, ()> {
    if a.len() < n {
        return Err(s.type_error(&format!("Failed to execute '{name}' on 'Storage': {n} argument{} required, but only {} present.", if n == 1 { "" } else { "s" }, a.len())));
    }
    Ok(())
}

/// `ToString(v)` as UTF-16 units (lone surrogates are kept). `None` when the text is longer than one item may be: no store holds it.
/// (`Option` is a value or nothing, as `T | undefined` in TypeScript.)
fn units<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, v: Local<'s>, who: &str) -> Res<'s, Option<Vec<u16>>> {
    if s.type_of(v) == Type::Symbol {
        return Err(s.type_error(&format!("{who}: Cannot convert a Symbol value to a string")));
    }
    // A string is read in place: `to_string` pushes a local for another value only.
    let max = d.nav.lim.get().max_item_units;
    let read = |s: &Sc<'_, E>, t| {
        s.as_str(t).map(|t| {
            let len = t.len();
            let u = (len <= max).then(|| match t {
                Str::Latin1(b) => b.iter().map(|&c| c as u16).collect(),
                Str::Utf16(u) => u.to_vec(),
            });
            (len, u)
        })
    };
    let (len, u) = match read(s, v) {
        Some(r) => r,
        None => {
            let t = s.to_string(v)?;
            read(s, t).ok_or_else(|| s.type_error("not a string"))?
        }
    };
    let Some(u) = u else { return Ok(None) };
    s.charge((len / 32) as u64 + 1)?;
    Ok(Some(u))
}

pub(crate) fn get_item<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let session = area(d, s, this)?;
    need::<E>(s, a, 1, "getItem")?;
    let Some(k) = units(d, s, at(a, 0), "Failed to execute 'getItem' on 'Storage'")? else { return Ok(s.null()) };
    let origin = lift::<E, _>(s, origin_of(d))?;
    let store = d.nav.s.borrow().store.clone();
    s.charge(1)?;
    match store.get(session, &origin, &k) {
        Some(v) => s.string_utf16(&v),
        None => Ok(s.null()),
    }
}

pub(crate) fn set_item<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let session = area(d, s, this)?;
    need::<E>(s, a, 2, "setItem")?;
    let who = "Failed to execute 'setItem' on 'Storage'";
    let Some(k) = units(d, s, at(a, 0), who)? else { return Err(over(d, s, &[0x2026], who, "storage-item")) };
    let Some(v) = units(d, s, at(a, 1), who)? else { return Err(over(d, s, &k, who, "storage-item")) };
    // A script may have changed the document URL while it coerced the arguments: read the origin now.
    let origin = lift::<E, _>(s, origin_of(d))?;
    store_set(d, s, session, &origin, &k, &v, "Failed to execute 'setItem' on 'Storage'")?;
    Ok(s.undefined())
}

pub(crate) fn remove_item<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let session = area(d, s, this)?;
    need::<E>(s, a, 1, "removeItem")?;
    let Some(k) = units(d, s, at(a, 0), "Failed to execute 'removeItem' on 'Storage'")? else { return Ok(s.undefined()) };
    let origin = lift::<E, _>(s, origin_of(d))?;
    let store = d.nav.s.borrow().store.clone();
    s.charge(1)?;
    store_remove(d, &store, session, &origin, &k);
    Ok(s.undefined())
}

pub(crate) fn clear<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (session, origin) = target(d, s, this)?;
    let store = d.nav.s.borrow().store.clone();
    let fire = !session && store.len(false, &origin) > 0 && store.watched();
    store.clear(session, &origin);
    if fire {
        store.notify(&origin, None, None, None, doc_url(d));
    }
    Ok(s.undefined())
}

pub(crate) fn key<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let session = area(d, s, this)?;
    need::<E>(s, a, 1, "key")?;
    let n = s.to_number(at(a, 0))?;
    let origin = lift::<E, _>(s, origin_of(d))?;
    // WebIDL `unsigned long`: NaN is 0, the rest wraps modulo 2^32.
    let i = if n.is_finite() { n.trunc().rem_euclid(4294967296.0) as usize } else { 0 };
    let store = d.nav.s.borrow().store.clone();
    match store.key_at(session, &origin, i) {
        Some(k) => s.string_utf16(&k),
        None => Ok(s.null()),
    }
}

pub(crate) fn length<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (session, origin) = target(d, s, this)?;
    let n = d.nav.s.borrow().store.len(session, &origin);
    Ok(s.number(n as f64))
}

#[cfg(test)]
mod state_tests {
    use super::*;
    use bare_net::cookie::Cookie;

    fn filled() -> WebStorage {
        let s = WebStorage::default();
        s.set_item(false, "https://a.test", "k", "v\u{e9}").unwrap();
        s.set_item(true, "http://b.test:8080", "t", "x").unwrap();
        let mut c = Cookie::new("sid", "1", "a.test", true, "/");
        c.http_only = true;
        s.jar().lock().unwrap().insert(c, 0.0);
        s
    }

    #[test]
    fn storage_state_round_trips_all_three_parts() {
        let st = filled().export();
        let t = WebStorage::default();
        t.import(&st).unwrap();
        let u = t.export();
        assert_eq!(u.local, vec![("https://a.test".to_string(), vec![("k".to_string(), "v\u{e9}".to_string())])]);
        assert_eq!(u.session, vec![("http://b.test:8080".to_string(), vec![("t".to_string(), "x".to_string())])]);
        assert_eq!(u.cookies.len(), 1);
        assert!(u.cookies[0].http_only && u.cookies[0].name == "sid");
    }

    #[test]
    fn storage_state_import_over_the_origin_limit_keeps_the_last_origins() {
        let t = WebStorage::new(StorageLimits { max_origins: 1, ..StorageLimits::default() });
        let f = filled();
        f.set_item(false, "https://c.test", "k", "v").unwrap();
        let st = f.export();
        assert_eq!(t.import(&st), Ok(()));
        assert_eq!(t.export().local, vec![("https://c.test".to_string(), vec![("k".to_string(), "v".to_string())])]);
    }

    #[test]
    fn a_new_origin_in_a_full_store_evicts_the_least_recently_written_one() {
        let t = WebStorage::new(StorageLimits { max_origins: 2, ..StorageLimits::default() });
        t.set_item(false, "https://a.test", "k", "1").unwrap();
        t.set_item(false, "https://b.test", "k", "1").unwrap();
        t.set_item(false, "https://a.test", "k", "2").unwrap();
        assert_eq!(t.set_item(false, "https://c.test", "k", "1"), Ok(()));
        assert_eq!(t.get_item(false, "https://b.test", "k"), None);
        assert_eq!(t.get_item(false, "https://a.test", "k").as_deref(), Some("2"));
        assert_eq!((t.origin_count(false), t.total_units(false)), (2, 4));
        // A write that fails for another bound evicts nothing.
        let u = WebStorage::new(StorageLimits { max_origins: 1, max_origin_units: 4, ..StorageLimits::default() });
        u.set_item(false, "https://a.test", "k", "1").unwrap();
        assert_eq!(u.set_item(false, "https://b.test", "k", "12345"), Err(StoreError::Quota));
        assert_eq!(u.get_item(false, "https://a.test", "k").as_deref(), Some("1"));
    }
}
