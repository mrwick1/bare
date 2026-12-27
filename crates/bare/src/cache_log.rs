//! The Cache API log of a profile (`cache_store.rs` keeps the caches in memory; this file keeps them on disk). One log file for each
//! origin, read when a page of that origin first uses the Cache API. A body stays in the file: the entry keeps its place, and a
//! `match` reads it.
//!
//! ```text
//! <profile>/caches/<FNV-1a 64 of the origin, hex>.log
//! file    = 8 bytes magic, str origin, frame*
//! frame   = u32 meta length, u64 body length, u32 CRC-32 of (both lengths, meta), meta, bodies
//! meta    = op*
//! op      = 1 make cache: str name
//!         | 2 delete cache: str name
//!         | 3 put: str cache, u64 id, u32 n, u64 id* (the entries it replaces), entry, u32 body length, u32 CRC-32 of the body
//!         | 4 delete entries: str cache, u32 n, u64 id*
//! entry   = str URL, pairs vary, u16 status, str status text, pairs headers, str response URL
//! bodies  = the bodies of the put ops of the frame, in order
//! ```
//!
//! Numbers are little endian. An origin is a name in the file, never a file name. A put gets a new id; the ops tell which ids go.
//!
//! A flush writes the pending ops of an origin as one frame at the end of its file, then `fsync`. A crash leaves the file with all the
//! frames of the finished flushes and a part of the last frame. The replay at the first use of the origin reads the head and the
//! meta data of each frame and skips the bodies: it stops at a frame that does not end inside the file, or that has a wrong CRC and
//! ends at the end of the file, or that has a head of zeros, or (the last frame only) has a body with a wrong CRC. Such a frame is dropped; the file is cut when
//! the origin writes next, not before. A frame with a wrong CRC in the middle of the file is damage: the origin works in memory only,
//! the file stays as it is, and a message names it. A body with a wrong CRC at a `match` is a miss for that entry.
//!
//! Compaction: when the file has more than twice the live bytes (and at least `FLOOR`), the live entries go to a temporary file,
//! `fsync`, a rename over the log, `fsync` of the directory. A flush does it when the live bytes are at most `BUDGET`, so that the
//! page thread copies a few MiB at most. A larger origin is compacted at the last flush of the profile.
//!
//! Upgrade: `caches.bin` of an older profile is split into one log for each origin, when a page first uses the Cache API. An origin
//! that has a log keeps it. The old file goes after the logs and the directory are on disk, so a crash in between repeats the step.
//! The files hold live data: mode 0600 in a 0700 directory, and no message holds a value.

use crate::cache_store::CacheEntry;
use crate::profile::{Reader, put_pairs, put_str};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::browser_idb::log::read_at;

const MAGIC: &[u8; 8] = b"barecl01";
/// The smallest log that becomes a compaction.
const FLOOR: u64 = 1 << 20;
/// The most live bytes that a flush copies in a compaction.
const BUDGET: u64 = 4 << 20;
/// The bodies of one frame of a compaction grow to about this size.
const CHUNK: usize = 1 << 20;
const HEAD: u64 = 16;

const MAKE: u8 = 1;
const DROP: u8 = 2;
const PUT: u8 = 3;
const DEL: u8 = 4;

/// The place of a body in the file.
#[derive(Clone, Copy)]
pub(crate) struct Loc {
    off: u64,
    len: u32,
    crc: u32,
}

/// An entry of a cache. When `loc` is set, the body is in the file and `e.body` is empty.
pub(crate) struct Slot {
    pub id: u64,
    pub e: CacheEntry,
    pub loc: Option<Loc>,
}

pub(crate) type List = Vec<(String, Vec<Slot>)>;

impl Slot {
    /// A copy of the entry. `bodies` false: with an empty body. `None`: the body is in a file and cannot be read.
    pub(crate) fn entry(&self, log: Option<&Log>, bodies: bool) -> Option<CacheEntry> {
        let mut e = self.e.clone();
        match self.loc {
            Some(l) if bodies => e.body = log?.body(l)?,
            _ if !bodies => e.body = Arc::from([]),
            _ => {}
        }
        Some(e)
    }
}

/// The log of one origin.
pub(crate) struct Log {
    path: PathBuf,
    origin: String,
    file: Option<File>,
    /// The bytes of the good frames. The file can be longer (a cut frame).
    len: u64,
    /// The file has bytes after `len`.
    tail: bool,
    /// The ops and the bodies that are not in the file yet.
    meta: Vec<u8>,
    bodies: Vec<(u64, Arc<[u8]>, u32)>,
    /// The file length at which the live bytes are measured again.
    check: u64,
}

fn crc(b: &[u8]) -> u32 {
    crc32fast::hash(b)
}

fn damaged(path: &Path) -> String {
    format!("{}: the Cache API file is damaged; delete it to start this origin empty; this origin is in memory", path.display())
}

/// A test can see and fail each file operation of this module (`cache_log_crash_tests.rs`). The product code has no hook.
#[cfg(test)]
pub(crate) mod hook {
    use std::{cell::RefCell, io, path::Path};
    pub(crate) type Hook = Box<dyn FnMut(&str, &Path) -> io::Result<()>>;
    thread_local!(static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) });
    pub(crate) fn set(h: Option<Hook>) {
        HOOK.with(|c| *c.borrow_mut() = h);
    }
    pub(crate) fn hit(op: &str, p: &Path) -> io::Result<()> {
        HOOK.with(|c| c.borrow_mut().as_mut().map_or(Ok(()), |f| f(op, p)))
    }
}
#[cfg(test)]
use hook::hit;
#[cfg(not(test))]
fn hit(_: &str, _: &Path) -> io::Result<()> {
    Ok(())
}

fn sync_dir(p: &Path) -> io::Result<()> {
    hit("sync_dir", p)?;
    #[cfg(unix)]
    File::open(p)?.sync_all()?;
    let _ = p;
    Ok(())
}

/// The header of a frame: the lengths, the CRC of the lengths and the meta data, then the meta data.
fn frame_head(meta: &[u8], body_len: u64) -> Vec<u8> {
    let mut h = Vec::with_capacity(HEAD as usize + meta.len());
    h.extend((meta.len() as u32).to_le_bytes());
    h.extend(body_len.to_le_bytes());
    let mut c = crc32fast::Hasher::new();
    c.update(&h);
    c.update(meta);
    h.extend(c.finalize().to_le_bytes());
    h.extend_from_slice(meta);
    h
}

fn file_head(origin: &str) -> Vec<u8> {
    let mut h = MAGIC.to_vec();
    put_str(&mut h, origin);
    h
}

fn put_op(m: &mut Vec<u8>, cache: &str, id: u64, removed: &[u64], e: &CacheEntry, len: u32, body_crc: u32) {
    m.push(PUT);
    put_str(m, cache);
    m.extend(id.to_le_bytes());
    m.extend((removed.len() as u32).to_le_bytes());
    removed.iter().for_each(|i| m.extend(i.to_le_bytes()));
    put_str(m, &e.url);
    put_pairs(m, &e.vary);
    m.extend(e.status.to_le_bytes());
    put_str(m, &e.status_text);
    put_pairs(m, &e.headers);
    put_str(m, &e.resp_url);
    m.extend(len.to_le_bytes());
    m.extend(body_crc.to_le_bytes());
}

fn ids(m: &mut Vec<u8>, list: &[u64]) {
    m.extend((list.len() as u32).to_le_bytes());
    list.iter().for_each(|i| m.extend(i.to_le_bytes()));
}

impl Log {
    fn new(path: PathBuf, origin: &str) -> Log {
        Log { path, origin: origin.into(), file: None, len: 0, tail: false, meta: Vec::new(), bodies: Vec::new(), check: 0 }
    }

    pub(crate) fn make(&mut self, name: &str) {
        self.meta.push(MAKE);
        put_str(&mut self.meta, name);
    }

    pub(crate) fn drop_cache(&mut self, name: &str) {
        self.meta.push(DROP);
        put_str(&mut self.meta, name);
    }

    pub(crate) fn put(&mut self, cache: &str, id: u64, removed: &[u64], e: &CacheEntry) {
        let c = crc(&e.body);
        put_op(&mut self.meta, cache, id, removed, e, e.body.len() as u32, c);
        self.bodies.push((id, e.body.clone(), c));
    }

    pub(crate) fn del(&mut self, cache: &str, list: &[u64]) {
        self.meta.push(DEL);
        put_str(&mut self.meta, cache);
        ids(&mut self.meta, list);
    }

    /// The body at `loc`. A body that cannot be read, or has a wrong CRC, is `None` and a message names the file.
    pub(crate) fn body(&self, loc: Loc) -> Option<Arc<[u8]>> {
        let mut b = vec![0; loc.len as usize];
        match self.file.as_ref().map(|f| read_at(f, loc.off, &mut b)) {
            Some(Ok(())) if crc(&b) == loc.crc => Some(b.into()),
            Some(Err(e)) => {
                eprintln!("bare: {}: cannot read a cached body ({})", self.path.display(), e.kind());
                None
            }
            _ => {
                eprintln!("bare: {}: a cached body is damaged; that entry is skipped", self.path.display());
                None
            }
        }
    }

    /// Write the pending ops as one frame, `fsync`, and give the slots their places. Then compact when the rule says so (`last`: the
    /// profile ends, so a large origin is compacted too).
    pub(crate) fn flush(&mut self, list: &mut List, last: bool) -> Result<(), String> {
        self.append(list).map_err(|e| format!("{}: cannot write ({})", self.path.display(), e.kind()))?;
        if (last || self.len > self.check) && self.len > FLOOR {
            let live = live(list);
            self.check = 2 * live.max(FLOOR);
            if self.len > self.check {
                if live <= BUDGET || last {
                    if let Err(e) = self.compact(list) {
                        eprintln!("bare: {}: cannot compact the Cache API file ({}); the data is as it was", self.path.display(), e.kind());
                        self.check = 2 * self.len;
                    }
                } else {
                    self.check = self.len + live;
                }
            }
        }
        Ok(())
    }

    fn append(&mut self, list: &mut List) -> io::Result<()> {
        if self.meta.is_empty() {
            return Ok(());
        }
        let fresh = self.file.is_none();
        if fresh {
            let dir = self.path.parent().expect("a directory");
            hit("create", &self.path)?;
            bare_os::fs::create_private_dir(dir)?;
            self.file = Some(bare_os::fs::open_private(&self.path)?);
        }
        let f = self.file.as_mut().expect("open");
        let mut head = if self.len == 0 { file_head(&self.origin) } else { Vec::new() };
        let body_len: u64 = self.bodies.iter().map(|b| b.1.len() as u64).sum();
        let mut off = self.len + head.len() as u64 + HEAD + self.meta.len() as u64;
        head.extend(frame_head(&self.meta, body_len));
        let done = (|| {
            if self.tail || fresh {
                hit("set_len", &self.path)?;
                f.set_len(self.len)?;
            }
            f.seek(SeekFrom::Start(self.len))?;
            hit("write", &self.path)?;
            f.write_all(&head)?;
            for (_, b, _) in &self.bodies {
                hit("write", &self.path)?;
                f.write_all(b)?;
            }
            hit("sync_data", &self.path)?;
            f.sync_data()
        })();
        if let Err(e) = done {
            let _ = f.set_len(self.len);
            if fresh {
                // The next try is the first write again: it syncs the directory too.
                self.file = None;
            }
            return Err(e);
        }
        if fresh {
            let dir = self.path.parent().expect("a directory");
            if let Err(e) = sync_dir(dir).and_then(|_| sync_dir(dir.parent().unwrap_or(dir))) {
                // The name of the file is not safe yet: the next try is the first write again.
                let _ = self.file.as_ref().map(|f| f.set_len(self.len));
                self.file = None;
                return Err(e);
            }
        }
        self.len += head.len() as u64 + body_len;
        self.tail = false;
        let mut at = HashMap::new();
        for (id, b, c) in self.bodies.drain(..) {
            at.insert(id, Loc { off, len: b.len() as u32, crc: c });
            off += b.len() as u64;
        }
        self.meta.clear();
        self.meta.shrink_to(64 << 10);
        for s in list.iter_mut().flat_map(|c| c.1.iter_mut()).filter(|s| s.loc.is_none()) {
            if let Some(&l) = at.get(&s.id) {
                (s.loc, s.e.body) = (Some(l), Arc::from([]));
            }
        }
        Ok(())
    }

    /// Copy the live entries to a temporary file, `fsync`, and rename it over the log.
    fn compact(&mut self, list: &mut List) -> io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        let (locs, len, new) = write_snapshot(&tmp, &self.origin, list, self.file.as_ref())?;
        hit("rename", &self.path)?;
        std::fs::rename(&tmp, &self.path)?;
        // From here the path names the new file: use it before a step that can fail.
        (self.file, self.len, self.tail) = (Some(new), len, false);
        self.check = 2 * len.max(FLOOR);
        let slots = list.iter_mut().flat_map(|c| c.1.iter_mut());
        for (s, l) in slots.zip(locs) {
            (s.loc, s.e.body) = (Some(l), Arc::from([]));
        }
        sync_dir(self.path.parent().expect("a directory"))
    }
}

/// About the bytes of the entries.
fn live(list: &List) -> u64 {
    list.iter().flat_map(|c| &c.1).map(|s| 256 + s.loc.map_or(s.e.body.len(), |l| l.len as usize) as u64).sum()
}

/// Write the caches of `list` to `tmp` (`fsync` too), and open it. Gives the place of each body, in the order of the slots, and the
/// length. A body that is in a file is read from `old`.
fn write_snapshot(tmp: &Path, origin: &str, list: &List, old: Option<&File>) -> io::Result<(Vec<Loc>, u64, File)> {
    bare_os::fs::create_private_dir(tmp.parent().expect("a directory"))?;
    let _ = std::fs::remove_file(tmp);
    hit("create_tmp", tmp)?;
    let mut out = io::BufWriter::new(bare_os::fs::create_private(tmp)?);
    let head = file_head(origin);
    out.write_all(&head)?;
    let mut len = head.len() as u64;
    let mut meta = Vec::new();
    for (name, _) in list {
        meta.push(MAKE);
        put_str(&mut meta, name);
    }
    let (mut held, mut locs): (Vec<Arc<[u8]>>, Vec<Loc>) = (Vec::new(), Vec::new());
    let mut size = 0;
    let slots: Vec<(&str, &Slot)> = list.iter().flat_map(|c| c.1.iter().map(move |s| (c.0.as_str(), s))).collect();
    for (i, (name, s)) in slots.iter().enumerate() {
        let body: Arc<[u8]> = match s.loc {
            Some(l) => {
                let mut b = vec![0; l.len as usize];
                read_at(old.ok_or(io::ErrorKind::NotFound)?, l.off, &mut b)?;
                if crc(&b) != l.crc {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                b.into()
            }
            None => s.e.body.clone(),
        };
        put_op(&mut meta, name, s.id, &[], &s.e, body.len() as u32, crc(&body));
        size += body.len();
        held.push(body);
        if size >= CHUNK || i + 1 == slots.len() {
            let body_len = held.iter().map(|b| b.len() as u64).sum();
            let head = frame_head(&meta, body_len);
            let mut off = len + head.len() as u64;
            out.write_all(&head)?;
            for b in held.drain(..) {
                out.write_all(&b)?;
                locs.push(Loc { off, len: b.len() as u32, crc: crc(&b) });
                off += b.len() as u64;
            }
            len = off;
            meta.clear();
            size = 0;
        }
    }
    if !meta.is_empty() {
        let head = frame_head(&meta, 0);
        out.write_all(&head)?;
        len += head.len() as u64;
    }
    let f = out.into_inner().map_err(|e| e.into_error())?;
    hit("sync_all", tmp)?;
    f.sync_all()?;
    drop(f);
    Ok((locs, len, std::fs::OpenOptions::new().read(true).write(true).open(tmp)?))
}

/// The file name of `origin`.
fn path_of(dir: &Path, origin: &str) -> PathBuf {
    dir.join(crate::browser_idb::log::file_name(origin))
}

/// What a frame says.
enum Op {
    Make(String),
    Drop(String),
    Put { cache: String, id: u64, removed: Vec<u64>, e: CacheEntry, len: u32, crc: u32 },
    Del(String, Vec<u64>),
}

fn u64s(r: &mut Reader) -> Option<Vec<u64>> {
    let n = r.u32()?;
    (0..n).map(|_| Some(u64::from_le_bytes(r.take(8)?.try_into().ok()?))).collect()
}

fn parse(meta: &[u8]) -> Option<Vec<Op>> {
    let mut r = Reader(meta);
    let mut out = Vec::new();
    while !r.0.is_empty() {
        let op = r.take(1)?[0];
        let cache = r.str()?;
        out.push(match op {
            MAKE => Op::Make(cache),
            DROP => Op::Drop(cache),
            PUT => {
                let id = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
                let removed = u64s(&mut r)?;
                let (url, vary) = (r.str()?, r.pairs()?);
                let status = u16::from_le_bytes(r.take(2)?.try_into().ok()?);
                let (status_text, headers, resp_url) = (r.str()?, r.pairs()?, r.str()?);
                let (len, crc) = (r.u32()?, r.u32()?);
                Op::Put { cache, id, removed, e: CacheEntry { url, vary, status, status_text, headers, body: Arc::from([]), resp_url }, len, crc }
            }
            DEL => Op::Del(cache, u64s(&mut r)?),
            _ => return None,
        });
    }
    Some(out)
}

/// What `open` finds in a file.
enum Head {
    Good(String, u64),
    /// A file that ends inside its head: the first write did not finish.
    Torn,
}

/// True when the bytes of `f` from `from` to `to` are all zeros.
fn zeros_from(f: &File, from: u64, to: u64) -> bool {
    let mut b = vec![0; 64 << 10];
    let mut at = from;
    while at < to {
        let n = (to - at).min(b.len() as u64) as usize;
        if read_at(f, at, &mut b[..n]).is_err() || b[..n].iter().any(|&x| x != 0) {
            return false;
        }
        at += n as u64;
    }
    true
}

/// A first write that a power cut left as the right head up to some byte and then zeros to the end of the file.
fn zeroed_head(f: &File, flen: u64, expect: Option<&str>) -> bool {
    let want = expect.map_or_else(|| MAGIC.to_vec(), file_head);
    let n = flen.min(want.len() as u64) as usize;
    let mut b = vec![0; n];
    if read_at(f, 0, &mut b).is_err() {
        return false;
    }
    let k = b.iter().zip(&want).position(|(a, w)| a != w).unwrap_or(n);
    k < want.len() && zeros_from(f, k as u64, flen)
}

fn head_of(f: &File, flen: u64, expect: Option<&str>) -> Result<Head, ()> {
    let n = flen.min(12) as usize;
    let mut b = [0; 12];
    read_at(f, 0, &mut b[..n]).map_err(drop)?;
    if !MAGIC.starts_with(&b[..n.min(8)]) {
        return if zeroed_head(f, flen, expect) { Ok(Head::Torn) } else { Err(()) };
    }
    if n < 12 {
        return Ok(Head::Torn);
    }
    let m = u32::from_le_bytes(b[8..].try_into().expect("4 bytes")) as u64;
    if 12 + m > flen {
        return Ok(Head::Torn);
    }
    let mut o = vec![0; m as usize];
    read_at(f, 12, &mut o).map_err(drop)?;
    match String::from_utf8(o) {
        Ok(o) if expect.is_none_or(|x| x == o) => Ok(Head::Good(o, 12 + m)),
        _ if zeroed_head(f, flen, expect) => Ok(Head::Torn),
        Ok(o) => Ok(Head::Good(o, 12 + m)),
        Err(_) => Err(()),
    }
}

/// Read the log at `path`: its origin, its caches and the log to write on. `expect`: the origin that the head must name. A file that
/// is not there is an empty log. `Err`: the message of a file that cannot be used.
fn read_log(path: &Path, expect: Option<&str>) -> Result<(String, List, u64, Log), String> {
    let none = |o: &str| Log::new(path.to_path_buf(), o);
    let f = match std::fs::OpenOptions::new().read(true).write(true).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let o = expect.unwrap_or("");
            return Ok((o.into(), Vec::new(), 0, none(o)));
        }
        Err(e) => return Err(format!("{}: cannot read the Cache API file ({}); this origin is in memory", path.display(), e.kind())),
    };
    let flen = f.metadata().map_err(|e| format!("{}: cannot read the Cache API file ({}); this origin is in memory", path.display(), e.kind()))?.len();
    let bad = || damaged(path);
    let (origin, mut at) = match head_of(&f, flen, expect) {
        Ok(Head::Good(o, at)) if expect.is_none_or(|x| x == o) => (o, at),
        Ok(Head::Torn) => {
            let mut log = none(expect.unwrap_or(""));
            (log.file, log.tail) = (Some(f), flen > 0);
            return Ok((log.origin.clone(), Vec::new(), 0, log));
        }
        _ => return Err(format!("{}: not the Cache API file of this origin; this origin is in memory", path.display())),
    };
    let (mut list, mut next): (List, u64) = (Vec::new(), 0);
    while at < flen {
        let mut h = [0; HEAD as usize];
        // A head of zeros is no frame (a frame has meta data): a power cut can leave them where the last frame was to go.
        if at + HEAD > flen || read_at(&f, at, &mut h).is_err() || h == [0; HEAD as usize] {
            break;
        }
        let (ml, bl, want) = (u32::from_le_bytes(h[..4].try_into().expect("4")) as u64, u64::from_le_bytes(h[4..12].try_into().expect("8")), u32::from_le_bytes(h[12..].try_into().expect("4")));
        let Some(end) = (at + HEAD).checked_add(ml).and_then(|x| x.checked_add(bl)).filter(|&e| e <= flen) else { break };
        let mut meta = vec![0; ml as usize];
        read_at(&f, at + HEAD, &mut meta).map_err(|_| bad())?;
        let mut c = crc32fast::Hasher::new();
        c.update(&h[..12]);
        c.update(&meta);
        if c.finalize() != want {
            // The last frame, or a frame cut inside its head with zeros after it: the write did not finish.
            if end == flen || zeros_from(&f, end, flen) {
                break;
            }
            return Err(bad());
        }
        let ops = parse(&meta).ok_or_else(bad)?;
        let mut off = at + HEAD + ml;
        let mut places = Vec::new();
        for op in &ops {
            if let Op::Put { len, crc, .. } = op {
                places.push(Loc { off, len: *len, crc: *crc });
                off += u64::from(*len);
            }
        }
        if off != end {
            return Err(bad());
        }
        if end == flen {
            // The last frame: its bodies were the last bytes to be written, so they are checked.
            let mut whole = true;
            for l in &places {
                let mut b = vec![0; l.len as usize];
                whole &= read_at(&f, l.off, &mut b).is_ok() && crc(&b) == l.crc;
            }
            if !whole {
                break;
            }
        }
        let mut places = places.into_iter();
        for op in ops {
            match op {
                Op::Make(n) => {
                    if !list.iter().any(|c| c.0 == n) {
                        list.push((n, Vec::new()));
                    }
                }
                Op::Drop(n) => list.retain(|c| c.0 != n),
                Op::Put { cache, id, removed, e, .. } => {
                    let c = list.iter_mut().find(|c| c.0 == cache).ok_or_else(bad)?;
                    if !removed.is_empty() {
                        c.1.retain(|s| !removed.contains(&s.id));
                    }
                    next = next.max(id + 1);
                    c.1.push(Slot { id, e, loc: places.next() });
                }
                Op::Del(cache, gone) => list.iter_mut().find(|c| c.0 == cache).ok_or_else(bad)?.1.retain(|s| !gone.contains(&s.id)),
            }
        }
        at = end;
    }
    let mut log = none(&origin);
    (log.file, log.len, log.tail) = (Some(f), at, at < flen);
    Ok((origin, list, next, log))
}

/// The caches of `origin` in the directory `dir`, and the id for the next put. A file that cannot be used gives `Err`.
pub(crate) fn open(dir: &Path, origin: &str) -> Result<(List, u64, Log), String> {
    read_log(&path_of(dir, origin), Some(origin)).map(|(_, list, next, log)| (list, next, log))
}

/// The origins that have a log in `dir`.
pub(crate) fn origins(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "log"));
    files.filter_map(|e| File::open(e.path()).ok().and_then(|f| match head_of(&f, f.metadata().ok()?.len(), None) {
        Ok(Head::Good(o, _)) => Some(o),
        _ => None,
    })).collect()
}

/// Take over `caches.bin` of the profile in `profile`: one log for each origin that has none. A damaged old file is an error that
/// names it. No old file: nothing.
pub(crate) fn migrate(profile: &Path) -> Result<(), String> {
    let legacy = profile.join("caches.bin");
    let Some(caches) = crate::profile::read_legacy(profile)? else { return Ok(()) };
    let dir = profile.join("caches");
    let mut by_origin: Vec<(String, List)> = Vec::new();
    for (origin, name, entries) in caches {
        let at = by_origin.iter().position(|o| o.0 == origin).unwrap_or_else(|| {
            by_origin.push((origin, Vec::new()));
            by_origin.len() - 1
        });
        let slots = entries.into_iter().map(|e| Slot { id: 0, e, loc: None }).collect();
        by_origin[at].1.push((name, slots));
    }
    (|| {
        bare_os::fs::create_private_dir(&dir)?;
        for (origin, mut list) in by_origin {
            let path = path_of(&dir, &origin);
            if path.exists() {
                continue;
            }
            // A log needs the ids unique in the origin.
            let mut id = 0;
            list.iter_mut().flat_map(|c| c.1.iter_mut()).for_each(|s| (s.id, id) = (id, id + 1));
            let tmp = path.with_extension("tmp");
            write_snapshot(&tmp, &origin, &list, None)?;
            hit("rename", &path)?;
            std::fs::rename(&tmp, &path)?;
        }
        sync_dir(&dir)?;
        sync_dir(profile)?;
        hit("remove", &legacy)?;
        std::fs::remove_file(&legacy)?;
        sync_dir(profile)
    })()
    .map_err(|e: io::Error| format!("{}: cannot take over the Cache API file ({}); the caches are in memory", legacy.display(), e.kind()))
}
