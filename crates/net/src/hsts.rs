//! HTTP Strict Transport Security (RFC 6797, `docs/internal/design-safety.md` part 1): the hosts that asked for HTTPS only.
//!
//! An HTTPS reply with `Strict-Transport-Security` marks its host for `max-age` seconds, and its subdomains with
//! `includeSubDomains`. The client then sends an `http://` request to a marked host to `https://` before any byte goes out.
//! IP hosts are never marked. A header with a bad or repeated directive is ignored.
//!
//! The preload list of Chromium is a table in read-only data (`hsts_preload.bin`, made by `tools/hsts_preload.py`): only the
//! pages that a lookup touches count in RSS.

use std::collections::HashMap;

#[derive(Default, Debug, Clone)]
pub struct Hsts {
    /// The host (lower case): the end of the mark in Unix seconds, and whether the subdomains are marked too.
    hosts: HashMap<String, (u64, bool)>,
    /// Moves at each change, so that a saver writes only when needed.
    rev: u64,
}

impl Hsts {
    /// Read a `Strict-Transport-Security` value that `host` sent over HTTPS at `now` (Unix seconds).
    pub fn note(&mut self, host: &str, value: &str, now: u64) {
        if host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok() {
            return;
        }
        let (mut age, mut subs) = (None, false);
        for d in value.split(';').map(str::trim).filter(|d| !d.is_empty()) {
            let (name, v) = d.split_once('=').map_or((d, None), |(n, v)| (n.trim(), Some(v.trim().trim_matches('"'))));
            if name.eq_ignore_ascii_case("max-age") {
                match v.and_then(|v| v.parse::<u64>().ok()) {
                    Some(a) if age.is_none() => age = Some(a),
                    _ => return,
                }
            } else if name.eq_ignore_ascii_case("includesubdomains") {
                if subs {
                    return;
                }
                subs = true;
            }
        }
        let Some(age) = age else { return };
        let host = host.to_ascii_lowercase();
        let changed = if age == 0 { self.hosts.remove(&host).is_some() } else { self.hosts.insert(host, (now.saturating_add(age), subs)).is_none_or(|old| old != (now.saturating_add(age), subs)) };
        self.rev += u64::from(changed);
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// The marks that have not ended at `now`: host, end, subdomains.
    pub fn export(&self, now: u64) -> Vec<(String, u64, bool)> {
        let mut out: Vec<_> = self.hosts.iter().filter(|(_, (end, _))| *end > now).map(|(h, &(end, subs))| (h.clone(), end, subs)).collect();
        out.sort();
        out
    }

    /// Add saved marks. A mark that is already here stays.
    pub fn import(&mut self, list: Vec<(String, u64, bool)>) {
        for (host, end, subs) in list {
            self.hosts.entry(host).or_insert((end, subs));
        }
    }

    /// Must a request to `host` at `now` use HTTPS? The host itself, or a parent marked with `includeSubDomains`.
    pub fn wants_https(&self, host: &str, now: u64) -> bool {
        let host = host.to_ascii_lowercase();
        if preloaded(&host) {
            return true;
        }
        if self.hosts.is_empty() {
            return false;
        }
        let mut name = host.as_str();
        let mut exact = true;
        loop {
            if let Some(&(end, subs)) = self.hosts.get(name)
                && end > now
                && (exact || subs)
            {
                return true;
            }
            let Some((_, parent)) = name.split_once('.') else { return false };
            (name, exact) = (parent, false);
        }
    }
}

/// The time now in Unix seconds.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

static PRELOAD: &[u8] = include_bytes!("hsts_preload.bin");

/// The table: the entry count, the block offsets and the data.
fn table() -> (usize, &'static [u8], &'static [u8]) {
    let word = |i: usize| u32::from_le_bytes(PRELOAD[i..i + 4].try_into().unwrap()) as usize;
    debug_assert!(PRELOAD.starts_with(b"barehp01"));
    let (n, blocks) = (word(8), word(12));
    (n, &PRELOAD[16..16 + 4 * blocks], &PRELOAD[16 + 4 * blocks..])
}

/// The entries of the block at `at`, in order: the key and its flags. `f` stops the walk with `false`.
fn walk(data: &[u8], mut at: usize, count: usize, mut f: impl FnMut(&[u8], u8) -> bool) {
    let mut key = Vec::with_capacity(64);
    for i in 0..count {
        let (shared, len) = if i == 0 { (0, data[at] as usize) } else { (data[at] as usize, data[at + 1] as usize) };
        at += if i == 0 { 1 } else { 2 };
        key.truncate(shared);
        key.extend_from_slice(&data[at..at + len]);
        at += len;
        let flags = data[at];
        at += 1;
        if !f(&key, flags) {
            return;
        }
    }
}

/// The flags of `key` in the table, if it is there.
fn find(key: &[u8]) -> Option<u8> {
    let (n, offsets, data) = table();
    let blocks = offsets.len() / 4;
    let off = |b: usize| u32::from_le_bytes(offsets[4 * b..4 * b + 4].try_into().unwrap()) as usize;
    let first = |b: usize| {
        let at = off(b);
        &data[at + 1..at + 1 + data[at] as usize]
    };
    // The last block whose first key is not after `key`.
    let (mut lo, mut hi) = (0, blocks);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if first(mid) <= key { lo = mid + 1 } else { hi = mid }
    }
    let b = lo.checked_sub(1)?;
    let mut found = None;
    walk(data, off(b), (n - 32 * b).min(32), |k, flags| {
        if k == key {
            found = Some(flags);
        }
        k < key
    });
    found
}

/// Is `host` (lower case) or a parent with "include subdomains" on the preload list?
fn preloaded(host: &str) -> bool {
    let mut key = Vec::with_capacity(host.len());
    let labels: Vec<&str> = host.split('.').collect();
    for (i, label) in labels.iter().rev().enumerate() {
        if i > 0 {
            key.push(b'.');
        }
        key.extend_from_slice(label.as_bytes());
        // `key` is now the parent made of the last i + 1 labels.
        if let Some(flags) = find(&key)
            && (i + 1 == labels.len() || flags & 1 == 1)
        {
            return true;
        }
    }
    false
}

/// Every key of the table, in order (for a test).
#[cfg(test)]
pub(crate) fn preload_keys() -> Vec<Vec<u8>> {
    let (n, offsets, data) = table();
    let mut out = Vec::with_capacity(n);
    for b in 0..offsets.len() / 4 {
        let at = u32::from_le_bytes(offsets[4 * b..4 * b + 4].try_into().unwrap()) as usize;
        walk(data, at, (n - 32 * b).min(32), |k, _| (out.push(k.to_vec()), true).1);
    }
    out
}
