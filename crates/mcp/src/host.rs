//! The part of the server that every client of one process shares: the network client (its connections and reply cache) and the claims
//! of sessions on disk profiles. The profile owners themselves live in `bare::profile`, also per process. Everything else belongs to one
//! client (`Shared` in `main.rs`): its session names, saved states, open requests, output and temp folders.
use super::lock;
use std::sync::{Arc, Mutex, OnceLock};

/// What all clients of this process share. One `Host` serves a client over stdio (the server as it was), or all clients of the host
/// process (`--host`).
pub(crate) struct Host {
    /// The network client that every `open` forks: the connections and the reply cache outlive a session. A private reply is marked with
    /// the id of its cookie jar, so a client of another profile never gets it.
    pub net: Mutex<bare_net::http::Client>,
    /// A fork of `net` with the HTTP disk cache, made at the first session that may use it. It shares the connections and the memory cache.
    /// A session that asked for memory only forks `net`, which never touches the disk.
    disk: OnceLock<Mutex<bare_net::http::Client>>,
}

impl Host {
    pub fn new() -> Arc<Host> {
        Arc::new(Host { net: Mutex::new(bare_net::http::Client::new()), disk: OnceLock::new() })
    }

    /// The client for one `open`: with the disk cache (`disk`) or with memory only.
    pub fn fork(&self, disk: bool) -> bare_net::http::Client {
        if !disk {
            return lock(&self.net).fork();
        }
        // The folder of the CRL store is set by the first client that has a disk cache, so it waits for the first session that uses one.
        lock(self.disk.get_or_init(|| Mutex::new(lock(&self.net).fork().with_disk_cache(bare_os::agent_cache_dir().map(|d| d.join("http")))))).fork()
    }
}

/// The sessions of this process that use each disk profile, by directory.
static PROFILE_USERS: Mutex<Vec<(std::path::PathBuf, usize)>> = Mutex::new(Vec::new());

/// One session that uses a disk profile. The claim ends on drop.
pub(crate) struct ProfileUse(pub std::path::PathBuf);

impl ProfileUse {
    /// Claim `dir`. With `alone`, it is refused while another session uses it. Gives the claim and the number of other sessions.
    pub fn take(dir: &std::path::Path, alone: bool) -> Result<(ProfileUse, usize), ()> {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let mut all = lock(&PROFILE_USERS);
        let at = all.iter().position(|(d, _)| *d == dir).unwrap_or_else(|| { all.push((dir.clone(), 0)); all.len() - 1 });
        let others = all[at].1;
        if alone && others > 0 {
            return Err(());
        }
        all[at].1 += 1;
        Ok((ProfileUse(dir), others))
    }
}

impl Drop for ProfileUse {
    fn drop(&mut self) {
        let mut all = lock(&PROFILE_USERS);
        if let Some(at) = all.iter().position(|(d, _)| *d == self.0) {
            all[at].1 -= 1;
            if all[at].1 == 0 {
                all.swap_remove(at);
            }
        }
    }
}

/// The number of sessions of this process that use `dir`.
pub(crate) fn profile_users(dir: &std::path::Path) -> usize {
    let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    lock(&PROFILE_USERS).iter().find(|(d, _)| *d == dir).map_or(0, |(_, n)| *n)
}

