//! Certificate revocation by CRL (`docs/internal/design-safety.md`, part 2).
//!
//! After a chain verifies, TLS calls [`check`] with the leaf and the certificate that signed it.
//! The leaf names its CRL shard (`http://`). The first connection that needs a shard fetches it
//! on a thread and waits at most [`WAIT`]. A list that verifies stays in memory until its
//! nextUpdate. A revoked leaf fails the connection.
//!
//! Soft fail: no URL, a failed fetch, a slow fetch or a list that does not verify lets the
//! connection go on. A failed shard is not asked again for [`RETRY_SECS`], and other
//! connections do not wait while a fetch runs. An attacker who can block the CRL server can
//! hide a revocation. Chrome and Firefox accept the same limit.

use crate::http::{Client, Request};
use bare_tls::crl::{self, Crl};
use bare_tls::x509::{self, Certificate};
use bare_url::Url;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::Duration;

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
}

/// The check that TLS runs: the shared lists, the real network.
pub(crate) fn check(leaf: &Certificate<'_>, issuer: &Certificate<'_>, now: i64) -> Result<(), String> {
    static LISTS: OnceLock<Lists> = OnceLock::new();
    LISTS.get_or_init(Lists::default).check(leaf, issuer, now, fetch)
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
    pub(crate) fn check(&'static self, leaf: &Certificate<'_>, issuer: &Certificate<'_>, now: i64, fetch: fn(&str) -> Option<Vec<u8>>) -> Result<(), String> {
        let Some(url) = crl::distribution_point(leaf) else { return Ok(()) };
        let cached = {
            let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
            match map.get(url) {
                Some(Entry::List(l)) if now <= l.next_update => Some(l.clone()),
                Some(Entry::Skip(until)) if now < *until => return Ok(()),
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
        let Some(list) = cached.or_else(|| self.load(url, issuer, now, fetch)) else { return Ok(()) };
        if list.is_revoked(leaf.serial) { Err(format!("the certificate is revoked ({url})")) } else { Ok(()) }
    }

    /// Fetch and verify on a thread. The thread stores the result, also after [`WAIT`] ran out.
    fn load(&'static self, url: &str, issuer: &Certificate<'_>, now: i64, fetch: fn(&str) -> Option<Vec<u8>>) -> Option<Arc<Crl>> {
        let (tx, rx) = mpsc::channel();
        let (url, der) = (url.to_string(), issuer.der.to_vec());
        let job = move || {
            let list = fetch(&url).and_then(|bytes| crl::parse(&bytes, &x509::parse(&der).ok()?, &url, now).ok()).map(Arc::new);
            let entry = list.clone().map_or(Entry::Skip(now + RETRY_SECS), Entry::List);
            self.map.lock().unwrap_or_else(|e| e.into_inner()).insert(url, entry);
            let _ = tx.send(list);
        };
        thread::Builder::new().name("crl".into()).spawn(job).ok()?;
        rx.recv_timeout(WAIT).ok().flatten()
    }
}
