//! HTTP Strict Transport Security (RFC 6797, `docs/internal/design-safety.md` part 1): the hosts that asked for HTTPS only.
//!
//! An HTTPS reply with `Strict-Transport-Security` marks its host for `max-age` seconds, and its subdomains with
//! `includeSubDomains`. The client then sends an `http://` request to a marked host to `https://` before any byte goes out.
//! IP hosts are never marked. A header with a bad or repeated directive is ignored.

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
        if self.hosts.is_empty() {
            return false;
        }
        let host = host.to_ascii_lowercase();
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
