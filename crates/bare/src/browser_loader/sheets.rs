//! Style sheet loading for a page session: the driver fetches the active style sheets of the document and supplies them to
//! `getComputedStyle` (`Browser::set_external_stylesheet`). Child of `browser_loader`: it is part of `Run`.
//!
//! When it runs (a driver boundary, never inside `getComputedStyle`, a getter or user JS)
//! - Before the first blocking script (`go_inner`), and in `resume` before the inputs.
//! - Before each parsed script, before each dynamic script and at the start of each round, if a task ran since the last
//!   pass (`feed_if_ran`). So a link that a script inserted, or whose `href`/`media`/`rel` it changed, or a `<base>` it changed,
//!   is loaded before the next script or timer. The engine does no network call in a script.
//!
//! A read before the pass: pending sheets (as Chrome shows, `docs/internal/resources.md#pending-style-sheets`)
//! - The first pass that ends `Ready` has every sheet of the parsed document. The driver then calls `Browser::set_pending_sheets(true)`.
//!   Chrome blocks a script on a parser-inserted sheet, and a pre-parsed document has them all before the first script, so that case needs
//!   no rule. Before that call a missing sheet still stops the page (`Fatal::Unsupported`).
//! - After it, a sheet that a script added (a `<link>`, an `@import` of a new `<style>`) and that is not supplied yet is "loading": it adds
//!   no rules, and a read in the same task, in a microtask or in a timer before the next pass sees the page without it. The `load` of
//!   the link runs after the supply, so a read in it sees the sheet.
//! - A link whose `href` changed keeps the sheet that it had until the new one is supplied. `style_availability` binds each link to
//!   its sheet at each pass for this. If that sheet is gone, or the link has a `media` text (it may have been off and just turned on, and
//!   Chrome had loaded it), the read still stops the page: bare does not fetch a sheet that its `media` turns off.
//! - A style preload (`preload.rs`) that loaded supplies its sheet under its `href` text before its `load` runs. A
//!   `<link rel=stylesheet>` for it, or the same link with `rel` changed, has the sheet at once, as in Chrome (the memory cache). The key is
//!   the exact `href` text: the same URL in another text is a new sheet that loads at the next pass.
//! - A pass asks the document (`Browser::style_availability`) which sheets it needs and the driver does not have: this reads
//!   the current DOM, so a node that was removed is never fetched, and a `media` that does not match is not fetched.
//!
//! What a pass does with a missing key (the exact `href` text of a link, or of an `@import` of a `<style>`)
//! - Resolves it against the document base (first good `<base href>`, else the page URL: `resources::document_base`).
//! - Fetches it with `resources::fetch` (the verified pipeline): 2xx, `text/css`, no content encoding, the caps of the
//!   page limits (one body at most 32 MiB, all text `max_total_bytes`, `max_fetches`, the page deadline), every redirect checked
//!   (http(s) only, never https to http). A page on https never asks for an `http:` sheet (mixed content): it fails the sheet.
//! - Reads its `@import`s (`cascade::imports`) and resolves each against the URL of the sheet that holds it. Imports come first,
//!   depth first, in the same layers as `main.rs` (`join_layer`). The flat parts go to the computed module under the raw key.
//! - A URL is fetched once per document: the text and the failures are cached by resolved URL. Each reference still gets its place
//!   in the cascade (parts are made for each key and each `@import`). A base change drops the keys whose URL changed.
//! - A sheet that genuinely failed (network, status, type, encoding, cut short, redirect, mixed content) is supplied as no
//!   rules, counted in `CssStats::failed`, named in a diagnostic (`style sheet failed: scheme://host:port/path: reason`) and the
//!   `<link>` gets an `error` event. A good one gets `load`. A good empty sheet is `CssStats::blank`, never a failure.
//!   An `@import` that failed adds no part. A cycle is cut (and counted), as the CSS standard says.
//! - Nothing that is a budget is an empty sheet: a time limit is `Stop::TimeBudget`, and a size, fetch, depth, parts or
//!   references cap is `Fatal::Limit("css-...")`. Both end the run for good: no JS and no I/O after them (the sticky fatal).
//!
//! Not done: `crossorigin`, `integrity`, `Link:` headers, `@import supports()`, a changed server text is not
//! fetched again in the same document (the cache is by URL), a sheet that a script reads before the first pass ends `Ready` (it stops the page).

use crate::eng::Eng;
use super::{EvTarget, Fatal, Flow, Run, Stop, WS, fatal_of, label};
use crate::browser_computed::{SheetPart, StyleAvailability, join_layer};
use crate::resources::{self, Expect, LoadError};
use bare_css::cascade;
use bare_html::dom::{NodeData, NodeId, SheetNode};
use bare_url::{Scheme, Url};
use bare_net::parallel::MAX_WORKERS;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

/// `@import` goes this deep (`main.rs` too). A deeper import is `Fatal::Limit("css-import-depth")`, not a silent cut.
const MAX_IMPORT_DEPTH: usize = 8;
/// `@import` rules that one supplied sheet reads, and the flat parts of it. Checked before the thing grows.
const MAX_IMPORT_REFS: usize = 256;
const MAX_PARTS: usize = 256;
/// One body, and the flat text of one supplied sheet. The computed module takes 32 MiB for a sheet and its key.
pub(super) const MAX_BODY: usize = 32 << 20;
const MAX_FLAT: usize = MAX_BODY - (64 << 10);
/// Passes of one boundary. Each supplies at least one new key, so this is a bound on keys, not a loop guard against a bug.
const MAX_PASSES: usize = 64;

/// What the driver did for style sheets in this document (all runs and resumes). `fetches` and `bytes` are also counted in
/// `PageResult::fetches` and `bytes`: one budget. A failed sheet and a good empty one are different counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CssStats {
    /// Requests sent for style sheets (a failure counts, a cache hit does not).
    pub fetches: usize,
    /// Bytes of decoded sheet text kept.
    pub bytes: usize,
    /// Sheets that came back good (blank ones too).
    pub loaded: usize,
    /// Of `loaded`: no rules, only space and comments. This is a real sheet, not a failure.
    pub blank: usize,
    /// Sheets that genuinely failed (supplied as no rules).
    pub failed: usize,
    /// `@import` cycles that were cut.
    pub cycles: usize,
    /// Keys supplied to `getComputedStyle` (a failed sheet is one too: no rules).
    pub supplied: usize,
    /// Boundary passes that read the document.
    pub feeds: usize,
}

type Fetched = Result<(Rc<Url>, Rc<String>), String>;

#[derive(Default)]
pub(crate) struct Sheets {
    pub(super) stats: CssStats,
    /// Resolved URL to the text, or why it failed. A failure is not tried again.
    fetched: HashMap<String, Fetched>,
    /// Bytes of text in `fetched`: part of the total cap, with the scripts that are kept.
    pub(super) retained: usize,
    /// Raw key to the URL that it was supplied for.
    supplied: HashMap<String, String>,
    base: Option<String>,
    /// `tasks` of the run at the last pass: a pass is skipped when no task ran since.
    fed_tasks: usize,
    /// What a finished pass saw: the stamp that `still` compares. A task that leaves it as it is does not start another pass.
    fed_stamp: Option<(Stamp, String)>,
    /// The same for a pass that ended with downloads on their way (live), and their keys in `Net::waits`.
    held: Option<(Stamp, String, Vec<String>)>,
    /// `(link, url)` pairs that got their `load` or `error`.
    notified: HashSet<(NodeId, String)>,
}

/// What a pass reads, apart from the page URL: the style sources of the tree (`Document::sheet_nodes` and `sheet_revision`), the CSSOM edits
/// and supplied sheets (`sheet_gen`), the downloads, the viewport and the media features. A change of the document that touches none of
/// them (a class, a text, a `data-` attribute, a plain node that comes in or goes out) leaves it as it is.
#[derive(PartialEq)]
pub(super) struct Stamp {
    sources: Rc<[SheetNode]>,
    rev: u64,
    sheets: u64,
    fetched: usize,
    window: (u32, u32, u64),
}

pub(super) fn limit(what: &str) -> Stop {
    Stop::Fatal(Fatal::Limit(what.to_string()))
}

/// Only space and comments (`/* ... */`): a good sheet with no rules.
fn no_rules(text: &str) -> bool {
    let mut rest = text;
    loop {
        rest = rest.trim_start();
        match rest.strip_prefix("/*") {
            None => return rest.is_empty(),
            Some(after) => match after.split_once("*/") {
                Some((_, tail)) => rest = tail,
                None => return true,
            },
        }
    }
}

/// A failure, as text for a diagnostic. A network error is a fixed label (its text can name a host or an address).
fn why(e: &LoadError) -> String {
    match e {
        LoadError::Network(_) => "network error".into(),
        LoadError::Mime(_) => "content type is not text/css".into(),
        LoadError::Encoding(_) => "content encoding is not supported".into(),
        e => e.to_string(),
    }
}

impl<E: Eng> Run<'_, E> {
    /// A pass if a task ran since the last one.
    pub(super) fn feed_if_ran(&mut self) -> Flow {
        if self.res.tasks != self.dom.scripts.sheets.borrow().fed_tasks && !self.still() {
            self.feed_styles()?;
        }
        Ok(())
    }

    /// The pass at the start of a turn. It is skipped when the last pass left no download open and `still` holds: a page with an open
    /// request or a child page turns many times in a second, and a pass copies the text of every sheet.
    pub(super) fn feed_turn(&mut self) -> Flow {
        if self.net.waits.is_empty() && self.still() { Ok(()) } else { self.feed_styles() }
    }

    /// The tree, the downloads, the viewport, the media features and the page URL are the same as at the end of the last finished pass.
    /// Then a pass would find the same links, the same base and the same sheets: it would only walk the tree again.
    /// The URL is read last: it costs a string, and most checks end before it.
    fn still(&self) -> bool {
        let s = self.dom.scripts.sheets.borrow();
        let Some((was, url)) = &s.fed_stamp else { return false };
        *was == self.stamp(&s) && self.b.document_url().as_ref() == Some(url)
    }

    /// Would a pass find what the last one found, and wait for the same downloads? None of them has ended, so it would only read every sheet again:
    /// a page that waits for a sheet turns many times.
    fn held(&mut self) -> bool {
        let mut s = self.dom.scripts.sheets.borrow_mut();
        let Some((was, url, keys)) = &s.held else { return false };
        if keys.iter().any(|k| self.net.started.get(k).is_none_or(|t| t.done())) || *was != self.stamp(&s) || self.b.document_url().as_ref() != Some(url) {
            return false;
        }
        self.net.waits.clone_from(keys);
        s.fed_tasks = self.res.tasks;
        true
    }

    fn stamp(&self, s: &Sheets) -> Stamp {
        let vp = self.dom.plat.s.borrow().viewport;
        let doc = self.dom.doc.borrow();
        Stamp {
            sources: doc.sheet_nodes(),
            rev: doc.sheet_revision(),
            sheets: self.dom.computed.sheet_gen.get(),
            fetched: s.fetched.len(),
            window: (vp.0.to_bits(), vp.1.to_bits(), bare_css::at_rules::prefs().key()),
        }
    }

    /// One pass: supply every active sheet that the document needs. See the module comment.
    pub(super) fn feed_styles(&mut self) -> Flow {
        self.budget()?;
        if self.held() {
            return Ok(());
        }
        let doc_url = self.b.document_url();
        let page = doc_url.as_deref().and_then(|u| crate::browser_doc_url::doc_url(u).ok());
        let Some(page) = page else { return Ok(()) };
        let base = resources::document_base(&self.dom.doc.borrow(), &page).unwrap_or(page);
        // Live: each pass asks again for the downloads that it waits for, so a link that is gone is not waited for.
        self.net.waits.clear();
        {
            let mut s = self.dom.scripts.sheets.borrow_mut();
            s.stats.feeds += 1;
            s.fed_tasks = self.res.tasks;
            (s.fed_stamp, s.held) = (None, None);
            let now = base.to_string();
            if s.base.as_deref() != Some(&now) {
                // A key whose text now means another URL must be fetched again (from the cache, if the URL is known).
                let stale: Vec<String> = s.supplied.iter().filter(|(raw, url)| base.join(raw.trim_matches(WS)).map(|u| u.to_string()).ok().as_ref() != Some(*url)).map(|(raw, _)| raw.clone()).collect();
                for raw in stale {
                    s.supplied.remove(&raw);
                    self.b.remove_external_stylesheet(&raw);
                }
                s.base = Some(now);
            }
        }
        for _ in 0..MAX_PASSES {
            let fired = self.feed_preloads(&base)?;
            let missing = match self.b.style_availability() {
                Ok(StyleAvailability::Ready) => {
                    // Every sheet of the parsed document is in. A sheet that a script adds from now on loads after its task.
                    self.b.set_pending_sheets(true);
                    let (before, known) = {
                        let s = self.dom.scripts.sheets.borrow();
                        (s.notified.len(), s.supplied.iter().map(|(raw, url)| (raw.clone(), url.clone(), s.fetched.get(url).is_some_and(Result::is_ok))).collect::<Vec<_>>())
                    };
                    for (raw, url, ok) in known { self.tell_links(&raw, &url, ok)?; }
                    if fired || self.dom.scripts.sheets.borrow().notified.len() != before { continue; }
                    let mut s = self.dom.scripts.sheets.borrow_mut();
                    s.fed_stamp = doc_url.map(|u| (self.stamp(&s), u));
                    return Ok(());
                },
                Ok(StyleAvailability::MissingExternal { hrefs, .. }) => hrefs,
                // Discovery errors stop the driver before any later JavaScript or I/O.
                Err(e) => return Err(fatal_of(e)),
            };
            let (waits, supplied) = (self.net.waits.len(), self.dom.scripts.sheets.borrow().stats.supplied);
            for raw in missing {
                self.supply(&raw, &base)?;
            }
            // Live: the sheets that are left are on their way. A later turn supplies them.
            if self.net.waits.len() != waits && self.dom.scripts.sheets.borrow().stats.supplied == supplied {
                let mut s = self.dom.scripts.sheets.borrow_mut();
                s.held = doc_url.map(|u| (self.stamp(&s), u, self.net.waits.clone()));
                return Ok(());
            }
        }
        Err(limit("css-passes"))
    }

    /// Fetch and supply the sheet that `raw` names, then tell the `<link>` elements that wait for it.
    pub(super) fn supply(&mut self, raw: &str, base: &Url) -> Flow {
        let waits = self.net.waits.len();
        let (parts, url, top_ok) = match base.join(raw.trim_matches(WS)) {
            Err(_) => {
                self.sheet_failed(None, "the URL is not an http(s) URL".into());
                (Vec::new(), String::new(), false)
            }
            Ok(url) => {
                let key = url.to_string();
                match self.fetch_sheet(&url)? {
                    Err(_) => (Vec::new(), key, false),
                    Ok((final_url, text)) => {
                        let mut parts = Vec::new();
                        let mut state = Flat { path: vec![key.clone(), final_url.to_string()], refs: 0, bytes: 0 };
                        self.flatten(&final_url, &text, None, 0, &mut state, &mut parts)?;
                        (parts, key, true)
                    }
                }
            }
        };
        // Live: the sheet or one of its imports is on its way (`on_the_way`). It is supplied in a later turn.
        if self.net.waits.len() != waits {
            return Ok(());
        }
        self.budget()?;
        if let Err(e) = self.b.set_external_stylesheet(raw, parts) {
            return Err(fatal_of(e));
        }
        {
            let mut s = self.dom.scripts.sheets.borrow_mut();
            s.stats.supplied += 1;
            self.dom.forget_quiet();
            s.supplied.insert(raw.to_string(), url.clone());
        }
        self.tell_links(raw, &url, top_ok)
    }

    /// The text of `url`: from the cache, or from the network (counted, capped). `Ok(Err)` is a failed sheet, `Err` a stop.
    /// Live, a sheet that is on its way is `Ok(Err)` too, not cached and not counted: `Net::waits` grows, and the caller looks at it.
    pub(super) fn fetch_sheet(&mut self, url: &Url) -> Result<Fetched, Stop> {
        let key = url.to_string();
        if let Some(c) = self.dom.scripts.sheets.borrow().fetched.get(&key) {
            return Ok(c.clone());
        }
        self.budget()?;
        let fail = |run: &mut Self, reason: String| {
            run.sheet_failed(Some(url), reason.clone());
            run.dom.scripts.sheets.borrow_mut().fetched.insert(key.clone(), Err(reason.clone()));
            Ok(Err(reason))
        };
        if self.https_only && url.scheme == Scheme::Http {
            return fail(self, "insecure style sheet URL refused".into());
        }
        if self.res.fetches >= self.lim.resources.max_fetches {
            return Err(limit("css-fetches"));
        }
        if self.on_the_way(Expect::Style, url, MAX_BODY) {
            return Ok(Err(String::new()));
        }
        self.res.fetches += 1;
        self.dom.forget_quiet();
        self.dom.scripts.sheets.borrow_mut().stats.fetches += 1;
        let mut lim = self.lim.resources.clone();
        lim.max_resource_bytes = lim.max_resource_bytes.min(MAX_BODY);
        let retained = self.kept();
        let target = resources::Target { expect: Expect::Style, url: Url { scheme: url.scheme, host: url.host.clone(), port: url.port, path: url.path.clone() } };
        let fetched = self.net.fetch(&target, &lim, self.deadline, retained);
        self.prefetch();
        match fetched {
            Ok(r) => {
                let n = r.text.len();
                self.res.bytes += n;
                let mut s = self.dom.scripts.sheets.borrow_mut();
                s.stats.bytes += n;
                s.stats.loaded += 1;
                s.stats.blank += no_rules(&r.text) as usize;
                s.retained += n;
                let fetched = (Rc::new(r.url), Rc::new(r.text));
                s.fetched.insert(key, Ok(fetched.clone()));
                Ok(Ok(fetched))
            }
            Err(LoadError::TimedOut) => Err(Stop::TimeBudget),
            Err(LoadError::TooLarge) => Err(limit("css-resource-bytes")),
            Err(LoadError::TotalTooLarge) => Err(limit("css-total-bytes")),
            Err(e) => fail(self, why(&e)),
        }
    }

    /// Count a failed sheet and name it (origin and path only, never a query).
    fn sheet_failed(&mut self, url: Option<&Url>, reason: String) {
        self.dom.scripts.sheets.borrow_mut().stats.failed += 1;
        let what = url.map_or_else(|| "bad url".to_string(), label);
        self.diag(format!("style sheet failed: {what}: {reason}"));
    }

    /// The flat parts of the sheet `text` at `url`: its imports first, depth first, then the text. `layer` is the layer that
    /// this sheet is in, relative to the key that is supplied.
    fn flatten(&mut self, url: &Url, text: &str, layer: Option<String>, depth: usize, st: &mut Flat, parts: &mut Vec<SheetPart>) -> Flow {
        let has_import = text.as_bytes().windows(7).any(|w| w.eq_ignore_ascii_case(b"@import"));
        if has_import {
            if depth == 0 {
                self.warm_imports(url, text)?;
            }
            let vp = self.dom.plat.s.borrow().viewport;
            let imports = cascade::imports(&mut self.dom.doc.borrow_mut(), text, vp);
            if !imports.is_empty() && depth >= MAX_IMPORT_DEPTH {
                return Err(limit("css-import-depth"));
            }
            for imp in imports {
                st.refs += 1;
                if st.refs > MAX_IMPORT_REFS {
                    return Err(limit("css-import-references"));
                }
                let Ok(child) = url.join(imp.href.trim_matches(WS)) else {
                    self.sheet_failed(None, "the import URL is not an http(s) URL".into());
                    continue;
                };
                let key = child.to_string();
                if st.path.contains(&key) {
                    self.dom.scripts.sheets.borrow_mut().stats.cycles += 1;
                    self.diag(format!("style sheet import cycle cut: {}", label(&child)));
                    continue;
                }
                let Ok((final_url, body)) = self.fetch_sheet(&child)? else { continue };
                st.path.push(key);
                st.path.push(final_url.to_string());
                self.flatten(&final_url, &body, join_layer(layer.as_deref(), imp.layer.as_deref()), depth + 1, st, parts)?;
                st.path.pop();
                st.path.pop();
            }
        }
        st.bytes = st.bytes.saturating_add(text.len());
        if parts.len() >= MAX_PARTS {
            return Err(limit("css-parts"));
        }
        if st.bytes > MAX_FLAT {
            return Err(limit("css-flat-bytes"));
        }
        parts.push(SheetPart { text: Rc::new(absolute_urls(text, url).into_owned()), layer });
        Ok(())
    }

    /// Download the `@import` tree of the sheet `text` at `url` before `flatten` reads it, once the server is slow (`Client::parallel_pays`).
    /// Breadth first: up to `WINDOW` sheets of the queue download together, and the imports of a sheet join the queue when its text is
    /// taken. The texts land in the `fetched` cache, so `flatten` (which keeps the import order, the layers, the cycle cut and the depth
    /// limit) finds each one there. A URL that is cached or queued is not asked again, so a cycle ends here. A failure is cached.
    fn warm_imports(&mut self, url: &Url, text: &str) -> Flow {
        let has = |t: &str| t.as_bytes().windows(7).any(|w| w.eq_ignore_ascii_case(b"@import"));
        if !self.net.client.parallel_pays() {
            return Ok(());
        }
        let vp = self.dom.plat.s.borrow().viewport;
        let mut lim = self.lim.resources.clone();
        lim.max_resource_bytes = lim.max_resource_bytes.min(MAX_BODY);
        let (mut queue, mut seen, mut refs) = (VecDeque::new(), HashSet::new(), 0);
        let mut enqueue = |run: &mut Self, base: &Url, text: &str, depth: usize, queue: &mut VecDeque<(Url, usize)>| {
            if depth >= MAX_IMPORT_DEPTH || !has(text) {
                return;
            }
            for imp in cascade::imports(&mut run.dom.doc.borrow_mut(), text, vp) {
                refs += 1;
                if let Ok(child) = base.join(imp.href.trim_matches(WS))
                    && refs <= MAX_IMPORT_REFS
                    && !run.dom.scripts.sheets.borrow().fetched.contains_key(&child.to_string())
                    && seen.insert(child.to_string())
                {
                    queue.push_back((child, depth + 1));
                }
            }
        };
        enqueue(self, url, text, 0, &mut queue);
        while let Some((child, depth)) = queue.pop_front() {
            let kept = self.kept();
            for u in std::iter::once(&child).chain(queue.iter().map(|(u, _)| u)).take(MAX_WORKERS) {
                if !(self.https_only && u.scheme == Scheme::Http) && self.res.fetches + self.net.started.len() < lim.max_fetches {
                    self.net.start(Expect::Style, u, &lim, self.deadline, kept);
                }
            }
            if let Ok((final_url, body)) = self.fetch_sheet(&child)? {
                enqueue(self, &final_url, &body, depth, &mut queue);
            }
        }
        Ok(())
    }

    /// `load` or `error` for each `<link rel=stylesheet href=raw>` in the tree that has not had one for this URL.
    fn tell_links(&mut self, raw: &str, url: &str, ok: bool) -> Flow {
        let nodes = {
            let doc = self.dom.doc.borrow();
            let (link, rel, href, media, disabled) = (doc.find_atom("link"), doc.find_atom("rel"), doc.find_atom("href"), doc.find_atom("media"), doc.find_atom("disabled"));
            let vp = self.dom.plat.s.borrow().viewport;
            let mut out = Vec::new();
            for s in doc.sheet_nodes().iter().filter(|s| s.html) {
                let n = s.node;
                let NodeData::Element { name, .. } = *doc.data(n) else { continue };
                let attr = |a: Option<bare_html::dom::Atom>| a.and_then(|a| doc.attr(n, a));
                if Some(name) == link && attr(href) == Some(raw) {
                    let is = |w: &str| attr(rel).is_some_and(|r| r.split_ascii_whitespace().any(|x| x.eq_ignore_ascii_case(w)));
                    if is("stylesheet") && !is("alternate") && attr(disabled).is_none() && attr(media).is_none_or(|m| bare_css::at_rules::media_matches(m, vp)) {
                        out.push(n);
                    }
                }
            }
            out
        };
        for n in nodes {
            if !self.dom.scripts.sheets.borrow_mut().notified.insert((n, url.to_string())) {
                continue;
            }
            self.fire(EvTarget::Node(n), if ok { "load" } else { "error" }, false)?;
            self.after_js()?;
        }
        Ok(())
    }
}

/// The state of one flatten: the URLs on the path (for cycles), the `@import` rules read and the bytes kept.
struct Flat {
    path: Vec<String>,
    refs: usize,
    bytes: usize,
}

/// `text` with each `url(...)` that is not absolute made absolute against `base`, the address of the sheet. A picture in a style sheet is
/// relative to the sheet, and the sheet is joined with others after this, so the base would be lost. A `data:` URL, a fragment (`#a`), an
/// address that is absolute already and one that cannot be joined stay as they are. The text is not copied when nothing changes.
pub(crate) fn absolute_urls<'a>(text: &'a str, base: &Url) -> std::borrow::Cow<'a, str> {
    let b = text.as_bytes();
    let mut out: Option<String> = None;
    let (mut copied, mut i) = (0, 0);
    // `find` looks for the bracket with a fast search; a `(` that does not follow `url` is skipped.
    while let Some(k) = text.get(i..).and_then(|t| t.find('(')) {
        let open = i + k;
        i = open + 1;
        if open < 3 || !b[open - 3..open].eq_ignore_ascii_case(b"url") {
            continue;
        }
        let start = open - 3;
        // The address of an `@import` is joined by `flatten`, which reads the text before this call: it stays as it is.
        if bare_css::urls::follows_import(&text[..start]) {
            continue;
        }
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let quote = b.get(i).copied().filter(|q| matches!(q, b'"' | b'\''));
        let from = i + usize::from(quote.is_some());
        let mut end = from;
        while end < b.len() && b[end] != quote.unwrap_or(b')') && b[end] != b'\\' && (quote.is_some() || !b[end].is_ascii_whitespace()) {
            end += 1;
        }
        // The closing quote, white space and the `)` after the address.
        let mut close = end + usize::from(quote.is_some());
        while close < b.len() && b[close].is_ascii_whitespace() {
            close += 1;
        }
        if end >= b.len() || b.get(close) != Some(&b')') || b[end] == b'\\' {
            continue;
        }
        let raw = text[from..end].trim();
        i = close + 1;
        if raw.is_empty() || raw.starts_with('#') || raw.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:")) {
            continue;
        }
        let Ok(joined) = base.join(raw) else { continue };
        let joined = joined.to_string();
        if joined == raw || joined.contains(['"', '\\', '\n', '\r']) {
            continue;
        }
        let o = out.get_or_insert_with(|| String::with_capacity(text.len() + 64));
        o.push_str(&text[copied..start]);
        o.push_str("url(\"");
        o.push_str(&joined);
        o.push_str("\")");
        copied = i;
    }
    match out {
        Some(mut o) => {
            o.push_str(&text[copied..]);
            o.into()
        }
        None => text.into(),
    }
}

impl Sheets {
    /// Forget the links that the reclaim freed.
    pub(super) fn forget(&mut self, gone: &dyn Fn(NodeId) -> bool) {
        self.notified.retain(|(n, _)| !gone(*n));
    }
}
