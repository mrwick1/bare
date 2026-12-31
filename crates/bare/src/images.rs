//! `<img>`: find the pictures of a loaded document, download and decode them on worker threads, and give each one to its element.
//!
//! The page does not wait for a picture. `Page::tick` starts the downloads after `load` and takes the finished ones: it calls
//! `Document::set_image`, which logs one `Mark::Image`. The frame then lays out that box and what depends on it, and paints it. A
//! picture that fails (a status, a type that is not supported, a limit) leaves the element as it is.
//!
//! Source of an element: the first `<source srcset>` of its `<picture>` whose `media` matches and whose `type` is supported, else its own `srcset` and
//! `src`. Of several files, the one for the width of the picture (`sizes`) and the density of the screen (`bare_css::source_size`), as Chrome chooses.
//! It is chosen once: a new window size does not choose again. A `data:` URL is
//! decoded here, and any other URL is resolved against the document and downloaded with the client of the session (cache, TLS, limits).
//! A `blob:` URL is read from the blob URL store of the document when the load starts (for a `src` set by a script: when `src` was set), so
//! the page can revoke it after that. The worker reads the shared bytes of the Blob, with no copy.
//!
//! CSS images: `background-image` and `mask-image` name a picture by the number of its address (`bare_css::urls`). After each new set of
//! styles the loader reads the numbers that the unique styles of the frame use, loads the ones it has not seen (the same way, the same limits,
//! the same client) and gives each to the document (`Document::set_css_image`). The display list is then made again. A `url()` in a linked
//! style sheet was made absolute against the address of that sheet when the sheet was read (`browser_loader/sheets.rs`).
//!
//! Limits (`bare_image`): 32 MiB of file, 16 M pixels. `BUDGET` bounds the file bytes that the pictures of one page keep: a picture over the
//! budget fails.
//!
//! A raster picture is kept as its file (`Pixels::file`) and decodes when something reads its pixels: the painter, a canvas. A picture that
//! is never on the screen is never decoded for the screen. The painter keeps its own copy at the size that it draws, and the decoded pixels
//! go (`bare_html::dom::KEPT` bounds the ones that stay). The load reads the size only (`bare_image::size`), so a page that nobody looks at
//! decodes no picture. As in Chrome, a file that is cut or damaged after its header is loaded (`load`, not `error`), and it draws nothing.
//! The workers of a page in a window decode each picture at its load, because the next frame shows it. `DECODING` bounds the buffers of the
//! decodes that run at once.
//!
//! An `<img loading="lazy">` waits until its box is within `LAZY_NEAR` of the window, as in Chrome (`lazy_step`). The page looks at the boxes of a
//! new frame, after a scroll, and when it is idle with a lazy picture that it did not look at yet, or after a change of the page (`lazy_due`). A picture with no box waits. A capture that is taller than
//! the window asks for the pictures that it shows (`Page::load_lazy`).
//!
//! Elements with one URL share one download and one bitmap, also when they ask at different times (the "list of available images" of the HTML
//! Standard): a script that builds the page again does not load its pictures again.

use crate::browser_scroll::Geo;
use crate::page::{Page, Source};
use bare_css::source_size;
use bare_html::dom::{Bitmap, Document, NodeData, NodeId, Pixels, WeakPixels};
use bare_net::http::{Client, Request};
use bare_net::parallel::Task;
use bare_url::Url;
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// File bytes of all raster pictures of one page, and the raster of its SVG pictures.
pub const BUDGET: usize = 64 << 20;
/// Bytes of the pixel buffers of the decodes that run at once, in the whole process. A decode that does not fit waits (one that is alone
/// never waits, so the largest picture, 16 M pixels, decodes).
const DECODING: usize = 64 << 20;
/// Pictures that one page asks for. More are ignored.
pub const MAX_PICTURES: usize = 512;
/// Downloads at once for one page. An HTTP/2 server sends them together. An HTTP/1.1 server gets fewer (`Client::low`). The workers are shared
/// with the scripts and the `fetch` calls of the page, so it is well under `parallel::MAX_WORKERS`.
const INFLIGHT: usize = 32;

/// The shortest time between two looks at the lazy pictures of a page that a script changes: each look can cost a layout.
const LAZY_LOOK: std::time::Duration = std::time::Duration::from_millis(250);

/// How far outside the window a lazy picture starts to load (Chrome, on a fast connection).
const LAZY_NEAR: f32 = 1250.0;

#[derive(Default)]
pub(crate) struct Images {
    /// The document that the pictures are for (`Page::doc_id` + 1; 0 is none yet), and whether its tree was searched for `<img>`.
    doc: usize,
    scanned: Option<std::time::Instant>,
    /// Did the second look, at `load`, run? Scripts that ran after `interactive` may have added pictures.
    rescanned: bool,
    /// The elements that were asked for already.
    known: std::collections::HashSet<NodeId>,
    /// The pictures that wait for a worker: the URL, when they were queued (the queue wait of the trace) and the bytes of a `blob:` URL.
    queue: VecDeque<(String, std::time::Instant, Option<Arc<[u8]>>)>,
    /// The pictures on their way: the job, and the URL and the start (for `Page::pending`).
    jobs: Vec<(Task<Option<Bitmap>>, String, std::time::Instant)>,
    /// The elements that wait for each URL of `queue` and `jobs`, and the density that each one shows it at.
    by_url: HashMap<String, Vec<(NodeId, f32)>>,
    /// The pictures that some element had, by URL.
    ready: HashMap<String, (u32, u32, WeakPixels)>,
    /// Elements that asked for a picture of `ready`.
    now: Vec<(NodeId, Bitmap)>,
    /// The lazy elements that did not come near the window yet, and whether one is new since the last look at the boxes.
    lazy: Vec<NodeId>,
    lazy_new: bool,
    /// The frame (`Page::epoch`) and the scroll offsets of that look.
    lazy_seen: (u64, bare_paint::Scroll),
    /// The render key of that look, and when an idle page made a frame for one (`LAZY_LOOK`).
    lazy_key: [u64; 8],
    lazy_looked: Option<std::time::Instant>,
    /// When a lazy picture was queued last: a capture waits for it (`CAPTURE_WAIT`).
    lazy_at: Option<std::time::Instant>,
    /// The CSS pictures: the numbers that were asked for, the ones that wait for a worker, and the ones on their way.
    css_seen: std::collections::HashSet<u32>,
    /// Of those, the ones that a `list-style-image` names: layout reads their size.
    css_list: std::collections::HashSet<u32>,
    css_queue: VecDeque<(u32, String, std::time::Instant, Option<Arc<[u8]>>)>,
    css_jobs: Vec<(u32, Task<Option<Bitmap>>, String, std::time::Instant)>,
    /// The styles that were read last (the address of the `Styles` and its number of styles).
    css_read: (usize, usize, u64),
    used: Arc<AtomicUsize>,
    /// Pictures given to their elements, and pictures that failed.
    pub(crate) done: usize,
    pub(crate) failed: usize,
}

impl Images {
    /// Add the pictures on their way to `out` (`Page::pending`). A picture never holds the page (`Page::idle`).
    pub(crate) fn waiting(&self, out: &mut Vec<crate::page::Waiting>) {
        for (url, t) in self.jobs.iter().map(|j| (&j.1, j.2)).chain(self.css_jobs.iter().map(|j| (&j.2, j.3))) {
            out.push(crate::page::Waiting { kind: "image", method: "GET", url: url.clone(), age: t.elapsed(), holds: false, state: "" });
        }
    }

    /// Act as if the first look at the document was `ago` earlier.
    #[cfg(test)]
    pub(crate) fn scanned_before(&mut self, ago: std::time::Duration) {
        self.scanned = self.scanned.and_then(|t| t.checked_sub(ago));
    }

    /// Does the page still wait for a picture?
    pub(crate) fn pending(&self) -> bool {
        !self.now.is_empty() || !self.queue.is_empty() || !self.jobs.is_empty() || !self.css_queue.is_empty() || !self.css_jobs.is_empty()
    }
}

fn supported(kind: &str) -> bool {
    matches!(kind.trim().to_ascii_lowercase().as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif")
}

/// Is `n` an `<img>`, or a `<video>` with a `poster` (drawn while the video has no frame)?
fn pictured(doc: &Document, n: NodeId) -> bool {
    matches!(doc.data(n), NodeData::Element { .. })
        && match doc.element_name(n) {
            "img" => true,
            "video" => doc.find_atom("poster").and_then(|a| doc.attr(n, a)).is_some_and(|p| !p.trim().is_empty()),
            _ => false,
        }
}

/// Is `n` in the document, and no element on the way to it `display: none`?
fn shown(doc: &Document, styles: &bare_css::cascade::Styles, n: NodeId) -> bool {
    let mut cur = n;
    loop {
        if matches!(doc.data(cur), NodeData::Element { .. })
            && styles.style(cur).is_none_or(|s| s.get(bare_css::values::Property::Display) == bare_css::values::Value::Keyword(bare_css::values::Keyword::None))
        {
            return false;
        }
        match doc.parent(cur) {
            Some(p) => cur = p,
            None => return cur == doc.root(),
        }
    }
}

/// The URL that an `<img>` loads from (as its text), and the density of that file, see the module comment. A `<video>` loads its `poster`.
/// `view` is the size of the window.
pub(crate) fn source_of(doc: &Document, img: NodeId, view: (f32, f32)) -> Option<(String, f32)> {
    let attr = |n: NodeId, name: &str| doc.find_atom(name).and_then(|a| doc.attr(n, a));
    if doc.element_name(img) == "video" {
        return attr(img, "poster").map(str::trim).filter(|s| !s.is_empty()).map(|s| (s.to_string(), 1.0));
    }
    let pick = |n: NodeId, src: Option<&str>| {
        let set = attr(n, "srcset").unwrap_or("");
        if set.is_empty() {
            return src.map(|s| (s.to_string(), 1.0));
        }
        source_size::pick(set, attr(n, "sizes"), src, view, bare_css::at_rules::prefs().dppx).map(|(u, d)| (u.to_string(), d))
    };
    if let Some(p) = doc.parent(img).filter(|&p| doc.element_name(p) == "picture") {
        for s in doc.children(p).take_while(|&c| c != img) {
            if matches!(doc.data(s), NodeData::Element { .. })
                && doc.element_name(s) == "source"
                && attr(s, "media").is_none_or(|m| bare_css::at_rules::media_matches(m, view))
                && attr(s, "type").is_none_or(supported)
                && let Some(found) = pick(s, None)
            {
                return Some(found);
            }
        }
    }
    pick(img, attr(img, "src").map(str::trim).filter(|s| !s.is_empty()))
}

/// The bytes of a `data:` URL (base64 or percent-encoded).
pub(crate) fn data_url(url: &str) -> Option<Vec<u8>> {
    let (head, body) = url.get(..5).filter(|p| p.eq_ignore_ascii_case("data:")).and_then(|_| url.get(5..))?.split_once(',')?;
    if head.rsplit(';').next().is_some_and(|f| f.eq_ignore_ascii_case("base64")) {
        let mut out = Vec::with_capacity(body.len() / 4 * 3);
        let (mut acc, mut bits) = (0u32, 0u32);
        for c in body.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' | b'-' => 62,
                b'/' | b'_' => 63,
                _ => return None,
            };
            acc = acc << 6 | u32::from(v);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        Some(out)
    } else {
        let b = body.as_bytes();
        let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
        while i < b.len() {
            let hex = |k: usize| b.get(k).and_then(|&c| (c as char).to_digit(16));
            match (b[i], hex(i + 1), hex(i + 2)) {
                (b'%', Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                }
                (c, ..) => {
                    out.push(c);
                    i += 1;
                }
            }
        }
        Some(out)
    }
}

/// The body of `url`, with the cache of the client. At most `bare_image::MAX_BYTES`. `doc` is the document URL, for `Referer`.
fn download(client: &mut Client, url: &str, doc: Option<&Url>) -> Option<Vec<u8>> {
    // A `file:` document reads the file under the file root. No other document does.
    if crate::browser_doc_file::is_file(url) {
        return doc.is_some_and(|d| d.host == bare_url::FILE_HOST).then(|| crate::browser_doc_file::read(url, bare_image::MAX_BYTES).ok()).flatten().map(|(b, _)| b);
    }
    let mut url = Url::parse(url).ok()?;
    for _ in 0..5 {
        let referer = doc.and_then(|d| crate::resources::referrer(d, &url));
        // The kinds that `bare_image` reads: a server sends WebP only to a client that asks for it. Chrome also asks for AVIF.
        let mut headers = vec![("accept", "image/webp,image/svg+xml,image/*,*/*;q=0.8")];
        headers.extend(referer.iter().map(|r| ("referer", r.as_str())));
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
        if !(200..300).contains(&s.response.status) {
            return None;
        }
        let declared = s.response.header("content-length").and_then(|v| v.trim().parse::<usize>().ok());
        if declared.is_some_and(|d| d > bare_image::MAX_BYTES) {
            return None;
        }
        let mut bytes = Vec::with_capacity(declared.unwrap_or(0).min(bare_image::MAX_BYTES));
        (&mut s.body).take(bare_image::MAX_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() > bare_image::MAX_BYTES {
            return None;
        }
        client.keep(&s, &bytes);
        return Some(bytes);
    }
    None
}

/// The bytes of the pixel buffers of the decodes that run now (`hold`), and the decodes that wait for room.
static DECODING_NOW: (std::sync::Mutex<usize>, std::sync::Condvar) = (std::sync::Mutex::new(0), std::sync::Condvar::new());

/// Room for the buffer of one decode: wait until it fits in `DECODING`. It gives the room back when it drops.
struct Hold(usize);

fn hold(n: usize) -> Hold {
    let (now, free) = &DECODING_NOW;
    let mut now = now.lock().unwrap_or_else(|e| e.into_inner());
    while *now > 0 && *now + n > DECODING {
        now = free.wait(now).unwrap_or_else(|e| e.into_inner());
    }
    *now += n;
    Hold(n)
}

impl Drop for Hold {
    fn drop(&mut self) {
        *DECODING_NOW.0.lock().unwrap_or_else(|e| e.into_inner()) -= self.0;
        DECODING_NOW.1.notify_all();
    }
}

/// Bytes of a page budget that a picture holds. It gives them back when the picture goes.
struct Held(Arc<AtomicUsize>, usize);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, Ordering::Relaxed);
    }
}

/// Download (or read) one picture, and say whether it is one. Runs on a worker thread. `blob` is the Blob of a `blob:` URL. `early`: decode it
/// now, for a window that paints it soon.
pub(crate) fn load(client: &mut Client, url: &str, blob: Option<&[u8]>, used: &Arc<AtomicUsize>, doc: Option<&Url>, early: bool) -> Option<Bitmap> {
    let bytes: std::borrow::Cow<[u8]> = match blob {
        Some(b) => b.into(),
        None if url.starts_with("data:") => data_url(url)?.into(),
        None => download(client, url, doc)?.into(),
    };
    // An SVG file is drawn by the painter of an inline `<svg>`, at the size of its place.
    if bare_image::kind(&bytes).is_none() {
        let text = std::str::from_utf8(&bytes).ok().filter(|t| t.contains("<svg"))?;
        let ((w, h), own) = bare_paint::svg::bitmap_size(text)?;
        // The raster waits for the first read of the pixels: a paint, a capture. The element needs the size only. So the file takes no part
        // of `BUDGET`: icons with a large natural size used it up, and later pictures of the page failed.
        return Some((w, h, Pixels::vector((w, h), own, text.into(), bare_paint::svg::bitmap_at)));
    }
    let (w, h) = bare_image::size(&bytes).ok()?;
    let need = bytes.len();
    if used.fetch_add(need, Ordering::Relaxed) + need > BUDGET {
        used.fetch_sub(need, Ordering::Relaxed);
        return None;
    }
    let held = Held(used.clone(), need);
    let mut bytes = bytes.into_owned();
    bytes.shrink_to_fit();
    let file = Arc::new((bytes, AtomicBool::new(false)));
    let same = file.clone();
    // A file that is cut or damaged gives no pixels, and is not tried again. A decoder that panics on it must not stop the page.
    let whole = move |halved| {
        let (_held, (bytes, bad)) = (&held, &*file);
        if bad.load(Ordering::Relaxed) {
            return Arc::default();
        }
        let _hold = (halved == 0).then(|| hold(w as usize * h as usize * 4));
        let made = std::panic::catch_unwind(|| if halved > 0 { bare_image::decode_halved(bytes, halved) } else { bare_image::decode(bytes).ok().map(|i| i.pixels) });
        let made = made.ok().flatten();
        bad.fetch_or(made.is_none() && halved == 0, Ordering::Relaxed);
        made.unwrap_or_default()
    };
    let px = Pixels::file_rows(whole, move |each| {
        let (bytes, bad) = &*same;
        if bad.load(Ordering::Relaxed) {
            return false;
        }
        // The planes of a WebP; a PNG needs less.
        let _hold = hold(w as usize * h as usize * 3 / 2);
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| bare_image::rows(bytes, each)));
        bad.fetch_or(!matches!(made, Ok(Ok(_))), Ordering::Relaxed);
        matches!(made, Ok(Ok(true)))
    });
    // A page in a window is painted soon: decode now, beside the other workers, when there is room for the pixels (`Pixels::reserve`).
    if early && let Some(room) = Pixels::reserve(w as usize * h as usize) {
        room.keep(&px, &px.read());
    }
    Some((w, h, px))
}

/// A driver that takes a capture waits this long for the pictures that are still on their way.
const CAPTURE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Queue the picture of the `<img>` `n`, or keep it for later when it is lazy (`near`: it is near the window now). Gives false if it cannot be queued.
fn want(images: &mut Images, b: &crate::browser_any::AnyBrowser, doc: &Document, n: NodeId, view: (f32, f32), near: bool) -> bool {
    let Some((src, density)) = source_of(doc, n, view) else { return false };
    // A `blob:` URL is read now: the page can revoke it once the load has started.
    let blob = crate::browser_web::is_blob_url(&src).then(|| b.img_blob(n, &src));
    let url = if blob.is_some() || src.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) { Ok(src) } else { b.resolve_url(&src) };
    let (Ok(url), None | Some(Some(_))) = (url, &blob) else { return false };
    let lazy = || doc.element_name(n) == "img" && doc.find_atom("loading").and_then(|a| doc.attr(n, a)).is_some_and(|v| v.eq_ignore_ascii_case("lazy"));
    if !near && blob.is_none() && !url.starts_with("data:") && lazy() {
        images.lazy.push(n);
        images.lazy_new = true;
        b.img_started(n);
        return true;
    }
    if let Some((w, h, px)) = images.ready.get(&url).and_then(|(w, h, px)| Some((*w, *h, px.get()?))) {
        images.now.push((n, (w, h, px.dense((w, h), density))));
    } else if let Some(nodes) = images.by_url.get_mut(&url) {
        nodes.push((n, density));
    } else if images.by_url.len() < MAX_PICTURES {
        images.by_url.insert(url.clone(), vec![(n, density)]);
        images.queue.push_back((url, std::time::Instant::now(), blob.flatten()));
    } else {
        return false;
    }
    // A poster has no `complete` and no `load` event.
    if doc.element_name(n) == "img" {
        b.img_started(n);
    }
    true
}

impl Page {
    /// How far the document is (`Browser::ready_level`); 0 while it loads. Pictures start at `interactive` and are looked for again at `load`.
    pub(crate) fn images_level(&mut self) -> u8 {
        match &mut self.source {
            // A page that stopped (a fatal error of a script) keeps its tree: the pictures in it still load.
            Source::Session(s) if s.loading().is_none() => {
                let stopped = s.ended().is_some();
                s.browser().map_or(0, |b| b.ready_level().max(u8::from(stopped)))
            }
            Source::Session(_) => 0,
            Source::Browser(b) => b.ready_level(),
        }
    }

    /// Finish the pictures that the page started, and run nothing else of the page: no timer, no script, no frame, no load of the document.
    /// A benchmark driver (a replay) calls it so that a run does not depend on a race between a step and the queue of pictures. The wait ends
    /// when no picture can still arrive. A picture that is queued or in flight arrives or fails (a request with no reply on the tape fails at
    /// once). A picture that nothing started yet is not waited for: the document is not at `interactive`, or a script has not asked for it, and
    /// the page needs ticks for that (a driver step gives them). The `load` or `error` event of a picture is queued for the next tick of the
    /// page. It gives at the latest after `CAPTURE_WAIT`.
    pub fn settle_images(&mut self) {
        let end = bare_net::vclock::instant() + CAPTURE_WAIT;
        loop {
            // The styles of the frame say which CSS pictures the page needs (see `images_pending`).
            if self.images_level() > 0 && (self.frame.is_none() || !self.images.pending()) {
                self.frame_now();
            }
            let arrived = self.images_step().0;
            if arrived {
                self.touched();
            }
            // The picture that arrived can move a lazy one near the window.
            if !self.images.pending() && (arrived && !self.images.lazy.is_empty() || self.lazy_due(false).is_some()) {
                self.load_near();
            }
            if !self.images.pending() || bare_net::vclock::instant() >= end {
                return;
            }
            // On the benchmark clock the move waits for the replies that are due. Otherwise a short sleep.
            let due = bare_net::vclock::next_task_due().filter(|_| bare_net::vclock::on());
            let next = due.map(|t| bare_net::vclock::instant() + std::time::Duration::from_secs_f64((t - bare_net::vclock::now()).max(0.0) / 1000.0));
            self.nap(next, std::time::Duration::from_millis(5), std::time::Duration::from_millis(20));
        }
    }

    /// Do the pictures still load (or the document, which starts them), for less than `CAPTURE_WAIT`? A driver waits for them before a
    /// capture, and not before an `expect`.
    pub fn images_pending(&mut self) -> bool {
        // The styles of the frame say which CSS pictures the page needs. Make the frame when there is none, and when no picture is on its way
        // (a capture needs it anyway): not at each arrival, that would lay the page out again for each picture. A font that is on its way changes
        // the layout too, and the capture waits for it.
        if self.images_level() > 0 && (self.frame.is_none() && !self.fonts_hold() || !self.images.pending() && !self.fonts_pending()) {
            self.fonts.hold = true;
            self.frame_now();
            self.fonts.hold = false;
        }
        // Look now: a loaded page with no picture needs no tick to say so.
        if self.images_step().0 {
            self.touched();
        }
        if !self.images.pending() && self.images.lazy_new {
            self.load_near();
        }
        let since = self.images.lazy_at.or(self.images.scanned).unwrap_or(self.started);
        if bare_net::vclock::since(since) >= CAPTURE_WAIT {
            return false;
        }
        // Before the first look, wait only if the tree has an `<img>` now: a page with none needs no wait for `interactive`.
        match self.images.scanned {
            Some(_) => self.images.pending(),
            None => self.source.browser().is_some_and(|b| {
                let doc = b.document();
                let doc = doc.borrow();
                let mut stack = vec![doc.root()];
                while let Some(n) = stack.pop() {
                    if pictured(&doc, n) {
                        return true;
                    }
                    stack.extend(doc.children(n));
                }
                false
            }),
        }
    }

    /// Start the downloads of a document that has loaded, and give the finished pictures to their elements. Gives whether one arrived, and
    /// whether a download ended (a failed one too: the caller must look at the page again).
    /// A page with no `<img>` pays one walk of the tree, once.
    pub(crate) fn images_step(&mut self) -> (bool, bool) {
        let id = self.doc_id() + 1;
        if self.images.doc != id {
            self.images = Images { doc: id, ..Images::default() };
        }
        let level = self.images_level();
        if level == 0 {
            return (false, false);
        }
        let view = (self.viewport().0 as f32, self.viewport().1 as f32);
        // The first look is a change for a caller that waits for it (`images_pending`), also when the page has no picture.
        let first = self.images.scanned.is_none();
        // The first look at the loaded document: the pictures in tree order, so that the first ones of the page download first.
        if self.images.scanned.is_none() || (level == 2 && !self.images.rescanned) {
            self.images.scanned.get_or_insert_with(bare_net::vclock::instant);
            self.images.rescanned = level == 2;
            let Some(b) = self.source.browser() else { return (false, false) };
            let doc = b.document();
            let doc = doc.borrow();
            let mut stack = vec![doc.root()];
            while let Some(n) = stack.pop() {
                if pictured(&doc, n) && self.images.known.insert(n) {
                    b.pin(n);
                    want(&mut self.images, b, &doc, n, view, false);
                }
                let at = stack.len();
                stack.extend(doc.children(n));
                stack[at..].reverse();
            }
        }
        // The pictures that scripts asked for (`new Image()` and `src`): the same loader, and the elements hear about the end.
        if self.source.browser().is_some_and(|b| b.img_requested()) {
            let Some(b) = self.source.browser() else { return (false, false) };
            let doc = b.document();
            let doc = doc.borrow();
            for n in b.img_requests() {
                if !self.images.known.insert(n) {
                    // Its old picture may still be on its way: the element does not wait for it any more.
                    self.images.by_url.values_mut().for_each(|nodes| nodes.retain(|m| m.0 != n));
                    self.images.lazy.retain(|&m| m != n);
                }
                b.pin(n);
                // A request that cannot start has ended already.
                if !want(&mut self.images, b, &doc, n, view, false) {
                    b.img_settled(n, false);
                }
            }
        }
        // A new lazy element is not in the frame: it waits for the next one.
        self.stale |= self.images.lazy_new;
        self.lazy_step(None);
        if let Some(f) = &self.frame {
            let styles = f.styles.clone();
            self.css_scan(&styles);
        }
        // The document URL, for the `Referer` of each picture.
        let doc = self.source.browser().and_then(|b| b.document_url());
        while self.images.jobs.len() + self.images.css_jobs.len() < INFLIGHT {
            // The pictures of the tree first, then the ones of the styles (`id` is 0 for the first kind).
            let Some((url, id, queued, blob)) = self.images.queue.pop_front().map(|(u, t, b)| (u, 0, t, b)).or_else(|| self.images.css_queue.pop_front().map(|(i, u, t, b)| (u, i, t, b))) else { break };
            let used = self.images.used.clone();
            let mut client = match &mut self.source {
                Source::Session(s) => s.resource_client(),
                Source::Browser(_) => Client::new(),
            };
            client.low = true;
            let (shown, now) = (url.clone(), std::time::Instant::now());
            let (doc, early) = (doc.clone(), self.windowed);
            let task = client.spawn_at(Some(queued), move |c| {
                bare_net::trace::wanted(queued);
                load(c, &url, blob.as_deref(), &used, doc.as_deref().and_then(|d| crate::browser_doc_url::doc_url(d).ok()).as_ref(), early)
            });
            if id == 0 {
                self.images.jobs.push((task, shown, now));
            } else {
                self.images.css_jobs.push((id, task, shown, now));
            }
        }
        let (mut arrived, mut finished) = (false, first);
        let mut ended: Vec<(Vec<(NodeId, f32)>, Option<Bitmap>)> = Vec::new();
        let mut k = 0;
        while k < self.images.jobs.len() {
            if !self.images.jobs[k].0.done() {
                k += 1;
                continue;
            }
            let (task, url, _) = self.images.jobs.swap_remove(k);
            let nodes = self.images.by_url.remove(&url).unwrap_or_default();
            let bitmap = task.wait().flatten();
            if let Some((w, h, px)) = &bitmap {
                self.images.ready.insert(url, (*w, *h, px.weak()));
            }
            ended.push((nodes, bitmap));
        }
        ended.extend(std::mem::take(&mut self.images.now).into_iter().map(|(n, bitmap)| (vec![(n, 1.0)], Some(bitmap))));
        for (nodes, bitmap) in ended {
            finished = true;
            if let Some(b) = self.source.browser() {
                let doc = b.document();
                let mut imgs = Vec::with_capacity(nodes.len());
                for &(n, density) in &nodes {
                    let mut doc = doc.borrow_mut();
                    // A poster shows only until the video has a frame, and a poster that failed leaves the box as it is.
                    if doc.element_name(n) == "video" {
                        if let Some(bitmap) = bitmap.as_ref().filter(|_| doc.image(n).is_none()) {
                            doc.set_image(n, Some(bitmap.clone()));
                        }
                        continue;
                    }
                    imgs.push(n);
                    match &bitmap {
                        Some((w, h, px)) => doc.set_image(n, Some((*w, *h, px.clone().dense((*w, *h), density)))),
                        // The new `src` failed: the old picture goes.
                        None if doc.image(n).is_some() => doc.set_image(n, None),
                        None => {}
                    }
                }
                for n in imgs {
                    b.img_settled(n, bitmap.is_some());
                }
            }
            if bitmap.is_some() {
                self.images.done += 1;
                arrived = true;
            } else {
                self.images.failed += 1;
            }
        }
        let mut k = 0;
        let (mut css_arrived, mut css_laid) = (false, false);
        while k < self.images.css_jobs.len() {
            if !self.images.css_jobs[k].1.done() {
                k += 1;
                continue;
            }
            let (id, task, ..) = self.images.css_jobs.swap_remove(k);
            finished = true;
            match (task.wait().flatten(), self.source.browser()) {
                (Some(bitmap), Some(b)) => {
                    b.document().borrow_mut().set_css_image(id, bitmap);
                    self.images.done += 1;
                    css_arrived = true;
                    css_laid |= self.images.css_list.contains(&id);
                }
                _ => self.images.failed += 1,
            }
        }
        if css_arrived {
            // Layout reads the size of a `list-style-image` only: the other pictures make the display list again.
            if css_laid {
                self.relayout();
            }
            self.relist();
        }
        let (font_moved, font_ended) = self.fonts_step();
        (arrived || css_arrived || font_moved, finished || font_ended)
    }

    /// When must an idle page make a frame for its lazy pictures? At once after `load`, when one is new or the page scrolled since the last look.
    /// When the page changed (a script can move a picture into the window), and before `load` or on a page with a task that is due now (`busy`),
    /// `LAZY_LOOK` after the last look. `None`: nothing changed.
    pub(crate) fn lazy_due(&mut self, busy: bool) -> Option<std::time::Instant> {
        if self.images.lazy.is_empty() {
            return None;
        }
        let (loaded, b) = (self.images_level() == 2, self.source.browser()?);
        let moved = self.images.lazy_new || *b.scroll() != self.images.lazy_seen.1;
        if !moved && b.render_key() == self.images.lazy_key {
            return None;
        }
        let last = self.images.lazy_looked.or(self.images.scanned).filter(|_| busy || !(moved && loaded));
        Some(last.map_or_else(bare_net::vclock::instant, |t| t + LAZY_LOOK))
    }

    /// Queue the lazy pictures with a box near the window, or with `span` the ones in that part of the page (window coordinates, down). It reads
    /// the frame that is there: it makes none.
    fn lazy_step(&mut self, span: Option<(f32, f32)>) {
        if self.images.lazy.is_empty() || self.stale {
            return;
        }
        let size = self.viewport();
        let Page { source, frame, images, epoch, key, .. } = self;
        let (Some(b), Some(f)) = (source.browser(), frame.as_ref()) else { return };
        let s = b.scroll().clone();
        if span.is_none() && !images.lazy_new && images.lazy_seen.0 == *epoch && images.lazy_seen.1 == s {
            return;
        }
        let (w, h) = (size.0 as f32, size.1 as f32);
        let (top, bottom) = span.unwrap_or((-LAZY_NEAR, h + LAZY_NEAR));
        let doc = b.document();
        let doc = doc.borrow();
        let g = Geo { doc: &doc, styles: &f.styles, layout: &f.layout, areas: &f.areas, window: (w, h), bars: f.bars, extents: None };
        let near = |n| match g.client_rect(&s, n) {
            Some(r) => r.y <= bottom && r.y + r.h >= top && r.x <= w + LAZY_NEAR && r.x + r.w >= -LAZY_NEAR,
            // Shown with no box of its own: load it, the page may need it. Not in the document or `display: none`: it waits.
            None => shown(&doc, &f.styles, n),
        };
        let (go, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut images.lazy).into_iter().partition(|&n| near(n));
        images.lazy = stay;
        images.lazy_new = false;
        for n in go {
            // With too many downloads on their way it waits for the next look.
            if images.by_url.len() >= MAX_PICTURES {
                images.lazy.push(n);
                images.lazy_new = true;
            } else if want(images, b, &doc, n, (w, h), true) {
                images.lazy_at = Some(bare_net::vclock::instant());
            } else {
                b.img_settled(n, false);
            }
        }
        images.lazy_seen = (*epoch, s);
        images.lazy_key = key.1;
    }

    /// Make a frame, and queue the lazy pictures near the window. Gives whether there was one.
    pub(crate) fn load_near(&mut self) -> bool {
        let waited = self.images.lazy.len();
        self.images.lazy_new = false;
        self.images.lazy_seen = (u64::MAX, self.source.browser().map(|b| b.scroll().clone()).unwrap_or_default());
        self.images.lazy_looked = Some(bare_net::vclock::instant());
        self.touched();
        self.frame_now();
        self.lazy_step(None);
        // Also when there is no frame: the next look comes after the next change.
        self.images.lazy_key = self.source.browser().map(|b| b.render_key()).unwrap_or_default();
        self.images.lazy.len() < waited
    }

    /// Ask for the lazy pictures between `top` and `bottom` (window coordinates): a capture will show that part of the page. Gives whether pictures
    /// are on their way.
    pub fn load_lazy(&mut self, top: f32, bottom: f32) -> bool {
        self.frame_now();
        self.lazy_step(Some((top, bottom)));
        self.images_step();
        self.images.pending()
    }

    /// Ask for the CSS pictures that `styles` (of the frame) use and that were not asked for yet. The unique styles are read when the
    /// styles of the frame are new, so a page with no such picture pays one pass over a few hundred styles for each new frame.
    pub(crate) fn css_scan(&mut self, styles: &bare_css::cascade::Styles) {
        let read = (std::ptr::from_ref(styles) as usize, styles.unique(), self.epoch);
        if self.images.css_read == read {
            return;
        }
        self.images.css_read = read;
        let mut ids = Vec::new();
        let mut list = Vec::new();
        for style in styles.each().filter(|s| s.has(bare_css::rare::groups::BOX | bare_css::rare::groups::LIST)) {
            let set = style.pictures();
            use bare_css::values::{Property as P, Value};
            for (p, v) in set.iter() {
                match v {
                    Value::Number(x) if matches!(p, P::BackgroundImage | P::MaskImage) => ids.push(x as u32),
                    // Several layers, or the picture of a border or of a list marker.
                    Value::Grid(g) if matches!(p, P::BackgroundImage | P::MaskImage | P::BorderImageSource | P::ListStyleImage) => {
                        if let bare_css::grid::Grid::Rare(r) = styles.grid(g) {
                            let from = ids.len();
                            ids.extend(r.0.iter().filter_map(|a| if let bare_css::rare::Atom::Url(x) = a { Some(*x) } else { None }));
                            if p == P::ListStyleImage {
                                list.extend_from_slice(&ids[from..]);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        ids.sort_unstable();
        ids.dedup();
        self.images.css_list.extend(list);
        let Some(b) = self.source.browser() else { return };
        for id in ids {
            if self.images.css_seen.len() >= MAX_PICTURES || !self.images.css_seen.insert(id) {
                continue;
            }
            let Some(raw) = bare_css::urls::get(id) else { continue };
            if crate::browser_web::is_blob_url(&raw) {
                // Read now: the page can revoke the URL once the load has started. A URL that is not in the store fails.
                match b.blob_bytes(&raw) {
                    Some(bytes) => self.images.css_queue.push_back((id, raw.to_string(), std::time::Instant::now(), Some(bytes))),
                    None => self.images.failed += 1,
                }
                continue;
            }
            let url = if raw.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) { Ok(raw.to_string()) } else { b.resolve_url(&raw) };
            if let Ok(url) = url {
                self.images.css_queue.push_back((id, url, std::time::Instant::now(), None));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_svg_picture_has_its_size_and_no_raster_until_its_pixels_are_read() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"12\"><rect width=\"12\" height=\"12\" fill=\"#f00\"/></svg>";
        let (w, h, px) = load(&mut Client::new(), &format!("data:image/svg+xml,{svg}"), None, &Arc::new(AtomicUsize::new(0)), None, false).expect("a picture");
        assert_eq!((w, h, px.is_ready()), (24, 12, false));
        let all = px.shared();
        assert_eq!((all.len(), all[5 * 24 + 3], all[5 * 24 + 20] >> 24, px.is_ready()), (288, 0xffff_0000, 0, true));
        // It holds no pixels, so it takes nothing of the budget of the page.
        let used = Arc::new(AtomicUsize::new(BUDGET - 8));
        assert!(load(&mut Client::new(), &format!("data:image/svg+xml,{svg}"), None, &used, None, false).is_some());
        assert_eq!(used.load(Ordering::Relaxed), BUDGET - 8);
        // A file that is not an SVG picture fails at once, as it did when the raster was made at the load.
        assert!(load(&mut Client::new(), "data:image/svg+xml,<svg width=\"5000\" height=\"5\"></svg>", None, &Arc::new(AtomicUsize::new(0)), None, false).is_none());
    }
}
