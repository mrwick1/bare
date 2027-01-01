//! `@font-face`: download and decode the font files of a loaded document, on the shared workers, as `images.rs` does for pictures.
//!
//! The face set (`bare_css::font_set::FontSet`) is built from the `@font-face` rules of the document. Nothing is downloaded until a caller
//! asks for a face with `Page::font_request`. Layout will ask for the faces that its text needs (build step 4: `Layout::font_requests`),
//! and a face that no text needs is never fetched. Until then no page downloads a font.
//!
//! One job loads one face. It tries the sources in order and stops at the first file that decodes and passes the check:
//! - `local()` takes the installed font with that name (`sysfonts.rs`), when the process uses the installed fonts. Else it is skipped.
//! - A `url()` with a `format()` or a `tech()` that we do not support is skipped with no download.
//! - A `data:` URL is decoded here. A `blob:` URL is read from the blob store when the job starts. Any other URL is downloaded with the
//!   client of the session (cache, TLS, limits). A `file:` document may read a `file:` URL under the file root, as for pictures.
//! - A font is fetched in CORS mode: a response from another origin needs `Access-Control-Allow-Origin` (the check of `fetch()`), else
//!   the source fails and the next one is tried.
//! - WOFF and WOFF 2 are decoded with `wuff`. TrueType and OpenType files are used as they are. A collection (`ttcf`) fails.
//! - The check: `ttf-parser` must open the file and find `cmap`, `hmtx` and outlines (`glyf` or `CFF`/`CFF2`).
//!
//! A broken or hostile file fails one face and never the page. The decode runs under `catch_unwind`, so a bug in a parser fails the face too.
//!
//! Limits: 16 MiB for a file on the wire and after the decode (a WOFF header says the decoded size, and a file that says more is not
//! decoded), 64 faces fetched for one document, and `BUDGET` of decoded bytes for the faces of one document. The numbers are first guesses
//! (design-web-fonts.md, decision 3). A face over a limit fails.
//!
//! The bytes of a face are one `Arc<[u8]>`. The state of the set holds it, and the layout and the painter will clone it. The set belongs to
//! the document: its bytes go when the document goes. Two documents do not share them: the client cache keeps the download only.
//!
//! A screenshot or a snapshot waits for the faces on their way, for at most `WAIT` after the first request (`Page::fonts_pending`).

use crate::page::{Page, Source};
use bare_css::font_face::{FontFace, Source as Src};
use bare_css::font_set::{FontSet, State};
use crate::fonts_link::Link;
use bare_layout::face_tables::FaceTables;
use bare_net::http::{Client, Request};
use bare_net::parallel::Task;
use bare_url::Url;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// The most bytes of one font file, as sent and as decoded.
pub const MAX_FILE: usize = 16 << 20;
/// The faces that one document may fetch.
pub const MAX_FETCHED: usize = 64;
/// Decoded bytes of all faces of one document.
pub const BUDGET: usize = 64 << 20;
/// Downloads at once for one document. The first picture of the page waits for its faces, and an HTTP/2 server sends them together.
const INFLIGHT: usize = 16;
/// A driver that takes a capture waits this long, after the first request, for the faces that are still on their way.
pub const WAIT: Duration = Duration::from_secs(3);
/// The first layout of a page waits this long for the faces of its text. A lazy picture is asked for after that layout, so the wait is short.
const FIRST_WAIT: Duration = Duration::from_millis(500);

/// A file on its way.
struct Job {
    /// The rule that it was started for, and the faces of the set that have this rule now. New rules can move the numbers.
    face: FontFace,
    slots: Vec<u16>,
    task: Task<Option<Loaded>>,
    at: Instant,
}

#[derive(Default)]
pub(crate) struct Fonts {
    /// The document that the loader is for (`Page::doc_id` + 1; 0 is none yet).
    doc: usize,
    /// The face set, the registry that layout reads, and the faces of scripts: shared with the `Dom` (`fonts_link.rs`).
    pub(crate) link: std::rc::Rc<Link>,
    /// The epoch of the link that the queue was made for, and the version of the set that the last frame was made for.
    epoch: u32,
    seen: u32,
    /// The faces that wait for a worker, and the files on their way.
    queue: VecDeque<(u16, Instant)>,
    jobs: Vec<Job>,
    used: Arc<AtomicUsize>,
    /// Faces that were asked for (they count against `MAX_FETCHED`), loaded, and failed.
    fetched: usize,
    pub(crate) done: usize,
    pub(crate) failed: usize,
    /// When the faces that are on their way were first asked for.
    since: Option<Instant>,
    /// The next first frame may wait for the faces of its text (`Page::fonts_first`), and the document was asked about them.
    pub(crate) hold: bool,
    first: bool,
    /// The page that `Page::look_ahead` looked at last, and whether it is done with this document.
    ahead: (Option<[u64; 8]>, bool),
}

/// What a finished job gives: the decoded file and the tables for its default instance. The tables are made on the worker, so the page
/// thread does no work for a face that is not used.
pub(crate) type Loaded = (State, Arc<FaceTables>);

impl Fonts {
    /// The face set now.
    pub(crate) fn set(&self) -> std::rc::Rc<FontSet> {
        self.link.registry.faces()
    }

    /// Change the state of a face.
    fn state(&mut self, face: u16, state: State) {
        self.link.registry.edit(|s| s.set_state(face, state));
    }

    pub(crate) fn pending(&self) -> bool {
        !self.queue.is_empty() || !self.jobs.is_empty()
    }

    /// Add the faces on their way to `out` (`Page::pending`). A face never holds the page (`Page::idle`).
    pub(crate) fn waiting(&self, out: &mut Vec<crate::page::Waiting>) {
        for j in &self.jobs {
            let url = j.face.sources.iter().find_map(|s| if let Src::Url { url, .. } = s { Some(url.to_string()) } else { None }).unwrap_or_default();
            out.push(crate::page::Waiting { kind: "font", method: "GET", url, age: j.at.elapsed(), holds: false, state: "" });
        }
    }

    /// Queue a face that is `Loading` now: it counts against `MAX_FETCHED`.
    fn enqueue(&mut self, face: u16) {
        if self.fetched >= MAX_FETCHED {
            self.state(face, State::Failed);
            self.failed += 1;
            return;
        }
        self.fetched += 1;
        let now = bare_net::vclock::instant();
        if !self.pending() {
            self.since = Some(now);
        }
        self.queue.push_back((face, now));
    }

    /// Queue the faces that a script or a layout of a script started.
    fn take_asked(&mut self) {
        if self.link.has_asked() {
            for face in self.link.take_asked() {
                self.enqueue(face);
            }
        }
    }
}

/// Where the bytes of one source come from, resolved on the page thread.
pub(crate) enum Cand {
    Url(String),
    Blob(Arc<[u8]>),
    Local(Box<str>),
}

/// Do we read a `url()` source with this `format()` and `tech()`? A source that says no is skipped with no download.
pub fn supported(format: Option<&str>, tech: Option<&str>) -> bool {
    format.is_none_or(|f| matches!(f, "woff2" | "woff" | "truetype" | "opentype" | "woff2-variations" | "woff-variations" | "truetype-variations" | "opentype-variations"))
        && tech.is_none_or(|t| t.split(',').all(|t| matches!(t, "variations" | "features-opentype")))
}

/// The decoded size that a WOFF or WOFF 2 header says (`totalSfntSize`, at byte 16 in both).
fn sfnt_size(raw: &[u8]) -> Option<usize> {
    raw.get(16..20).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Decode a font file to TrueType or OpenType bytes and check it. `None` when the file is not a font that we can use. It never panics.
pub fn decode(raw: &[u8]) -> Option<Arc<[u8]>> {
    if raw.len() > MAX_FILE {
        return None;
    }
    std::panic::catch_unwind(|| decode_inner(raw)).ok().flatten()
}

/// The inflater for the tables of a WOFF 1 file. `wuff` reserves the size that a table says (up to 4 GiB) before it reads a byte, so the
/// sizes are checked here: one table and all tables together stay under `MAX_FILE`, and a table that inflates to more than it says fails.
fn inflate_tables() -> impl FnMut(&[u8], usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut total = 0usize;
    move |data, size| {
        total = total.saturating_add(size);
        if total > MAX_FILE {
            return Err("the tables are over the limit".into());
        }
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, size).map_err(|_| "a table does not inflate".into())
    }
}

fn decode_inner(raw: &[u8]) -> Option<Arc<[u8]>> {
    let font: Arc<[u8]> = match raw.get(..4)? {
        b"wOFF" if sfnt_size(raw)? <= MAX_FILE => wuff::decompress_woff1_with_custom_z(raw, &mut inflate_tables()).ok()?.into(),
        b"wOF2" if sfnt_size(raw)? <= MAX_FILE => wuff::decompress_woff2(raw).ok()?.into(),
        [0, 1, 0, 0] | b"OTTO" | b"true" => raw.into(),
        _ => return None,
    };
    if font.len() > MAX_FILE {
        return None;
    }
    let face = ttf_parser::Face::parse(&font, 0).ok()?;
    let t = face.tables();
    (face.number_of_glyphs() > 0 && t.cmap.is_some() && t.hmtx.is_some() && (t.glyf.is_some() || t.cff.is_some() || t.cff2.is_some())).then_some(font)
}

/// The body of `url`, with the cache of the client. At most `MAX_FILE`. `doc` is the document URL, for `Referer`, and `origin` its origin:
/// a URL of another origin is a CORS request (`Origin` is sent and the reply must allow it).
fn download(client: &mut Client, url: &str, doc: Option<&Url>, origin: &str) -> Option<Vec<u8>> {
    if crate::browser_doc_file::is_file(url) {
        return doc.is_some_and(|d| d.host == bare_url::FILE_HOST).then(|| crate::browser_doc_file::read(url, MAX_FILE).ok()).flatten().map(|(b, _)| b);
    }
    let mut url = Url::parse(url).ok()?;
    for _ in 0..5 {
        let referer = doc.and_then(|d| crate::resources::referrer(d, &url));
        let cross = crate::browser_fetch::origin(&url) != origin;
        let mut headers: Vec<(&str, &str)> = referer.iter().map(|r| ("referer", r.as_str())).collect();
        if cross {
            headers.push(("origin", origin));
        }
        let mut req = Request::get(&url);
        req.headers = &headers;
        let mut s = client.send_stream_cached(&req).ok()?;
        if matches!(s.response.status, 301 | 302 | 303 | 307 | 308) {
            let next = url.join(s.response.header("location")?).ok()?;
            if url.scheme == bare_url::Scheme::Https && next.scheme == bare_url::Scheme::Http {
                return None;
            }
            url = next;
            continue;
        }
        if !(200..300).contains(&s.response.status) || (cross && crate::browser_fetch::cors_check(&s.response.headers, origin, false).is_err()) {
            return None;
        }
        let declared = s.response.header("content-length").and_then(|v| v.trim().parse::<usize>().ok());
        if declared.is_some_and(|d| d > MAX_FILE) {
            return None;
        }
        let mut bytes = Vec::with_capacity(declared.unwrap_or(0).min(MAX_FILE));
        (&mut s.body).take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() > MAX_FILE {
            return None;
        }
        client.keep(&s, &bytes);
        return Some(bytes);
    }
    None
}

/// Load one face: the first source that gives a good font. Runs on a worker thread.
pub(crate) fn load(client: &mut Client, cands: &[Cand], doc: Option<&Url>, origin: &str, used: &AtomicUsize) -> Option<Loaded> {
    for c in cands {
        let raw: std::borrow::Cow<[u8]> = match c {
            Cand::Local(name) => match crate::sysfonts::local(name) {
                Some(found) => return Some(found),
                None => continue,
            },
            Cand::Blob(b) => (&**b).into(),
            Cand::Url(u) if u.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) => match crate::images::data_url(u) {
                Some(b) => b.into(),
                None => continue,
            },
            Cand::Url(u) => match download(client, u, doc, origin) {
                Some(b) => b.into(),
                None => continue,
            },
        };
        let Some(font) = decode(&raw) else { continue };
        drop(raw);
        // The tables for the default instance. A font that the shaper cannot read, or a panic in it, fails the source, as a broken file does.
        let Some(tables) = tables_of(&font) else { continue };
        if used.fetch_add(font.len(), Ordering::Relaxed) + font.len() > BUDGET {
            used.fetch_sub(font.len(), Ordering::Relaxed);
            continue;
        }
        return Some((State::Loaded(font), tables));
    }
    None
}

/// The `FaceTables` of a decoded font at its default instance, or `None`. It never panics.
pub fn tables_of(font: &Arc<[u8]>) -> Option<Arc<FaceTables>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| FaceTables::new(font.clone(), &[]).ok().map(Arc::new))).ok().flatten()
}

impl Page {
    /// Start a new `Fonts` when the document is not the one of the loader. It takes the link of the document (`Dom` made it).
    fn fonts_doc(&mut self) {
        let id = self.doc_id() + 1;
        if self.fonts.doc != id {
            let link = self.source.browser().map(|b| b.font_link()).unwrap_or_default();
            // The wrapper of a frame starts no download (`fonts_asked`), so a face with a URL fails there and `ready` does not wait for it.
            if self.frame_path().is_empty() {
                link.attached.set(true);
            }
            // The registry of the old document goes: the thread reads none until `fonts_ready` installs the new one.
            self.fonts = Fonts { doc: id, epoch: link.epoch.get(), seen: link.version(), link, ..Fonts::default() };
        }
    }

    /// The numbers of the rule faces moved (new rules, from the loader or from a script that read `document.fonts`): a file on its way
    /// goes on for the faces that have its rule now, and the text is laid out with the new set.
    fn fonts_epoch(&mut self) {
        let e = self.fonts.link.epoch.get();
        if self.fonts.epoch != e {
            self.fonts.epoch = e;
            self.fonts.queue.clear();
            self.fonts.jobs.iter_mut().for_each(|j| j.slots.clear());
            let now = bare_net::vclock::instant();
            let set = self.fonts.set();
            for i in (0..set.len() as u16).filter(|&i| matches!(set.face(i).map(|w| &w.state), Some(State::Loading))) {
                self.fonts.since.get_or_insert(now);
                match self.fonts.jobs.iter_mut().find(|j| set.face(i).is_some_and(|w| w.face == j.face)) {
                    Some(j) => j.slots.push(i),
                    None => self.fonts.queue.push_back((i, now)),
                }
            }
            self.fonts.jobs.retain(|j| !j.slots.is_empty());
            // A document with faces needs a layout that sees them.
            self.stale |= !set.is_empty();
        }
    }

    /// Make the set match the rules of the document. Gives false when there is no document yet.
    pub(crate) fn fonts_sync(&mut self) -> bool {
        self.fonts_doc();
        let Some(rules) = self.source.browser().and_then(|b| b.font_rules()) else { return false };
        self.fonts.link.sync_rules(&rules);
        self.fonts_epoch();
        true
    }

    /// Ask for the face `face` of the set (a number in the set): download it if it was not asked for. The state of the face tells what happened
    /// (`Loading` now, then `Loaded` or `Failed` after a tick). Layout calls this for the faces that its text needs.
    pub(crate) fn font_request(&mut self, face: u16) {
        if self.fonts_sync() {
            // A script that forced a layout may have asked for it already (`Dom::fonts_asked`): its job waits in the mailbox.
            self.fonts.link.begin(face);
            self.fonts.take_asked();
        }
    }

    /// Make the registry of the faces the one that layout and paint read on this thread, and ask the loader for the faces that the last layout
    /// needed. A page with no `@font-face` installs an empty registry: `Face::of` does no lookup for it.
    pub(crate) fn fonts_ready(&mut self) {
        self.fonts_sync();
        self.fonts_here();
    }

    /// Make the faces of this page the ones that its thread reads. Pages can share a thread (the tabs of a window, the wrapper of a frame), and
    /// scripts measure text between two frames. A document that has no set yet reads none, not the set of the document before it.
    pub(crate) fn fonts_here(&mut self) {
        if bare_layout::web::system() {
            // The text of a new document has the installed fonts from its first layout on.
            self.fonts_doc();
        }
        let mine = self.fonts.doc == self.doc_id() + 1;
        bare_layout::web::install_once(mine.then_some(&self.fonts.link.registry));
    }

    /// `fonts_ready` after a pass: gives true when the set just got faces, so the pass must run again (`stale` is set then).
    pub(crate) fn fonts_ready_after(&mut self) -> bool {
        let before = self.fonts.link.version();
        self.fonts_ready();
        !self.fonts.set().is_empty() && self.fonts.link.version() != before
    }

    /// Did a script change the set (`document.fonts.add()`) since the last frame? Then the text needs a new layout.
    pub(crate) fn fonts_moved(&mut self) -> bool {
        let v = self.fonts.link.version();
        std::mem::replace(&mut self.fonts.seen, v) != v
    }

    /// The version of the face set (for tests).
    #[cfg(test)]
    pub(crate) fn fonts_version(&self) -> u32 {
        self.fonts.link.version()
    }

    /// Did a script name the font API (for tests)?
    #[cfg(test)]
    pub(crate) fn fonts_watched(&self) -> bool {
        self.fonts.link.watch.get()
    }

    /// Ask for the faces that the layout of `frame` collected (`Layout::font_requests`), and tell the script API that a layout saw the set.
    pub(crate) fn fonts_asked(&mut self) {
        let asked = match self.frame.as_mut() {
            Some(f) => std::mem::take(&mut f.layout.font_requests),
            None => return,
        };
        // The wrapper of a frame lives for one call (`Page::in_frame`): a download would be thrown away each time.
        if !self.frame_path().is_empty() {
            return;
        }
        for face in asked {
            self.font_request(face);
        }
        let link = self.fonts.link.clone();
        // The frame was made with the set of `seen`: a face that a script added after it is not in this layout.
        if link.laid.replace(self.fonts.seen) != self.fonts.seen {
            self.fonts_wake();
        }
    }

    /// Wake the script API: it settles what moved. A page that never named the API does nothing.
    pub(crate) fn fonts_wake(&mut self) {
        if self.fonts.link.watch.get() {
            if let Some(b) = self.source.browser() {
                b.fonts_wake();
            }
        }
    }

    /// Ask for the faces that the text of the page needs, from the styles of its first frame. Gives whether one is on its way: a layout now would
    /// be thrown away when it loads.
    pub(crate) fn fonts_first(&mut self, styles: &bare_css::cascade::Styles) -> bool {
        if std::mem::replace(&mut self.fonts.first, true) || self.fonts.set().is_empty() || !self.frame_path().is_empty() {
            return false;
        }
        self.fonts_of(styles);
        self.fonts.pending()
    }

    fn fonts_of(&mut self, styles: &bare_css::cascade::Styles) {
        let Some(doc) = self.source.browser().map(|b| b.document()) else { return };
        // The text of `::before` and `::after` (often an icon font) is in the tree after this, as before a layout.
        bare_css::generated::sync(&mut doc.borrow_mut(), styles);
        let asked = bare_layout::web::text_requests(&doc.borrow(), styles);
        for face in asked {
            self.font_request(face);
        }
        self.css_scan(styles);
    }

    /// The page waits for its network and has no frame: ask now for the faces and the CSS pictures that its first frame needs, and not after `load`.
    /// It looks one time at each document, when the styles are here.
    pub fn look_ahead(&mut self) {
        if self.frame.is_some() || self.images_level() == 0 || !self.frame_path().is_empty() {
            return;
        }
        self.fonts_ready();
        let Some(b) = self.source.browser() else { return };
        let key = Some(b.render_key());
        if self.fonts.ahead.1 || self.fonts.ahead.0 == key {
            return;
        }
        self.fonts.ahead.0 = key;
        let Ok(mut styles) = b.styles_ahead() else { return };
        if self.fonts_ready_after() {
            let Some(Ok(new)) = self.source.browser().map(|b| b.styles_ahead()) else { return };
            styles = new;
        }
        self.fonts.ahead.1 = true;
        self.fonts_of(&styles);
        self.images_step();
    }

    /// Does the first frame of the page wait for its faces (`fonts_first`)?
    pub(crate) fn fonts_hold(&mut self) -> bool {
        self.fonts_pending() && self.fonts.first && self.fonts.since.is_some_and(|t| bare_net::vclock::since(t) < FIRST_WAIT)
    }

    /// Do the faces still load, for less than `WAIT`? A driver waits for them before a capture, and not before an `expect`.
    pub fn fonts_pending(&mut self) -> bool {
        if self.fonts_step().0 {
            self.touched();
        }
        self.fonts.pending() && self.fonts.since.is_some_and(|t| bare_net::vclock::since(t) < WAIT)
    }

    /// Start the downloads of the faces that wait, and take the finished ones. Gives whether a face loaded or failed (the set `version`
    /// moved: the page needs a new layout), and whether a job ended. A page that asked for no face pays two compares.
    pub(crate) fn fonts_step(&mut self) -> (bool, bool) {
        self.fonts_doc();
        self.fonts_epoch();
        self.fonts.take_asked();
        if !self.fonts.pending() {
            return (false, false);
        }
        let (mut moved, mut finished) = (false, false);
        let doc = self.source.browser().and_then(|b| b.document_url());
        let origin = self.source.browser().map(|b| b.document_origin()).unwrap_or_default();
        while self.fonts.jobs.len() < INFLIGHT {
            let Some((face, queued)) = self.fonts.queue.pop_front() else { break };
            let Some(b) = self.source.browser() else { break };
            let Some(rule) = self.fonts.set().face(face).map(|w| w.face.clone()) else { continue };
            if let Some(j) = self.fonts.jobs.iter_mut().find(|j| j.face == rule) {
                j.slots.push(face);
                continue;
            }
            let mut cands = Vec::new();
            for s in &rule.sources {
                let (url, format, tech) = match s {
                    Src::Url { url, format, tech } => (url, format, tech),
                    Src::Local(name) => {
                        cands.extend(bare_layout::web::system().then(|| Cand::Local(name.clone())));
                        continue;
                    }
                };
                if !supported(format.as_deref(), tech.as_deref()) {
                    continue;
                }
                if crate::browser_web::is_blob_url(url) {
                    // Read now: the page can revoke the URL once the load has started. A URL that is not in the store fails.
                    cands.extend(b.blob_bytes(url).map(Cand::Blob));
                } else if url.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) {
                    cands.push(Cand::Url(url.to_string()));
                } else if let Ok(u) = b.resolve_url(url) {
                    cands.push(Cand::Url(u));
                }
            }
            if cands.is_empty() {
                self.fonts.state(face, State::Failed);
                self.fonts.failed += 1;
                (moved, finished) = (true, true);
                continue;
            }
            let used = self.fonts.used.clone();
            let client = match &mut self.source {
                Source::Session(s) => s.resource_client(),
                Source::Browser(_) => Client::new(),
            };
            let (doc, origin) = (doc.clone(), origin.clone());
            let task = client.spawn_at(Some(queued), move |c| {
                bare_net::trace::wanted(queued);
                load(c, &cands, doc.as_deref().and_then(|d| crate::browser_doc_url::doc_url(d).ok()).as_ref(), &origin, &used)
            });
            self.fonts.jobs.push(Job { face: rule, slots: vec![face], task, at: bare_net::vclock::instant() });
        }
        let mut k = 0;
        while k < self.fonts.jobs.len() {
            if !self.fonts.jobs[k].task.done() {
                k += 1;
                continue;
            }
            let Job { slots, task, .. } = self.fonts.jobs.swap_remove(k);
            (moved, finished) = (true, true);
            let loaded = task.wait().flatten();
            for face in slots {
                match &loaded {
                    Some((state, tables)) => {
                        self.fonts.state(face, state.clone());
                        self.fonts.link.tables.borrow_mut().insert(face, tables.clone());
                        self.fonts.link.registry.set_base(face, tables.clone());
                        self.fonts.done += 1;
                    }
                    None => {
                        self.fonts.state(face, State::Failed);
                        self.fonts.failed += 1;
                    }
                }
            }
        }
        if finished {
            self.fonts_wake();
        }
        (moved, finished)
    }
}
