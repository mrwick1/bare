//! The Cache API store of a session (`caches`, step 6 of `docs/internal/design-service-workers.md`). It holds data only, no heap
//! object: the caches of each origin, in creation order, and the entries of each cache, in insertion order. Pages, dedicated workers
//! on a thread and service workers of the session share it (`WebStorage`). A profile keeps it in a log for each origin (`cache_log.rs`): an origin is read at its first use, and a body stays in the file until a `match`.
//! `shims/caches.js` is the realm side; `browser_caches.rs` is the native op.
//!
//! - An entry is a GET request (its URL with no fragment, and the request headers that its response's `Vary` names) and a response
//!   (status, status text, headers, body, URL). A body is an `Arc`, so a match copies no bytes.
//! - The query follows "Query Cache" of the standard: a request that is not GET matches nothing unless `ignoreMethod`; `ignoreSearch`
//!   drops the query of both URLs; with no `ignoreVary` each header that `Vary` names must be equal, and `Vary: *` never matches.
//! - `put` removes the entries that the new request matches, then adds the new entry at the end.

use crate::cache_log::{List, Log, Slot};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct CacheEntry {
    /// The request URL with no fragment.
    pub url: String,
    /// The request headers that the `Vary` header of the response names (names in lower case).
    pub vary: Vec<(String, String)>,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: Arc<[u8]>,
    /// The URL of the response.
    pub resp_url: String,
}

/// A cache as the profile keeps it: origin, name, entries.
pub type SavedCache = (String, String, Vec<CacheEntry>);

/// A query: the request, and the options of `match`, `matchAll`, `delete` and `keys`.
pub(crate) struct Query<'a> {
    pub url: &'a str,
    pub method: &'a str,
    /// The request headers (names in lower case).
    pub headers: &'a [(String, String)],
    pub ignore_search: bool,
    pub ignore_method: bool,
    pub ignore_vary: bool,
}

/// The caches of one origin, and its log when a profile keeps it.
#[derive(Default)]
struct Origin {
    list: List,
    log: Option<Log>,
    /// The id of the next put.
    next: u64,
}

#[derive(Default)]
pub(crate) struct Caches {
    by_origin: HashMap<String, Origin>,
    /// The directory of the profile, when it keeps the caches. An origin is read from its log at its first use.
    profile: Option<PathBuf>,
    /// The profile has an old `caches.bin` that no page has taken over yet.
    legacy: bool,
    /// Moves when the data changes (the profile writes it again).
    pub rev: u64,
}

fn no_fragment(u: &str) -> &str {
    u.split('#').next().unwrap_or("")
}

fn no_search(u: &str) -> &str {
    no_fragment(u).split('?').next().unwrap_or("")
}

/// The header names of the `Vary` values in `headers`, in lower case.
pub(crate) fn vary_names(headers: &[(String, String)]) -> Vec<String> {
    headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("vary")).flat_map(|(_, v)| v.split(',')).map(|n| n.trim().to_ascii_lowercase()).filter(|n| !n.is_empty()).collect()
}

fn header<'h>(list: &'h [(String, String)], name: &str) -> Option<&'h str> {
    list.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

impl Query<'_> {
    fn matches(&self, e: &CacheEntry) -> bool {
        let same = if self.ignore_search { no_search(self.url) == no_search(&e.url) } else { no_fragment(self.url) == e.url };
        if !same {
            return false;
        }
        if self.ignore_vary {
            return true;
        }
        vary_names(&e.headers).iter().all(|n| n != "*" && header(self.headers, n) == header(&e.vary, n))
    }

    /// A query that is not GET finds nothing unless `ignoreMethod`.
    fn usable(&self) -> bool {
        self.ignore_method || self.method.eq_ignore_ascii_case("GET")
    }
}

impl Caches {
    /// Keep the caches in the profile `dir` from now on (`profile.rs`). Nothing is read here but the name of the old file.
    pub(crate) fn use_disk(&mut self, dir: &Path) {
        (self.profile, self.legacy) = (Some(dir.to_path_buf()), dir.join("caches.bin").exists());
    }

    /// The old `caches.bin` is taken over before the first log is read. A file that cannot be taken over, or is damaged: the
    /// caches of this session are in memory and the file stays.
    fn take_over(&mut self) {
        if !std::mem::take(&mut self.legacy) {
            return;
        }
        if let Some(Err(e)) = self.profile.as_deref().map(crate::cache_log::migrate) {
            eprintln!("bare: {e}");
            self.profile = None;
        }
    }

    /// The caches of `origin`: read from the log at the first use.
    fn origin_mut(&mut self, origin: &str) -> &mut Origin {
        self.take_over();
        if !self.by_origin.contains_key(origin) {
            let kept = self.profile.as_ref().filter(|_| !matches!(origin, "null" | ""));
            let o = match kept.map(|p| crate::cache_log::open(&p.join("caches"), origin)) {
                Some(Ok((list, next, log))) => Origin { list, log: Some(log), next },
                Some(Err(e)) => {
                    eprintln!("bare: {e}");
                    Origin::default()
                }
                None => Origin::default(),
            };
            self.by_origin.insert(origin.to_string(), o);
        }
        self.by_origin.get_mut(origin).expect("made above")
    }

    /// `caches.open(name)`: make the cache when it is not there.
    pub(crate) fn open(&mut self, origin: &str, name: &str) {
        let o = self.origin_mut(origin);
        if !o.list.iter().any(|c| c.0 == name) {
            o.list.push((name.to_string(), Vec::new()));
            o.log.iter_mut().for_each(|l| l.make(name));
            self.rev += 1;
        }
    }

    pub(crate) fn has(&mut self, origin: &str, name: &str) -> bool {
        self.origin_mut(origin).list.iter().any(|c| c.0 == name)
    }

    /// `caches.delete(name)`.
    pub(crate) fn delete(&mut self, origin: &str, name: &str) -> bool {
        let o = self.origin_mut(origin);
        let n = o.list.len();
        o.list.retain(|c| c.0 != name);
        let gone = o.list.len() != n;
        if gone {
            o.log.iter_mut().for_each(|l| l.drop_cache(name));
            self.rev += 1;
        }
        gone
    }

    /// `caches.keys()`: the names in creation order.
    pub(crate) fn names(&mut self, origin: &str) -> Vec<String> {
        self.origin_mut(origin).list.iter().map(|c| c.0.clone()).collect()
    }

    /// `cache.put`: the entries that the request matches go, the new one goes at the end. False when the cache is gone.
    pub(crate) fn put(&mut self, origin: &str, name: &str, headers: &[(String, String)], e: CacheEntry) -> bool {
        let o = self.origin_mut(origin);
        let Some(c) = o.list.iter_mut().find(|c| c.0 == name) else { return false };
        let q = Query { url: &e.url, method: "GET", headers, ignore_search: false, ignore_method: false, ignore_vary: false };
        let removed: Vec<u64> = c.1.iter().filter(|s| q.matches(&s.e)).map(|s| s.id).collect();
        c.1.retain(|s| !removed.contains(&s.id));
        let id = o.next;
        o.next += 1;
        o.log.iter_mut().for_each(|l| l.put(name, id, &removed, &e));
        c.1.push(Slot { id, e, loc: None });
        self.rev += 1;
        true
    }

    /// The entries that `q` matches, in order: in the cache `name`, or in all the caches of the origin (`None`). `first`: stop at
    /// the first one. A query with no URL (`keys()`, `matchAll()`) takes all the entries.
    pub(crate) fn find(&mut self, origin: &str, name: Option<&str>, q: Option<&Query>, first: bool) -> Vec<CacheEntry> {
        self.find_bodies(origin, name, q, first, true)
    }

    /// `find`; `bodies` false gives empty bodies (`keys()` needs none, and a body is read from the file).
    pub(crate) fn find_bodies(&mut self, origin: &str, name: Option<&str>, q: Option<&Query>, first: bool, bodies: bool) -> Vec<CacheEntry> {
        let mut out = Vec::new();
        if q.is_some_and(|q| !q.usable()) {
            return out;
        }
        let o = self.origin_mut(origin);
        for (n, slots) in &o.list {
            if name.is_some_and(|x| x != n) {
                continue;
            }
            for s in slots {
                if q.is_none_or(|q| q.matches(&s.e)) {
                    out.extend(s.entry(o.log.as_ref(), bodies));
                    if first && !out.is_empty() {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// `cache.delete(request)`: false when nothing matched.
    pub(crate) fn delete_entries(&mut self, origin: &str, name: &str, q: &Query) -> bool {
        if !q.usable() {
            return false;
        }
        let o = self.origin_mut(origin);
        let Some(c) = o.list.iter_mut().find(|c| c.0 == name) else { return false };
        let removed: Vec<u64> = c.1.iter().filter(|s| q.matches(&s.e)).map(|s| s.id).collect();
        if removed.is_empty() {
            return false;
        }
        c.1.retain(|s| !removed.contains(&s.id));
        o.log.iter_mut().for_each(|l| l.del(name, &removed));
        self.rev += 1;
        true
    }

    /// The caches of all origins, for tests and drivers: the loaded ones and the ones in the profile. An opaque origin ("null") is not
    /// kept.
    pub(crate) fn export(&mut self) -> Vec<SavedCache> {
        self.take_over();
        for o in self.profile.as_ref().map(|p| crate::cache_log::origins(&p.join("caches"))).unwrap_or_default() {
            self.origin_mut(&o);
        }
        let mut origins: Vec<&String> = self.by_origin.keys().filter(|o| o.as_str() != "null").collect();
        origins.sort();
        origins.into_iter().flat_map(|o| { let og = &self.by_origin[o]; og.list.iter().map(move |(n, s)| (o.clone(), n.clone(), s.iter().filter_map(|s| s.entry(og.log.as_ref(), true)).collect())) }).collect()
    }

    /// Caches from the profile. A cache that exists already stays as it is.
    pub(crate) fn import(&mut self, list: &[SavedCache]) {
        for (origin, name, entries) in list {
            if self.has(origin, name) {
                continue;
            }
            self.open(origin, name);
            for e in entries {
                let o = self.origin_mut(origin);
                let id = o.next;
                o.next += 1;
                o.log.iter_mut().for_each(|l| l.put(name, id, &[], e));
                o.list.iter_mut().find(|c| &c.0 == name).expect("made above").1.push(Slot { id, e: e.clone(), loc: None });
                self.rev += 1;
            }
        }
    }

    /// Write what changed to the logs, `fsync` them, and compact the ones that the rule names (`cache_log.rs`). `last`: the profile ends.
    /// Gives the first failure; the data of a failed log stays in memory and the next call tries again.
    pub(crate) fn flush(&mut self, last: bool) -> Result<(), String> {
        let mut done = Ok(());
        for o in self.by_origin.values_mut() {
            if let Some(l) = &mut o.log {
                if let Err(e) = l.flush(&mut o.list, last) {
                    done = done.and(Err(e));
                }
            }
        }
        done
    }
}

/// The caches that a profile directory holds now, read from the files: the logs, and an old `caches.bin` for the origins that have no
/// log. It changes nothing.
pub(crate) fn read_all(profile: &Path) -> Result<Vec<SavedCache>, String> {
    let dir = profile.join("caches");
    let mut out: Vec<SavedCache> = Vec::new();
    let mut origins = crate::cache_log::origins(&dir);
    origins.sort();
    for origin in origins {
        let (list, _, log) = crate::cache_log::open(&dir, &origin)?;
        out.extend(list.into_iter().map(|(n, s)| (origin.clone(), n, s.iter().filter_map(|s| s.entry(Some(&log), true)).collect())));
    }
    for c in crate::profile::read_legacy(profile)?.unwrap_or_default() {
        if !out.iter().any(|o| o.0 == c.0) {
            out.push(c);
        }
    }
    Ok(out)
}
