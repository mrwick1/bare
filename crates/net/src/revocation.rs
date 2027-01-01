//! Certificate revocation by CRL (`docs/internal/design-safety.md`, part 2).
//!
//! After a chain verifies, TLS calls [`check`] with the leaf and the certificate that signed it.
//! The leaf names its CRL shard (`http://`). The first connection that needs a shard fetches it
//! on a thread and waits at most [`WAIT`]. A list that verifies stays in memory until its
//! nextUpdate. A revoked leaf fails the connection.
//!
//! During that wait, a request that says nothing about the user (`http::Plan::early`) may already go out. No byte
//! of the reply is read before the check passes, so a revoked site gets such a request, and the page gets nothing.
//!
//! Soft fail: no URL, a failed fetch, a slow fetch or a list that does not verify lets the
//! connection go on.
//!
//! Disk: a list that verifies is also written to `<cache dir>/crl/<hash of the URL>.crl` as the
//! DER the server sent. A restart reads it before it asks the network, and verifies it again,
//! so a changed file is not trusted. A file past its nextUpdate is fetched again. A failed shard is not asked again for [`RETRY_SECS`], and other
//! connections do not wait while a fetch runs. An attacker who can block the CRL server can
//! hide a revocation. Chrome and Firefox accept the same limit.

use crate::http::{Client, Request};
use bare_tls::crl::{self, Crl, Pending};
use bare_tls::x509::{self, Certificate};
use bare_url::Url;
use bare_tls::sha256::sha256;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// The longest time a connection waits for a CRL.
pub(crate) const WAIT: Duration = Duration::from_secs(3);
/// After a failed fetch, do not ask this shard again for this long.
const RETRY_SECS: i64 = 600;
/// A fetch in flight blocks a new fetch of the same shard for this long at most.
const PENDING_SECS: i64 = 60;
/// The biggest CRL this reads. A Let's Encrypt shard is about 150 KB.
const MAX_CRL: usize = 4 << 20;
/// Shards kept in memory. A full map drops the expired ones, then all.
const MAX_LISTS: usize = 64;

enum Entry {
    List(Arc<Crl>),
    /// Do not fetch before this Unix time (a failed or a running fetch).
    Skip(i64),
}

#[derive(Default)]
pub(crate) struct Lists {
    map: Mutex<HashMap<String, Entry>>,
    /// The disk store. Unset: memory only.
    dir: OnceLock<PathBuf>,
}

static LISTS: OnceLock<Lists> = OnceLock::new();

/// The check that TLS runs: the shared lists, the real network.
pub(crate) fn check(leaf: &Certificate<'_>, issuer: &Certificate<'_>, now: i64, early: bool) -> Result<Option<Pending>, String> {
    let rest = LISTS.get_or_init(Lists::default).begin(leaf, issuer, now, fetch)?;
    match rest {
        Some(rest) if !early => rest().map(|()| None),
        rest => Ok(rest),
    }
}

/// Keep the shared lists on disk in this directory. The first call wins.
pub(crate) fn use_dir(dir: PathBuf) {
    LISTS.get_or_init(Lists::default).use_dir(dir);
}

/// GET the CRL over plain HTTP. No redirect is followed, so no TLS runs here.
fn fetch(url: &str) -> Option<Vec<u8>> {
    let url = Url::parse(url).ok()?;
    let r = Client::new().send_once(&Request::get(&url), MAX_CRL).ok()?;
    if r.status != 200 {
        return None;
    }
    Some(Arc::try_unwrap(r).map_or_else(|r| r.body.clone(), |r| r.body))
}

impl Lists {
    pub(crate) fn use_dir(&self, dir: PathBuf) {
        let _ = self.dir.set(dir);
    }

    fn file(&self, url: &str) -> Option<PathBuf> {
        let h = sha256(url.as_bytes());
        let name: String = h[..16].iter().map(|b| format!("{b:02x}")).collect();
        Some(self.dir.get()?.join(name + ".crl"))
    }

    /// The disk copy if it verifies and is fresh, else the network. A fetched list that
    /// verifies is written to disk (temp file, then rename). Disk errors are a miss.
    fn read(&self, url: &str, issuer: &Certificate<'_>, now: i64, fetch: fn(&str) -> Option<Vec<u8>>) -> Option<Crl> {
        let file = self.file(url);
        if let Some(list) = file.as_ref().and_then(|f| fs::read(f).ok()).and_then(|b| crl::parse(&b, issuer, url, now).ok()) {
            return Some(list);
        }
        let bytes = fetch(url)?;
        let list = crl::parse(&bytes, issuer, url, now).ok()?;
        if let Some(file) = file {
            let temp = file.with_extension("tmp");
            let _ = fs::create_dir_all(file.parent()?).and_then(|_| fs::write(&temp, &bytes)).and_then(|_| fs::rename(&temp, &file));
        }
        Some(list)
    }

    /// `begin`, and wait for the answer.
    #[cfg(test)]
    pub(crate) fn check(&'static self, leaf: &Certificate<'_>, issuer: &Certificate<'_>, now: i64, fetch: fn(&str) -> Option<Vec<u8>>) -> Result<(), String> {
        self.begin(leaf, issuer, now, fetch)?.map_or(Ok(()), |rest| rest())
    }

    /// The answer from memory, or the rest of the check: it waits for the list.
    pub(crate) fn begin(&'static self, leaf: &Certificate<'_>, issuer: &Certificate<'_>, now: i64, fetch: fn(&str) -> Option<Vec<u8>>) -> Result<Option<Pending>, String> {
        let Some(url) = crl::distribution_point(leaf) else { return Ok(None) };
        let cached = {
            let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
            match map.get(url) {
                Some(Entry::List(l)) if now <= l.next_update => Some(l.clone()),
                Some(Entry::Skip(until)) if now < *until => return Ok(None),
                _ => {
                    if map.len() >= MAX_LISTS {
                        map.retain(|_, e| matches!(e, Entry::List(l) if now <= l.next_update));
                        if map.len() >= MAX_LISTS {
                            map.clear();
                        }
                    }
                    map.insert(url.to_string(), Entry::Skip(now + PENDING_SECS));
                    None
                }
            }
        };
        let (serial, name) = (leaf.serial.to_vec(), url.to_string());
        let verdict = move |list: &Crl| if list.is_revoked(&serial) { Err(format!("the certificate is revoked ({name})")) } else { Ok(()) };
        if let Some(list) = cached {
            return verdict(&list).map(|()| None);
        }
        let Some(rx) = self.load(url, issuer, now, fetch) else { return Ok(None) };
        let end = Instant::now() + WAIT;
        Ok(Some(Box::new(move || match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Some(list)) => verdict(&list),
            _ => Ok(()),
        })))
    }

    /// Fetch and verify on a thread. The thread stores the result, also after [`WAIT`] ran out.
    fn load(&'static self, url: &str, issuer: &Certificate<'_>, now: i64, fetch: fn(&str) -> Option<Vec<u8>>) -> Option<mpsc::Receiver<Option<Arc<Crl>>>> {
        let (tx, rx) = mpsc::channel();
        let (url, der) = (url.to_string(), issuer.der.to_vec());
        let job = move || {
            let list = x509::parse(&der).ok().and_then(|issuer| self.read(&url, &issuer, now, fetch)).map(Arc::new);
            let entry = list.clone().map_or(Entry::Skip(now + RETRY_SECS), Entry::List);
            self.map.lock().unwrap_or_else(|e| e.into_inner()).insert(url, entry);
            let _ = tx.send(list);
        };
        thread::Builder::new().name("crl".into()).spawn(job).ok()?;
        Some(rx)
    }
}
