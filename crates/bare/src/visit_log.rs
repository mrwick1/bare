//! The history of visits (`design-profile-daily.md`, part 2): an append-only log in the profile, and an index in memory that the
//! address bar searches.
//!
//! ```text
//! <profile>/history.log   record*
//! record = u32 length, payload, u32 CRC-32 of the payload
//! payload = u8 1 (visit), u64 time, str URL, str title
//!         | u8 2 (title), str URL, str title
//!         | u8 3 (entry), u64 time, u32 visits, str URL, str title    (written by a compaction)
//! str    = u32 length, UTF-8 bytes
//! ```
//!
//! Numbers are little endian; a time is in seconds since 1970. A visit appends one record (no `fsync`: a crash can lose the last
//! visits, never the older ones). A record with a bad length or CRC ends the read: it is the torn tail of a crash. The log is then
//! written again from the index, and so is a log with more than twice as many records as entries (a compaction).
//!
//! The search is a scan of the entries: each word of the text must be in the URL or the title, without case. The rank is the visit
//! count divided by the age in weeks, plus one. 10,000 entries take about 1.5 MiB and a scan of about 2 ms.

use crate::profile::Profile;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

const FILE: &str = "history.log";
const VISIT: u8 = 1;
const TITLE: u8 = 2;
const ENTRY: u8 = 3;

/// One page in the history.
#[derive(Debug, Clone)]
pub struct Entry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    /// The time of the last visit, in seconds since 1970.
    pub last: u64,
    /// The URL and the title in lower case, for the search.
    hay: String,
}

impl Entry {
    fn set_title(&mut self, title: &str) {
        self.title = title.to_string();
        self.hay = format!("{} {}", self.url, title).to_lowercase();
    }
}

#[derive(Default)]
pub struct History {
    /// The log; `None` for a window with no profile.
    file: Option<PathBuf>,
    entries: Vec<Entry>,
    at: HashMap<String, usize>,
}

/// The seconds since 1970 now.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn kept(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn record(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend((payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    out.extend(crc32fast::hash(payload).to_le_bytes());
    out
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn str(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
}

impl History {
    /// A history that is not kept on disk.
    pub fn in_memory() -> History {
        History::default()
    }

    /// The history of `profile`. A torn tail or a log with many repeats is written again.
    pub fn open(profile: &Profile) -> History {
        let path = profile.dir().join(FILE);
        let mut h = History { file: Some(path.clone()), ..History::default() };
        let b = std::fs::read(&path).unwrap_or_default();
        let (records, clean) = h.read(&b);
        if !clean || records > 2 * h.entries.len() + 64 {
            h.rewrite();
        }
        h
    }

    /// Apply the records of `b`. Gives the count of good records, and whether the log ended clean.
    fn read(&mut self, b: &[u8]) -> (usize, bool) {
        let mut r = Reader(b);
        let mut n = 0;
        while !r.0.is_empty() {
            let Some(payload) = r.u32().and_then(|len| r.take(len as usize)).map(<[u8]>::to_vec) else { return (n, false) };
            if r.u32() != Some(crc32fast::hash(&payload)) || self.apply(&payload).is_none() {
                return (n, false);
            }
            n += 1;
        }
        (n, true)
    }

    fn apply(&mut self, payload: &[u8]) -> Option<()> {
        let mut r = Reader(payload);
        let kind = r.take(1)?[0];
        match kind {
            VISIT => {
                let t = r.u64()?;
                let (url, title) = (r.str()?, r.str()?);
                self.add(&url, &title, t, 1);
            }
            TITLE => {
                let (url, title) = (r.str()?, r.str()?);
                self.set_title(&url, &title);
            }
            ENTRY => {
                let (t, visits) = (r.u64()?, r.u32()?);
                let (url, title) = (r.str()?, r.str()?);
                self.add(&url, &title, t, visits);
            }
            _ => return None,
        }
        r.0.is_empty().then_some(())
    }

    fn add(&mut self, url: &str, title: &str, t: u64, visits: u32) {
        match self.at.get(url) {
            Some(&i) => {
                let e = &mut self.entries[i];
                e.visits += visits;
                e.last = e.last.max(t);
                if !title.is_empty() && title != e.title {
                    e.set_title(title);
                }
            }
            None => {
                let mut e = Entry { url: url.to_string(), title: String::new(), visits, last: t, hay: String::new() };
                e.set_title(title);
                self.at.insert(url.to_string(), self.entries.len());
                self.entries.push(e);
            }
        }
    }

    fn set_title(&mut self, url: &str, title: &str) -> bool {
        match self.at.get(url) {
            Some(&i) if self.entries[i].title != title => {
                self.entries[i].set_title(title);
                true
            }
            _ => false,
        }
    }

    /// Append `payload` to the log. A failed write is quiet: the history in memory stays right for this run.
    fn append(&self, payload: &[u8]) {
        let Some(path) = &self.file else { return };
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| f.write_all(&record(payload)));
    }

    /// Write the log again: one entry record per page, to a temporary file, then a rename.
    fn rewrite(&self) {
        let Some(path) = &self.file else { return };
        let mut out = Vec::new();
        for e in &self.entries {
            let mut p = vec![ENTRY];
            p.extend(e.last.to_le_bytes());
            p.extend(e.visits.to_le_bytes());
            put_str(&mut p, &e.url);
            put_str(&mut p, &e.title);
            out.extend(record(&p));
        }
        let tmp = path.with_extension("log.tmp");
        let done = bare_os::fs::create_private(&tmp).and_then(|mut f| f.write_all(&out).and_then(|_| f.sync_all())).and_then(|_| std::fs::rename(&tmp, path));
        if let Err(e) = done {
            eprintln!("bare: {}: cannot write ({})", path.display(), e.kind());
        }
    }

    /// A tab showed a document at `url` at time `t`. Only `http` and `https` pages are kept.
    pub fn visit(&mut self, url: &str, title: &str, t: u64) {
        if !kept(url) {
            return;
        }
        self.add(url, title, t, 1);
        let mut p = vec![VISIT];
        p.extend(t.to_le_bytes());
        put_str(&mut p, url);
        put_str(&mut p, title);
        self.append(&p);
    }

    /// The page at `url` has a new title.
    pub fn retitle(&mut self, url: &str, title: &str) {
        if kept(url) && self.set_title(url, title) {
            let mut p = vec![TITLE];
            put_str(&mut p, url);
            put_str(&mut p, title);
            self.append(&p);
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The best `n` pages whose URL or title holds each word of `text`. No word: nothing.
    pub fn search(&self, text: &str, n: usize) -> Vec<&Entry> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let newest = self.entries.iter().map(|e| e.last).max().unwrap_or(0);
        let rank = |e: &Entry| e.visits as f64 / (1.0 + newest.saturating_sub(e.last) as f64 / (7.0 * 86_400.0));
        let mut hits: Vec<(f64, &Entry)> = self.entries.iter().filter(|e| words.iter().all(|w| e.hay.contains(w.as_str()))).map(|e| (rank(e), e)).collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.last.cmp(&a.1.last)));
        hits.into_iter().take(n).map(|(_, e)| e).collect()
    }
}
