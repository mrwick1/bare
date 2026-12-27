//! A persistent profile (`docs/internal/design-persistent-profile.md`, step 2): a directory that keeps the cookies and the
//! `localStorage` of a session, so that a new process opens with the same login. IndexedDB has a log per origin (step 3).
//!
//! ```text
//! <profile>/profile.lock   the process id of the holder; the holder keeps an OS lock on the file
//! <profile>/cookies.bin    all cookies, session cookies too (as Chrome keeps them for a session restore)
//! <profile>/local.bin      the `localStorage` items of all origins
//! <profile>/permissions.bin the permission decisions of all origins (`browser_notification.rs`)
//! <profile>/sw.bin        the service worker registrations with an active worker, and their script text (`sw_hub.rs`)
//! <profile>/caches/*.log   the Cache API log of each origin (`cache_log.rs`); an old `caches.bin` is split into these at the first use
//! <profile>/idb/*.log      the IndexedDB log of each origin (`browser_idb_log.rs`)
//! <profile>/session.bin    the tabs of the window (`shell.rs`), for a restore after a restart or a crash
//! <profile>/bookmarks.bin  the bookmarks: URL and title of each
//! <profile>/hsts.bin       the hosts that asked for HTTPS only: host, end in Unix seconds, subdomains
//!
//! file    = 8 bytes magic, payload, u32 CRC-32 of the bytes before it
//! cookies = u32 count, (str name, str value, str domain, str path, u8 flags, u8 same site, f64 expires ms or NaN)*
//! local   = u32 origins, (str origin, u32 items, (str key, str value)*)*
//! perms   = u32 count, (str origin, str name, u8 decision)*      decision: 1 granted, 2 denied
//! sw      = u32 count, (str scope, str script URL, u8 updateViaCache, u8 module, str script text)*
//! caches  = the old `caches.bin` only: u32 count, (str origin, str name, u32 entries, entry*)*
//! entry   = str URL, pairs vary, u16 status, str status text, pairs headers, bytes body, str response URL
//! pairs   = u32 count, (str name, str value)*
//! session = u32 current tab, pairs of (URL, tab name)
//! bytes   = u32 length, bytes
//! str     = u32 length, UTF-8 bytes
//! ```
//!
//! Numbers are little endian. Flags: 1 host-only, 2 secure, 4 HttpOnly. Same site: 0 unset, 1 None, 2 Lax, 3 Strict.
//!
//! A write goes to a temporary file (mode 0600), `fsync`, then a rename over the old file: a crash leaves the old file or the new
//! one, never a part. The directory has mode 0700. The files hold live credentials: no message here holds a value.
//!
//! The lock is an OS lock (`File::try_lock`), so the OS frees it when the holder ends, also after a crash or a kill: a stale
//! `profile.lock` file is taken over. Another process is refused.
//!
//! One process has one `Owner` for each open profile (`docs/internal/design-shared-profiles.md`, section 7). The first `open` takes
//! the lock; a later `open` of the same directory joins the live owner. The owner holds the live cookies, `localStorage`, IndexedDB,
//! caches and permissions (`SharedStorage`), the saved service worker registrations and the one writer. A `Profile` is a handle to the
//! owner. The last handle writes the rest, then frees the lock; `open` of the same directory waits for that end, so it reads
//! everything that the old owner wrote.
//!
//! A `Saver` (one per page) calls the owner: it writes a file when its revision moved, at most once per second (`Page::tick`), and at
//! drop. A tick that finds the writer busy asks to be called again. The IndexedDB logs follow the same timing; at drop and at `flush`
//! they get an `fsync` too. sessionStorage is not saved, as in all browsers.

use crate::browser_navigation_storage::{OriginItems, Permission, SharedStorage, StorageState, WebStorage};
use bare_net::cookie::{Cookie, SameSite};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// The name of the profile that an entry point opens when it is given none.
pub const DEFAULT: &str = "default";
/// The shortest time between two writes of a profile.
const EVERY: Duration = Duration::from_secs(1);
const COOKIES: (&str, &[u8; 8]) = ("cookies.bin", b"bareck01");
const LOCAL: (&str, &[u8; 8]) = ("local.bin", b"barels01");
const PERMS: (&str, &[u8; 8]) = ("permissions.bin", b"barepm01");
const SW: (&str, &[u8; 8]) = ("sw.bin", b"baresw01");
const CACHES: (&str, &[u8; 8]) = ("caches.bin", b"barecs01");
const SESSION: (&str, &[u8; 8]) = ("session.bin", b"baress01");
const BOOKMARKS: (&str, &[u8; 8]) = ("bookmarks.bin", b"barebm01");
const HSTS: (&str, &[u8; 8]) = ("hsts.bin", b"barehs01");

/// The tabs of a window: the index of the current tab, and the URL and the name of each tab.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tabs {
    pub cur: usize,
    pub tabs: Vec<(String, String)>,
}

/// An open profile: a handle to the owner of its directory. Clones share the owner, which ends with the last clone.
#[derive(Clone)]
pub struct Profile {
    owner: Arc<Owner>,
}

/// The owners that this process has, by the canonical path of `profile.lock`. A dead entry is an owner that is writing its rest: `open`
/// waits on `GONE` until its `Lock` removes the entry.
static OWNERS: Mutex<Option<HashMap<PathBuf, Weak<Owner>>>> = Mutex::new(None);
static GONE: Condvar = Condvar::new();

/// The OS lock of a profile. It is the last field of `Owner`: it frees the lock after the owner wrote its rest, then removes the entry.
struct Lock {
    file: Option<std::fs::File>,
    path: PathBuf,
}

impl Drop for Lock {
    fn drop(&mut self) {
        let mut owners = OWNERS.lock().unwrap_or_else(|e| e.into_inner());
        // The file closes, and the OS frees the lock, while no `open` of this path can start: it waits for the entry to go.
        drop(self.file.take());
        if let Some(map) = owners.as_mut() {
            map.remove(&self.path);
        }
        GONE.notify_all();
    }
}

/// The service worker registrations that the profile keeps, and the revision that moves at each change.
#[derive(Default)]
struct Workers {
    list: Vec<crate::sw_hub::SavedReg>,
    rev: u64,
}

/// What the writer knows: the revisions that are on disk, and the state of the writes.
struct Core {
    /// The cookies, `localStorage`, permissions, IndexedDB commits, service workers and caches that are on disk.
    saved: (u64, u64, u64, u64, u64, u64),
    last: Option<Instant>,
    /// A write failed: the first failure goes to stderr, the next ones are quiet.
    failed: bool,
    /// The files written so far (for tests).
    writes: u32,
}

/// The live state of one open profile in this process. Pages hold it through `Profile`.
pub(crate) struct Owner {
    dir: PathBuf,
    /// The live parts, made from the files at the first `storage`. A profile that no page used (a window that only keeps tabs) has none.
    live: OnceLock<SharedStorage>,
    /// Makes `live`: one thread reads the files.
    init: Mutex<()>,
    idb: Arc<crate::browser_idb::log::Disk>,
    workers: Mutex<Workers>,
    core: Mutex<Core>,
    /// Last: it ends after the final write.
    _lock: Lock,
}

impl Drop for Owner {
    /// The last handle is gone: write the rest, `fsync` the IndexedDB logs, and stop the logs. Then `_lock` frees the lock. Nothing else
    /// writes: no page is left, a log that a worker thread still holds is closed (`Disk::close`), and the lock stays until this ends.
    fn drop(&mut self) {
        self.flush(true);
        self.idb.close();
    }
}

/// Why `Profile::open` failed.
#[derive(Debug)]
pub enum OpenError {
    /// Another holder has the lock: its process id, when the file names one.
    Locked(Option<u32>),
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            OpenError::Locked(Some(pid)) => write!(f, "the profile is in use by process {pid}"),
            OpenError::Locked(None) => write!(f, "the profile is in use by another process"),
            OpenError::Other(e) => f.write_str(e),
        }
    }
}

impl Profile {
    /// The directory of `name`: a value with a path separator is a path, a name is in `<data>/profiles`.
    pub fn dir_of(name: &str, data: Option<&Path>) -> Result<PathBuf, String> {
        if name.contains(['/', std::path::MAIN_SEPARATOR]) {
            return Ok(PathBuf::from(name));
        }
        if matches!(name, "" | "." | "..") {
            return Err(format!("profile {name:?}: not a profile name"));
        }
        let data = data.ok_or_else(|| format!("profile {name}: no data directory (BARE_DATA_DIR is empty, or unset in a debug or cargo-target build); give a path"))?;
        Ok(data.join("profiles").join(name))
    }

    /// Open the profile in `dir`: make the directory (mode 0700). When this process has the profile open, join its owner. Else take the
    /// lock. A profile that another process holds is `Locked`.
    pub fn open(dir: &Path) -> Result<Profile, OpenError> {
        let err = |what: &str, e: io::Error| OpenError::Other(format!("{}: cannot {what} ({})", dir.display(), e.kind()));
        bare_os::fs::create_private_dir(dir).map_err(|e| err("make the profile directory", e))?;
        let path = dir.join("profile.lock");
        let path = std::fs::canonicalize(dir).map_or(path, |d| d.join("profile.lock"));
        let mut owners = OWNERS.lock().unwrap_or_else(|e| e.into_inner());
        // The registry is held from here to the insert: no other `open` of this process makes an owner for the same path in between.
        loop {
            match owners.get_or_insert_with(HashMap::new).get(&path).map(Weak::upgrade) {
                Some(Some(owner)) => return Ok(Profile { owner }),
                // The owner is ending. Its `Lock` removes the entry after it freed the OS lock.
                Some(None) => owners = GONE.wait(owners).unwrap_or_else(|e| e.into_inner()),
                None => break,
            }
        }
        let mut f = bare_os::fs::open_private(&path).map_err(|e| err("open profile.lock", e))?;
        match f.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(OpenError::Locked(std::fs::read_to_string(&path).ok().and_then(|s| s.trim().parse().ok()))),
            Err(std::fs::TryLockError::Error(e)) => return Err(err("lock profile.lock", e)),
        }
        f.set_len(0).and_then(|_| f.write_all(std::process::id().to_string().as_bytes())).map_err(|e| err("write profile.lock", e))?;
        let idb = crate::browser_idb::log::Disk::new(dir);
        let core = Core { saved: (0, 0, 0, 0, 0, 0), last: None, failed: false, writes: 0 };
        let owner = Arc::new(Owner { dir: dir.to_path_buf(), live: OnceLock::new(), init: Mutex::new(()), idb, workers: Mutex::default(), core: Mutex::new(core), _lock: Lock { file: Some(f), path: path.clone() } });
        owners.get_or_insert_with(HashMap::new).insert(path, Arc::downgrade(&owner));
        Ok(Profile { owner })
    }

    /// The handle of the owner that this process has open for `dir`, if any. It takes no lock and makes no file.
    pub fn joined(dir: &Path) -> Option<Profile> {
        let path = std::fs::canonicalize(dir).ok()?.join("profile.lock");
        let owners = OWNERS.lock().unwrap_or_else(|e| e.into_inner());
        owners.as_ref()?.get(&path)?.upgrade().map(|owner| Profile { owner })
    }

    /// A new store over the live state of this profile: the cookies, `localStorage`, IndexedDB, caches and permissions that every session
    /// of the profile shares, and an own `sessionStorage` and service worker hub (it starts with the saved registrations). The first call
    /// reads the files; a damaged file is an error that names it, and the next call reads again.
    pub fn storage(&self) -> Result<WebStorage, String> {
        let o = &self.owner;
        if o.live.get().is_none() {
            let _one = o.init.lock().unwrap_or_else(|e| e.into_inner());
            if o.live.get().is_none() {
                let mut st = self.load_parts()?;
                let regs = std::mem::take(&mut st.service_workers);
                let store = WebStorage::default();
                store.import(&st).map_err(|e| format!("{}: profile files: {e:?}", o.dir.display()))?;
                let live = store.parts();
                live.use_idb_disk(o.idb.clone());
                live.use_caches_disk(&o.dir);
                o.workers.lock().unwrap_or_else(|e| e.into_inner()).list = regs;
                let mut core = o.core.lock().unwrap_or_else(|e| e.into_inner());
                core.saved = o.revisions(&live);
                drop(core);
                let _ = o.live.set(live);
            }
        }
        let store = o.live.get().expect("made above").join(self.clone());
        store.sw_hub().borrow_mut().import(&o.workers.lock().unwrap_or_else(|e| e.into_inner()).list);
        Ok(store)
    }

    /// What an entry point opens for `name` (`None`: `default`). The profile `default`, when it is locked or cannot open, gives
    /// `None` (memory) and says why, so that a second agent is not blocked. Another profile that cannot open is an error.
    /// The text names the profile for a receipt. With no name and no data directory (profiles are off) the text is empty.
    pub fn pick(name: Option<&str>, data: Option<&Path>) -> Result<(Option<Profile>, String), String> {
        if name.is_none() && data.is_none() {
            return Ok((None, String::new()));
        }
        let name = name.unwrap_or(DEFAULT);
        let opened = Profile::dir_of(name, data).map_err(OpenError::Other).and_then(|d| Profile::open(&d));
        match opened {
            Ok(p) => Ok((Some(p), format!("profile {name}"))),
            Err(e) if name == DEFAULT => Ok((None, format!("profile {name} not used ({e}): this session is in memory"))),
            Err(e) => Err(format!("profile {name}: {e}")),
        }
    }

    /// `pick` in the data directory of this machine (`bare_os::data_dir`).
    pub fn choose(name: Option<&str>) -> Result<(Option<Profile>, String), String> {
        Profile::pick(name, bare_os::data_dir().as_deref())
    }

    /// Do both handles belong to one owner?
    #[cfg(test)]
    pub(crate) fn same(&self, other: &Profile) -> bool {
        Arc::ptr_eq(&self.owner, &other.owner)
    }

    /// Hold the writer, as a page that writes does (for tests).
    #[cfg(test)]
    pub(crate) fn hold_writer(&self) -> impl Sized + '_ {
        self.owner.core.lock().unwrap()
    }

    pub fn dir(&self) -> &Path {
        &self.owner.dir
    }

    /// The saved cookies, `localStorage` and permissions (no file: nothing). A damaged file is an error that names it.
    pub fn load(&self) -> Result<StorageState, String> {
        let mut st = self.load_parts()?;
        st.caches = crate::cache_store::read_all(&self.owner.dir)?;
        Ok(st)
    }

    /// `load` without the Cache API: its logs are read when a page first uses it.
    fn load_parts(&self) -> Result<StorageState, String> {
        let mut st = StorageState::default();
        if let Some(b) = self.read(COOKIES)? {
            st.cookies = decode_cookies(&b).ok_or_else(|| self.damaged(COOKIES.0))?;
        }
        if let Some(b) = self.read(LOCAL)? {
            st.local = decode_local(&b).ok_or_else(|| self.damaged(LOCAL.0))?;
        }
        if let Some(b) = self.read(PERMS)? {
            st.permissions = decode_perms(&b).ok_or_else(|| self.damaged(PERMS.0))?;
        }
        if let Some(b) = self.read(SW)? {
            st.service_workers = decode_sw(&b).ok_or_else(|| self.damaged(SW.0))?;
        }
        Ok(st)
    }

    /// The cookies that the profile holds now (live, not the file). An unreadable profile has none.
    pub fn cookies(&self) -> Vec<Cookie> {
        self.storage().map(|s| s.export_cookies()).unwrap_or_default()
    }

    /// The tabs of the last window. A missing or damaged file, or a file with no tab, gives `None`: the window starts empty.
    pub fn load_tabs(&self) -> Option<Tabs> {
        let b = self.read(SESSION).ok().flatten()?;
        let mut r = Reader(&b);
        let cur = r.u32()? as usize;
        let tabs = r.pairs()?;
        (r.0.is_empty() && cur < tabs.len()).then_some(Tabs { cur, tabs })
    }

    pub fn save_tabs(&self, t: &Tabs) -> Result<(), String> {
        let mut out = (t.cur as u32).to_le_bytes().to_vec();
        put_pairs(&mut out, &t.tabs);
        self.write(SESSION, out)
    }

    /// The bookmarks: URL and title. A missing or damaged file gives none.
    pub fn load_bookmarks(&self) -> Vec<(String, String)> {
        let Some(b) = self.read(BOOKMARKS).ok().flatten() else { return Vec::new() };
        let mut r = Reader(&b);
        r.pairs().filter(|_| r.0.is_empty()).unwrap_or_default()
    }

    pub fn save_bookmarks(&self, list: &[(String, String)]) -> Result<(), String> {
        let mut out = Vec::new();
        put_pairs(&mut out, list);
        self.write(BOOKMARKS, out)
    }

    /// Give the client the HSTS hosts of this profile. Call it before the first page loads.
    pub fn prime(&self, net: &bare_net::http::Client) {
        net.hsts().import(self.load_hsts());
    }

    /// The HSTS hosts: host, end in Unix seconds, subdomains. A missing or damaged file gives none.
    pub fn load_hsts(&self) -> Vec<(String, u64, bool)> {
        let Some(b) = self.read(HSTS).ok().flatten() else { return Vec::new() };
        let mut r = Reader(&b);
        let read = |r: &mut Reader| -> Option<Vec<(String, u64, bool)>> {
            let n = r.u32()?;
            let mut out = Vec::with_capacity(n.min(4096) as usize);
            for _ in 0..n {
                let host = r.str()?;
                let end = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
                out.push((host, end, r.take(1)?[0] != 0));
            }
            Some(out)
        };
        read(&mut r).filter(|_| r.0.is_empty()).unwrap_or_default()
    }

    pub fn save_hsts(&self, list: &[(String, u64, bool)]) -> Result<(), String> {
        let mut out = (list.len() as u32).to_le_bytes().to_vec();
        for (host, end, subs) in list {
            put_str(&mut out, host);
            out.extend(end.to_le_bytes());
            out.push(u8::from(*subs));
        }
        self.write(HSTS, out)
    }

    fn damaged(&self, name: &str) -> String {
        damaged_in(&self.owner.dir, name)
    }

    /// The payload of a file whose magic and CRC are right. `None`: no file.
    fn read(&self, file: (&str, &[u8; 8])) -> Result<Option<Vec<u8>>, String> {
        read_in(&self.owner.dir, file)
    }

    fn write(&self, file: (&str, &[u8; 8]), payload: Vec<u8>) -> Result<(), String> {
        write_file(&self.owner.dir, file, payload)
    }
}

/// The old `caches.bin` of the profile in `dir`, decoded (`cache_log::migrate` takes it over). `None`: no file.
pub(crate) fn read_legacy(dir: &Path) -> Result<Option<Vec<crate::cache_store::SavedCache>>, String> {
    match read_in(dir, CACHES)? {
        Some(b) => decode_caches(&b).map(Some).ok_or_else(|| damaged_in(dir, CACHES.0)),
        None => Ok(None),
    }
}

fn damaged_in(dir: &Path, name: &str) -> String {
    format!("{}: the profile file is damaged; delete it to start that part empty", dir.join(name).display())
}

/// The payload of a file in `dir` whose magic and CRC are right. `None`: no file. It changes nothing.
fn read_in(dir: &Path, (name, magic): (&str, &[u8; 8])) -> Result<Option<Vec<u8>>, String> {
    let path = dir.join(name);
    let b = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: cannot read ({})", path.display(), e.kind())),
    };
    let ok = b.len() >= 12 && b.starts_with(magic) && {
        let (body, crc) = b.split_at(b.len() - 4);
        crc32fast::hash(body).to_le_bytes() == crc
    };
    ok.then(|| b[8..b.len() - 4].to_vec()).map(Some).ok_or_else(|| damaged_in(dir, name))
}

/// What `profiles` tells about a profile directory.
pub struct Summary {
    /// The cookie domains with a cookie that has not expired (or is a session cookie), sorted.
    pub sites: Vec<String>,
    /// The newest change of a file in the directory (an open writes `profile.lock`).
    pub last_use: Option<std::time::SystemTime>,
}

/// The directories in the profiles folder of this machine, by name. No folder, or no data directory: none. It makes nothing.
pub fn list() -> Vec<(String, PathBuf)> {
    let Some(data) = bare_os::data_dir() else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(data.join("profiles")).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    out.sort();
    out
}

/// Read a profile directory for `profiles`: no lock, no new file, no new directory. A profile that this process has open gives its live
/// cookies. A damaged file is an error.
pub fn summarize(dir: &Path) -> Result<Summary, String> {
    let cookies = match Profile::joined(dir) {
        Some(p) => p.cookies(),
        None => match read_in(dir, COOKIES)? {
            Some(b) => decode_cookies(&b).ok_or_else(|| damaged_in(dir, COOKIES.0))?,
            None => Vec::new(),
        },
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64);
    let mut sites: Vec<String> = cookies.iter().filter(|c| c.expires.is_none_or(|e| e > now)).map(|c| c.domain.clone()).collect();
    sites.sort();
    sites.dedup();
    let last_use = std::fs::read_dir(dir).ok().and_then(|d| d.flatten().filter_map(|e| e.metadata().ok()?.modified().ok()).max());
    Ok(Summary { sites, last_use })
}

/// Write a file: magic, payload and CRC to a temporary file (mode 0600), `fsync`, then a rename over the old one.
fn write_file(dir: &Path, (name, magic): (&str, &[u8; 8]), payload: Vec<u8>) -> Result<(), String> {
    let (path, tmp) = (dir.join(name), dir.join(format!(".{name}.tmp")));
    let mut b = Vec::with_capacity(payload.len() + 12);
    b.extend_from_slice(magic);
    b.extend(payload);
    b.extend(crc32fast::hash(&b).to_le_bytes());
    // A crash during an earlier write can leave the temporary file; only the holder of the lock writes it.
    let _ = std::fs::remove_file(&tmp);
    let done = bare_os::fs::create_private(&tmp).and_then(|mut f| f.write_all(&b).and_then(|_| f.sync_all())).and_then(|_| std::fs::rename(&tmp, &path));
    done.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: cannot write ({})", path.display(), e.kind())
    })
}

/// How long a page waits before it asks the writer again, when another page was writing.
const BUSY: Duration = Duration::from_millis(20);

impl Owner {
    fn revisions(&self, live: &SharedStorage) -> (u64, u64, u64, u64, u64, u64) {
        let (c, l, p, k) = live.revisions();
        (c, l, p, self.idb.rev.load(Relaxed), self.workers.lock().unwrap_or_else(|e| e.into_inner()).rev, k)
    }

    /// Write what changed, unless the last write was less than a second ago, and unless another page is writing. Gives when to call
    /// again: a change waits for that time.
    fn tick(&self, now: Instant) -> Option<Instant> {
        let live = self.live.get()?;
        let mut core = match self.core.try_lock() {
            Ok(c) => c,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            // The writer is busy. This page does not wait for it: it asks again soon, so that no change stays unsaved.
            Err(std::sync::TryLockError::WouldBlock) => return Some(now + BUSY),
        };
        let rev = self.revisions(live);
        if rev == core.saved {
            return None;
        }
        if let Some(due) = core.last.map(|t| t + EVERY).filter(|&due| now < due) {
            return Some(due);
        }
        core.last = Some(now);
        self.write(&mut core, live, rev, false);
        None
    }

    /// Write what changed now, and `fsync` the IndexedDB logs. `last`: the profile ends (the Cache API logs of a large origin are
    /// compacted too).
    fn flush(&self, last: bool) {
        if self.live.get().is_some() {
            let mut core = self.core.lock().unwrap_or_else(|e| e.into_inner());
            self.flush_with(&mut core, last);
        }
    }

    fn flush_with(&self, core: &mut Core, last: bool) {
        let Some(live) = self.live.get() else { return };
        let rev = self.revisions(live);
        if rev != core.saved {
            self.write(core, live, rev, last);
        } else if last && let Err(e) = live.view().caches().flush(true) {
            eprintln!("bare: {e}");
        }
        live.flush_idb(true);
    }

    fn write(&self, core: &mut Core, live: &SharedStorage, rev: (u64, u64, u64, u64, u64, u64), last: bool) {
        let (dir, saved) = (&self.dir, core.saved);
        let store = live.view();
        let mut done = Ok(());
        if rev.0 != saved.0 {
            done = write_file(dir, COOKIES, encode_cookies(&store.export_cookies()));
            core.writes += 1;
        }
        if rev.1 != saved.1 && done.is_ok() {
            done = write_file(dir, LOCAL, encode_local(&store.export_area(false)));
            core.writes += 1;
        }
        if rev.2 != saved.2 && done.is_ok() {
            done = write_file(dir, PERMS, encode_perms(&store.export_permissions()));
            core.writes += 1;
        }
        if rev.4 != saved.4 && done.is_ok() {
            let list = self.workers.lock().unwrap_or_else(|e| e.into_inner()).list.clone();
            done = write_file(dir, SW, encode_sw(&list));
            core.writes += 1;
        }
        if rev.5 != saved.5 && done.is_ok() {
            done = store.caches().flush(last);
            core.writes += 1;
        }
        if rev.3 != saved.3 {
            // A log reports its own write failure.
            live.flush_idb(false);
        }
        match done {
            Ok(()) => core.saved = rev,
            Err(e) if !core.failed => {
                core.failed = true;
                eprintln!("bare: {e}");
            }
            Err(_) => {}
        }
    }

    /// Apply the change of one session's service workers to the saved list, by scope: `was` is what the session last gave, `now` what it
    /// has. A registration that is new or changed replaces the one of its scope; one that is gone leaves. The others stay.
    fn apply_workers(&self, was: &[crate::sw_hub::SavedReg], now: &[crate::sw_hub::SavedReg]) {
        let mut w = self.workers.lock().unwrap_or_else(|e| e.into_inner());
        let mut changed = false;
        for r in now.iter().filter(|r| !was.contains(r)) {
            match w.list.iter_mut().find(|o| o.scope == r.scope) {
                Some(o) if o == r => {}
                Some(o) => *o = r.clone(),
                None => w.list.push(r.clone()),
            }
            changed = true;
        }
        for r in was.iter().filter(|r| !now.iter().any(|n| n.scope == r.scope)) {
            let before = w.list.len();
            w.list.retain(|o| o.scope != r.scope);
            changed |= w.list.len() != before;
        }
        if changed {
            w.rev += 1;
        }
    }
}

/// One page's way to save its profile: it calls the owner. It holds the profile open, and writes the rest when it drops.
pub struct Saver {
    profile: Profile,
    store: WebStorage,
    /// The service worker registrations that this page's hub gave last, and its revision then.
    sw: (Vec<crate::sw_hub::SavedReg>, u64),
}

impl Saver {
    /// A saver for `store`, which `profile.storage()` made (or a store that shares its parts: a tab, a new window page).
    pub fn new(profile: Profile, store: WebStorage) -> Saver {
        let hub = store.sw_hub();
        let sw = (hub.borrow().export(), hub.borrow().rev);
        Saver { profile, store, sw }
    }

    /// Give the owner the service worker changes of this page.
    fn sync_workers(&mut self) {
        let hub = self.store.sw_hub();
        let rev = hub.borrow().rev;
        if rev != self.sw.1 {
            let now = hub.borrow().export();
            self.profile.owner.apply_workers(&self.sw.0, &now);
            self.sw = (now, rev);
        }
    }

    /// Write what changed, unless the last write was less than a second ago. Gives when to call again: a change waits for that time.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        self.sync_workers();
        self.profile.owner.tick(now)
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Write what changed now, and `fsync` the IndexedDB logs.
    pub(crate) fn flush(&mut self) {
        self.sync_workers();
        self.profile.owner.flush(false);
    }

    /// The files written so far (for tests).
    #[cfg(test)]
    pub(crate) fn writes(&self) -> u32 {
        self.profile.owner.core.lock().unwrap_or_else(|e| e.into_inner()).writes
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.flush();
    }
}

pub(crate) fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn encode_cookies(list: &[Cookie]) -> Vec<u8> {
    let mut out = (list.len() as u32).to_le_bytes().to_vec();
    for c in list {
        for s in [&c.name, &c.value, &c.domain, &c.path] {
            put_str(&mut out, s);
        }
        out.push(c.host_only as u8 | (c.secure as u8) << 1 | (c.http_only as u8) << 2);
        out.push(match c.same_site {
            SameSite::Unset => 0,
            SameSite::None => 1,
            SameSite::Lax => 2,
            SameSite::Strict => 3,
        });
        out.extend(c.expires.unwrap_or(f64::NAN).to_le_bytes());
    }
    out
}

fn encode_local(list: &OriginItems) -> Vec<u8> {
    let mut out = (list.len() as u32).to_le_bytes().to_vec();
    for (origin, items) in list {
        put_str(&mut out, origin);
        out.extend((items.len() as u32).to_le_bytes());
        for (k, v) in items {
            put_str(&mut out, k);
            put_str(&mut out, v);
        }
    }
    out
}

fn encode_perms(list: &[(String, String, Permission)]) -> Vec<u8> {
    let mut out = (list.len() as u32).to_le_bytes().to_vec();
    for (origin, name, v) in list {
        put_str(&mut out, origin);
        put_str(&mut out, name);
        out.push(match v {
            Permission::Granted => 1,
            Permission::Denied => 2,
        });
    }
    out
}

fn encode_sw(list: &[crate::sw_hub::SavedReg]) -> Vec<u8> {
    let mut out = (list.len() as u32).to_le_bytes().to_vec();
    for r in list {
        put_str(&mut out, &r.scope);
        put_str(&mut out, &r.script);
        out.extend([r.uvc, u8::from(r.module)]);
        put_str(&mut out, &r.text);
    }
    out
}

pub(crate) fn put_pairs(out: &mut Vec<u8>, list: &[(String, String)]) {
    out.extend((list.len() as u32).to_le_bytes());
    for (k, v) in list {
        put_str(out, k);
        put_str(out, v);
    }
}

pub(crate) struct Reader<'b>(pub(crate) &'b [u8]);

impl Reader<'_> {
    pub(crate) fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub(crate) fn str(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }

    pub(crate) fn pairs(&mut self) -> Option<Vec<(String, String)>> {
        let n = self.u32()?;
        let mut out = Vec::with_capacity(n.min(256) as usize);
        for _ in 0..n {
            out.push((self.str()?, self.str()?));
        }
        Some(out)
    }
}

fn decode_cookies(b: &[u8]) -> Option<Vec<Cookie>> {
    let mut r = Reader(b);
    let n = r.u32()?;
    let mut out = Vec::with_capacity(n.min(4096) as usize);
    for _ in 0..n {
        let (name, value, domain, path) = (r.str()?, r.str()?, r.str()?, r.str()?);
        let f = r.take(2)?;
        let mut c = Cookie::new(&name, &value, &domain, f[0] & 1 != 0, &path);
        (c.secure, c.http_only) = (f[0] & 2 != 0, f[0] & 4 != 0);
        c.same_site = match f[1] {
            0 => SameSite::Unset,
            1 => SameSite::None,
            2 => SameSite::Lax,
            3 => SameSite::Strict,
            _ => return None,
        };
        let e = f64::from_le_bytes(r.take(8)?.try_into().ok()?);
        c.expires = (!e.is_nan()).then_some(e);
        out.push(c);
    }
    r.0.is_empty().then_some(out)
}

fn decode_local(b: &[u8]) -> Option<OriginItems> {
    let mut r = Reader(b);
    let n = r.u32()?;
    let mut out = Vec::with_capacity(n.min(1024) as usize);
    for _ in 0..n {
        let origin = r.str()?;
        let m = r.u32()?;
        let mut items = Vec::with_capacity(m.min(1024) as usize);
        for _ in 0..m {
            items.push((r.str()?, r.str()?));
        }
        out.push((origin, items));
    }
    r.0.is_empty().then_some(out)
}

fn decode_perms(b: &[u8]) -> Option<Vec<(String, String, Permission)>> {
    let mut r = Reader(b);
    let n = r.u32()?;
    let mut out = Vec::with_capacity(n.min(1024) as usize);
    for _ in 0..n {
        let (origin, name) = (r.str()?, r.str()?);
        let v = match r.take(1)?[0] {
            1 => Permission::Granted,
            2 => Permission::Denied,
            _ => return None,
        };
        out.push((origin, name, v));
    }
    r.0.is_empty().then_some(out)
}

fn decode_sw(b: &[u8]) -> Option<Vec<crate::sw_hub::SavedReg>> {
    let mut r = Reader(b);
    let n = r.u32()?;
    let mut out = Vec::with_capacity(n.min(1024) as usize);
    for _ in 0..n {
        let (scope, script) = (r.str()?, r.str()?);
        let f = r.take(2)?;
        let (uvc, module) = (f[0], f[1]);
        if uvc > 2 || module > 1 {
            return None;
        }
        out.push(crate::sw_hub::SavedReg { scope, script, uvc, module: module == 1, text: r.str()? });
    }
    r.0.is_empty().then_some(out)
}

fn decode_caches(b: &[u8]) -> Option<Vec<crate::cache_store::SavedCache>> {
    let mut r = Reader(b);
    let n = r.u32()?;
    let mut out = Vec::with_capacity(n.min(1024) as usize);
    for _ in 0..n {
        let (origin, name) = (r.str()?, r.str()?);
        let m = r.u32()?;
        let mut entries = Vec::with_capacity(m.min(1024) as usize);
        for _ in 0..m {
            let (url, vary) = (r.str()?, r.pairs()?);
            let status = u16::from_le_bytes(r.take(2)?.try_into().ok()?);
            let (status_text, headers) = (r.str()?, r.pairs()?);
            let len = r.u32()? as usize;
            let body = r.take(len)?.into();
            entries.push(crate::cache_store::CacheEntry { url, vary, status, status_text, headers, body, resp_url: r.str()? });
        }
        out.push((origin, name, entries));
    }
    r.0.is_empty().then_some(out)
}
