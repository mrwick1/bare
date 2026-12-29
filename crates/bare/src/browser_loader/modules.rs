//! Module scripts for a page session. Child of `browser_loader`: it is part of `Run`.
//!
//! What runs: `<script type=module>` (inline or `src`, from the parsed page or added by a script) and `import()` (in classic scripts and
//! modules). The engine links and evaluates (`Engine::module_parse` and the calls after it); this file fetches, resolves and caches.
//!
//! Timing (`resources::discover` decides): a module script is deferred (it runs after the page is parsed, in document order with
//! the `defer` scripts, before `DOMContentLoaded`), or `async` (it runs in the async stage). `nomodule` does nothing on a module.
//! An inline module is not importable and has `import.meta.url` of the document.
//!
//! Graph: the module of a script and its static imports are fetched at the turn of the script, once for each URL in a document (the
//! result is kept in `Modules::ids`; a failure is not tried again). `gather` downloads the whole graph first: the imports of a file start as
//! soon as that file is here, so the wait is the longest chain of the graph, not the sum of its branches. The graphs of the module scripts
//! that follow in the document download at the same time (`plan_scripts`), and no script waits for a file of a later one.
//! A fetch is `Expect::Script` (2xx, JavaScript MIME type, size caps) and counts in the fetch and byte budgets. A text
//! that `<link rel=modulepreload>` fetched is used first. Fetching blocks the page thread, as it does for a classic script, so no
//! module fetch is ever pending outside a task: the page cannot settle while one runs.
//!
//! Specifiers: `/x`, `./x`, `../x` and absolute URLs resolve against the URL of the importing module (the document base for an
//! inline module or `import()` in a classic script). Anything else is a bare specifier: a `TypeError` unless an import map maps it.
//! `<script type=importmap>` (inline only) is read once, at the first resolution: `imports` and `scopes`, with the longest-key rule
//! and `/` prefix keys. A later map is ignored (HTML does the same after the first module load). Not done: `integrity`, `crossorigin`,
//! `src` of an import map, `import(x, { with })` (the engine ignores the options), JSON and CSS modules, worker modules.
//!
//! Outcomes of a module script element:
//! - the module cannot be fetched (the file or a dependency: network, status, MIME, size): an `error` event at the element and a
//!   diagnostic; nothing runs.
//! - a syntax error, a bad specifier or a link error: the exception is reported (`window.onerror`) and the script has no effect, and
//!   an external script still gets `load`.
//! - the module throws, or its top-level `await` rejects (maybe in a later task): the exception is reported. The report comes when
//!   the promise of the evaluation is seen rejected, at the next checkpoint.
//! - the module runs: an external script gets `load` when its evaluation has started.
//!
//! `import()`: the engine queues the call; `after_js` (every microtask checkpoint) answers it: load the graph, link, evaluate, and settle
//! the promise with the namespace. A fetch or resolution failure rejects with a `TypeError`, a syntax error with a `SyntaxError`.

use crate::eng::{Eng, Fault, Ops, PState, Val};
use super::{EvTarget, Flow, Net, Run, Stop, WS, download, label};
use crate::resources::{self, Expect, JS_TYPES, Source, Target};
use bare_html::dom::NodeId;
use bare_js_api::Persistent;
use bare_net::parallel::Task;
use bare_url::Url;
use std::collections::{HashMap, HashSet, VecDeque};

/// The depth of a chain of imports that the loader follows (it recurses on the page thread).
const MAX_DEPTH: u32 = 128;

/// Module state of one document.
#[derive(Default)]
pub(crate) struct Modules {
    /// Resolved URL to a module that `gather` parsed and that no graph has taken yet, or to its syntax error.
    /// An inline script of the document has its label as the key.
    ready: HashMap<String, Result<u32, Persistent>>,
    /// The files that `gather` left for the next call: the graphs of the module scripts after the one that waited.
    later: Vec<(Url, u32)>,
    /// The external module scripts of the document that did not run yet: URL to the index in `Run::cache`. `None`: not looked for (`plan_scripts`).
    scripts: Option<HashMap<String, usize>>,
    /// Resolved URL to the module id of the engine, for the modules whose graph loaded.
    ids: HashMap<String, u32>,
    /// Resolved URL to why its fetch failed.
    failed: HashMap<String, String>,
    /// `None` until the first resolution.
    map: Option<ImportMap>,
    /// Promises of module evaluations that are not seen settled yet, with the label of the script.
    evals: Vec<(Persistent, String)>,
    /// Script elements that a script added with `type=module`.
    pub(super) nodes: HashSet<NodeId>,
}

/// One import of a module: a URL to download, or a `data:` URL that holds its own text.
enum Dep {
    Url(Url),
    Data(String),
}

/// Is `spec` a `data:` URL (any case)?
fn is_data(spec: &str) -> bool {
    spec.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:"))
}

/// Why a graph did not load.
pub(super) enum Load<E: Eng> {
    /// A download failed: the element gets `error`.
    Net(String),
    /// A syntax error or a bad specifier: reported as an exception. The value is held until it is reported or rejects an `import()`.
    Throw(Persistent),
    Fatal(Fault<E>),
}

// ------------------------------------------------------------------------------------------- import maps

#[derive(Default)]
struct ImportMap {
    imports: Vec<(String, Option<String>)>,
    /// (resolved scope prefix, entries), the longest prefix first.
    #[allow(clippy::type_complexity)] // A one-off tuple: a named alias would add nothing.
    scopes: Vec<(String, Vec<(String, Option<String>)>)>,
}

enum Json {
    Obj(Vec<(String, Json)>),
    Str(String),
    Other,
}

/// A small JSON reader: objects and strings are kept, any other value is `Other`. `None`: not JSON.
fn json(s: &str) -> Option<Json> {
    let b = s.as_bytes();
    let mut i = 0;
    let v = json_value(s, b, &mut i, 0)?;
    skip_ws(b, &mut i);
    (i == b.len()).then_some(v)
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && matches!(b[*i], b' ' | b'\t' | b'\n' | b'\r') {
        *i += 1;
    }
}

fn json_value(s: &str, b: &[u8], i: &mut usize, depth: u32) -> Option<Json> {
    if depth > 32 {
        return None;
    }
    skip_ws(b, i);
    match *b.get(*i)? {
        b'{' => {
            *i += 1;
            let mut out = Vec::new();
            skip_ws(b, i);
            if b.get(*i) == Some(&b'}') {
                *i += 1;
                return Some(Json::Obj(out));
            }
            loop {
                skip_ws(b, i);
                let Json::Str(k) = json_value(s, b, i, depth + 1)? else { return None };
                skip_ws(b, i);
                if b.get(*i) != Some(&b':') {
                    return None;
                }
                *i += 1;
                out.push((k, json_value(s, b, i, depth + 1)?));
                skip_ws(b, i);
                match b.get(*i)? {
                    b',' => *i += 1,
                    b'}' => {
                        *i += 1;
                        return Some(Json::Obj(out));
                    }
                    _ => return None,
                }
            }
        }
        b'[' => {
            *i += 1;
            skip_ws(b, i);
            if b.get(*i) == Some(&b']') {
                *i += 1;
                return Some(Json::Other);
            }
            loop {
                json_value(s, b, i, depth + 1)?;
                skip_ws(b, i);
                match b.get(*i)? {
                    b',' => *i += 1,
                    b']' => {
                        *i += 1;
                        return Some(Json::Other);
                    }
                    _ => return None,
                }
            }
        }
        b'"' => {
            *i += 1;
            let mut out = String::new();
            loop {
                let c = s[*i..].chars().next()?;
                *i += c.len_utf8();
                match c {
                    '"' => return Some(Json::Str(out)),
                    '\\' => {
                        let e = s[*i..].chars().next()?;
                        *i += e.len_utf8();
                        match e {
                            '"' | '\\' | '/' => out.push(e),
                            'b' => out.push('\u{8}'),
                            'f' => out.push('\u{c}'),
                            'n' => out.push('\n'),
                            'r' => out.push('\r'),
                            't' => out.push('\t'),
                            'u' => {
                                let hex = s.get(*i..*i + 4)?;
                                let n = u32::from_str_radix(hex, 16).ok()?;
                                *i += 4;
                                out.push(char::from_u32(n).unwrap_or(char::REPLACEMENT_CHARACTER));
                            }
                            _ => return None,
                        }
                    }
                    c if (c as u32) < 0x20 => return None,
                    c => out.push(c),
                }
            }
        }
        _ => {
            // A number, `true`, `false` or `null`.
            let start = *i;
            while *i < b.len() && !matches!(b[*i], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                *i += 1;
            }
            let t = &s[start..*i];
            (matches!(t, "true" | "false" | "null") || t.parse::<f64>().is_ok()).then_some(Json::Other)
        }
    }
}

/// `spec` as a URL when it starts with `/`, `./` or `../`, or is absolute.
fn url_like(spec: &str, base: &Url) -> Option<Url> {
    if spec.starts_with('/') || spec.starts_with("./") || spec.starts_with("../") {
        return base.join(spec).ok();
    }
    Url::parse(spec).ok()
}

/// The entries of an `imports` object: keys normalized as URLs when they are URL-like, values resolved against `base`. A value that is
/// not a good URL (or a prefix value that lacks the final `/`) is `None`: the key is blocked.
fn map_entries(obj: &[(String, Json)], base: &Url) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for (k, v) in obj {
        if k.is_empty() {
            continue;
        }
        let key = url_like(k, base).map_or_else(|| k.clone(), |u| u.to_string());
        let val = match v {
            Json::Str(s) => url_like(s, base).map(|u| u.to_string()).filter(|u| !key.ends_with('/') || u.ends_with('/')),
            _ => None,
        };
        if !out.iter().any(|(k2, _)| *k2 == key) {
            out.push((key, val));
        }
    }
    // Longest first: a longer prefix key wins over a shorter one.
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

impl ImportMap {
    /// Add the map in `text` (the later map never replaces a key that is set). A map that is not valid is skipped.
    fn add(&mut self, text: &str, base: &Url) -> bool {
        let Some(Json::Obj(top)) = json(text) else { return false };
        for (k, v) in &top {
            match (k.as_str(), v) {
                ("imports", Json::Obj(o)) => {
                    for e in map_entries(o, base) {
                        if !self.imports.iter().any(|(k2, _)| *k2 == e.0) {
                            self.imports.push(e);
                        }
                    }
                    self.imports.sort_by(|a, b| b.0.cmp(&a.0));
                }
                ("scopes", Json::Obj(o)) => {
                    for (prefix, entries) in o {
                        let Json::Obj(entries) = entries else { continue };
                        let Some(p) = url_like(prefix, base).map(|u| u.to_string()) else { continue };
                        let mut new = map_entries(entries, base);
                        match self.scopes.iter_mut().find(|(p2, _)| *p2 == p) {
                            Some((_, old)) => {
                                new.retain(|(k, _)| !old.iter().any(|(k2, _)| k2 == k));
                                old.extend(new);
                                old.sort_by(|a, b| b.0.cmp(&a.0));
                            }
                            None => self.scopes.push((p, new)),
                        }
                    }
                    self.scopes.sort_by(|a, b| b.0.cmp(&a.0));
                }
                _ => {}
            }
        }
        true
    }
}

/// The URL that `entries` give for `key`: `Some(Ok(url))`, `Some(Err(()))` for a blocked key, `None` for no match.
fn lookup(entries: &[(String, Option<String>)], key: &str) -> Option<Result<String, ()>> {
    for (k, v) in entries {
        if k == key {
            return Some(v.clone().ok_or(()));
        }
        if k.ends_with('/') && key.starts_with(k.as_str()) {
            return Some(match v {
                Some(v) => Ok(format!("{v}{}", &key[k.len()..])),
                None => Err(()),
            });
        }
    }
    None
}

impl Modules {
    /// Has the module at `url` been fetched, and was it good?
    pub(super) fn fetched(&self, url: &str) -> Option<bool> {
        if self.ids.contains_key(url) { Some(true) } else { self.failed.contains_key(url).then_some(false) }
    }

    /// The URL for `spec` imported by the module at `referrer`, by the import map.
    fn resolve(&self, spec: &str, referrer: &Url) -> Result<Url, String> {
        let as_url = url_like(spec, referrer);
        let key = as_url.as_ref().map_or_else(|| spec.to_string(), |u| u.to_string());
        let from = referrer.to_string();
        let mut hit = None;
        if let Some(map) = &self.map {
            for (prefix, entries) in &map.scopes {
                if from == *prefix || (prefix.ends_with('/') && from.starts_with(prefix.as_str())) {
                    hit = lookup(entries, &key);
                    if hit.is_some() {
                        break;
                    }
                }
            }
            if hit.is_none() {
                hit = lookup(&map.imports, &key);
            }
        }
        match hit {
            Some(Ok(u)) => Url::parse(&u),
            Some(Err(())) => Err(format!("Failed to resolve module specifier \"{spec}\". The import map blocks it.")),
            None => as_url.ok_or_else(|| format!("Failed to resolve module specifier \"{spec}\". Relative references must start with either \"/\", \"./\", or \"../\".")),
        }
    }
}

// ------------------------------------------------------------------------------------------- the loader

/// The label of the inline module script `n` of the document.
pub(super) fn inline_label(n: usize) -> String {
    format!("inline module #{n}")
}

fn copy(u: &Url) -> Url {
    Url { scheme: u.scheme, host: u.host.clone(), port: u.port, path: u.path.clone() }
}

impl<E: Eng> Run<'_, E> {
    /// The base URL of the document: where an inline module and `import()` in a classic script resolve from.
    pub(super) fn doc_base(&self) -> Option<Url> {
        crate::browser_elements::base(&self.dom).map(|b| b.u)
    }

    /// Read the import maps of the document, once, at the first resolution.
    fn ensure_map(&mut self, base: &Url) {
        if self.dom.scripts.modules.borrow().map.is_some() {
            return;
        }
        let mut map = ImportMap::default();
        let texts: Vec<String> = {
            let doc = self.dom.doc.borrow();
            let (script, typ) = (doc.find_atom("script"), doc.find_atom("type"));
            let mut out = Vec::new();
            let mut stack = vec![doc.root()];
            while let Some(n) = stack.pop() {
                if let bare_html::dom::NodeData::Element { name, .. } = *doc.data(n)
                    && Some(name) == script
                    && !doc.is_foreign(n)
                    && typ.and_then(|t| doc.attr(n, t)).is_some_and(|t| t.trim_matches(WS).eq_ignore_ascii_case("importmap"))
                    && doc.find_atom("src").and_then(|a| doc.attr(n, a)).is_none()
                {
                    out.push(resources::inline_source(&doc, n).into_owned());
                }
                let mut c = doc.last_child(n);
                while let Some(k) = c {
                    stack.push(k);
                    c = doc.prev_sibling(k);
                }
            }
            out
        };
        for t in texts {
            if !map.add(&t, base) {
                self.diag("import map is not valid JSON: ignored".into());
            }
        }
        self.dom.scripts.modules.borrow_mut().map = Some(map);
    }

    /// A `TypeError` object (the value to throw).
    fn type_error_value(&mut self, msg: &str) -> Persistent {
        let v = match self.b.it.type_error_o(msg) {
            Fault::Throw(v) => v,
            _ => E::undef(),
        };
        self.b.it.persist_value(v)
    }

    fn resolve_spec(&mut self, spec: &str, referrer: &Url) -> Result<Url, Load<E>> {
        self.ensure_map(referrer);
        let r = self.dom.scripts.modules.borrow().resolve(spec, referrer);
        r.map_err(|m| Load::Throw(self.type_error_value(&m)))
    }

    /// The text of the module at `url`: a `modulepreload` result, else a download. A failure is kept.
    fn module_text(&mut self, url: &Url) -> Result<String, String> {
        let key = url.to_string();
        if let Some(why) = self.dom.scripts.modules.borrow().failed.get(&key) {
            return Err(why.clone());
        }
        let preloaded = if self.net.client.has_embedder_policy() { None }
            else { self.dom.scripts.preloads.borrow_mut().take_script(url) };
        let r = match preloaded {
            Some(r) => r,
            None => {
                let kept = self.kept();
                let target = Target { expect: Expect::Module, url: copy(url) };
                let r = download(&mut self.net, self.https_only, &self.lim, self.deadline, kept, &mut self.res, &target);
                // A slot of the window is free: the next module of the page's `modulepreload` links starts.
                self.prefetch();
                r
            }
        };
        // Name the module: an import graph fails as a whole, and the caller names only its root.
        let r = r.map_err(|why| format!("{}: {why}", label(url)));
        if let Err(why) = &r {
            self.dom.scripts.modules.borrow_mut().failed.insert(key, why.clone());
        }
        r
    }

    /// Load the module at `url` and everything it imports. `text` is the source when the caller has downloaded it. On an error the
    /// modules that this call made are forgotten, so that no module with a missing import stays in the cache.
    pub(super) fn load_graph(&mut self, url: &Url, text: Option<String>) -> Result<u32, Load<E>> {
        let mut made = Vec::new();
        let r = self.load_rec(url, text, 0, &mut made);
        if r.is_err() {
            let mut m = self.dom.scripts.modules.borrow_mut();
            for k in made {
                m.ids.remove(&k);
            }
        }
        r
    }

    /// An inline module: parsed with the document URL, not cached by URL.
    fn load_inline(&mut self, base: &Url, text: &str, what: &str) -> Result<u32, Load<E>> {
        let mut made = Vec::new();
        let ready = self.dom.scripts.modules.borrow_mut().ready.remove(what);
        let id = match ready {
            Some(r) => r.map_err(Load::Throw)?,
            None => self.parse_module(text, &base.to_string())?,
        };
        let r = self.load_deps(id, base, 0, false, &mut made).map(|()| id);
        if r.is_err() {
            let mut m = self.dom.scripts.modules.borrow_mut();
            for k in made {
                m.ids.remove(&k);
            }
        }
        r
    }

    fn load_rec(&mut self, url: &Url, text: Option<String>, depth: u32, made: &mut Vec<String>) -> Result<u32, Load<E>> {
        let key = url.to_string();
        if let Some(&id) = self.dom.scripts.modules.borrow().ids.get(&key) {
            return Ok(id);
        }
        if depth > MAX_DEPTH {
            return Err(Load::Net(format!("module graph deeper than {MAX_DEPTH}")));
        }
        let ready = self.dom.scripts.modules.borrow_mut().ready.remove(&key);
        // `gather` got the files of a module that it parsed. Only the root of a graph can still wait for some.
        let whole = ready.is_some() && depth > 0;
        let id = match ready {
            Some(r) => r.map_err(Load::Throw)?,
            None => {
                let text = text.map_or_else(|| self.module_text(url), Ok).map_err(Load::Net)?;
                self.parse_module(&text, &key)?
            }
        };
        self.dom.scripts.modules.borrow_mut().ids.insert(key.clone(), id);
        made.push(key);
        self.load_deps(id, url, depth, whole, made)?;
        Ok(id)
    }

    fn parse_module(&mut self, text: &str, url: &str) -> Result<u32, Load<E>> {
        self.b.it.module_parse_o(text, url).map_err(|e| match e {
            Fault::Throw(v) => Load::Throw(self.b.it.persist_value(v)),
            e => Load::Fatal(e),
        })
    }

    /// The first module script of the document runs (`node`): the graphs of the ones after it start now, not each at its turn. They wait in
    /// `Modules::later` for the next `gather`.
    pub(super) fn plan_scripts(&mut self, node: NodeId) -> Flow {
        if self.dom.scripts.modules.borrow().scripts.is_some() {
            return Ok(());
        }
        let (mut scripts, mut later) = (HashMap::new(), Vec::new());
        // The inline scripts have one base, and often the same imports.
        let (base, mut specs) = (self.doc_base(), HashSet::new());
        for p in self.items.clone() {
            match p.source {
                Source::External(t) if p.module && p.node != node && self.cache[t].is_none() => {
                    let url = &self.disc.targets[t].url;
                    if scripts.insert(url.to_string(), t).is_none() {
                        later.push((copy(url), 0));
                    }
                }
                Source::Inline if p.module && p.node != node => {
                    let Some(base) = &base else { continue };
                    let text = resources::inline_source(&self.dom.doc.borrow(), p.node).into_owned();
                    let parsed = match self.parse_module(&text, &base.to_string()) {
                        Ok(id) => {
                            for s in self.b.it.module_requests_o(id) {
                                if specs.insert(s.clone()) {
                                    later.extend(self.resolved(&[s], base).into_iter().map(|u| (u, 1)));
                                }
                            }
                            Ok(id)
                        }
                        Err(Load::Throw(v)) => Err(v),
                        Err(Load::Fatal(e)) => return Err(self.fatal(e, "module script")),
                        Err(Load::Net(_)) => continue,
                    };
                    self.dom.scripts.modules.borrow_mut().ready.insert(inline_label(p.n), parsed);
                }
                _ => {}
            }
        }
        let mut m = self.dom.scripts.modules.borrow_mut();
        (m.scripts, m.later) = (Some(scripts), later);
        Ok(())
    }

    /// The files that module `id` (at `url`) imports. One that does not resolve is not here: `load_deps` reports it.
    fn requests(&mut self, id: u32, url: &Url) -> Vec<Url> {
        let specs = self.b.it.module_requests_o(id);
        self.resolved(&specs, url)
    }

    fn resolved(&mut self, specs: &[String], url: &Url) -> Vec<Url> {
        self.ensure_map(url);
        let m = self.dom.scripts.modules.borrow();
        specs.iter().filter(|s| !is_data(s)).filter_map(|s| m.resolve(s, url).ok()).collect()
    }

    /// The text of a file of `gather`. A script of the document keeps it for its turn.
    fn graph_text(&mut self, url: &Url, key: &str) -> Result<String, String> {
        let t = self.dom.scripts.modules.borrow_mut().scripts.as_mut().and_then(|s| s.remove(key));
        let Some(t) = t.filter(|&t| self.cache.get(t).is_some_and(Option::is_none) && self.refs[t] > 0) else { return self.module_text(url) };
        let r = self.script_text(t, true);
        match &r {
            Ok(text) => self.retained += text.len(),
            Err(why) => {
                self.dom.scripts.modules.borrow_mut().failed.insert(key.to_string(), format!("{}: {why}", label(url)));
            }
        }
        self.cache[t] = Some(r.clone());
        r
    }

    /// Download and parse the modules at `urls`, and all that they import, for the `load_rec` that follows. The imports of a file start when it is
    /// here: they wait for no other branch. A failure is no result here: `load_rec` meets it again, in the order of the graph.
    /// The files of `Modules::later` download too, but the call does not wait for them.
    fn gather(&mut self, urls: Vec<Url>, depth: u32) -> Result<(), Load<E>> {
        let later = std::mem::take(&mut self.dom.scripts.modules.borrow_mut().later);
        if urls.is_empty() && later.is_empty() {
            return Ok(());
        }
        let mut todo: VecDeque<(Url, u32, bool)> = urls.into_iter().map(|u| (u, depth, true)).collect();
        todo.extend(later.into_iter().map(|(u, depth)| (u, depth, false)));
        // `want`: the files that this call waits for, and how many of them are not here.
        let (mut want, mut left, mut seen) = (HashSet::new(), 0usize, HashSet::new());
        // The files that wait for a start, the ones of `later` that do, and the ones on their way with their key in `Net::started`.
        let (mut queue, mut spare, mut flying) = (VecDeque::new(), VecDeque::new(), Vec::<(Url, u32, String)>::new());
        loop {
            while let Some((u, depth, wanted)) = todo.pop_front() {
                let key = u.to_string();
                if depth > MAX_DEPTH || wanted && !want.insert(key.clone()) {
                    continue;
                }
                let ready = {
                    let m = self.dom.scripts.modules.borrow();
                    if m.ids.contains_key(&key) || m.failed.contains_key(&key) {
                        continue;
                    }
                    m.ready.get(&key).map(|r| r.as_ref().ok().copied())
                };
                if let Some(id) = ready {
                    // It came for a later script. Its imports can be on their way.
                    if let Some(id) = id.filter(|_| wanted) {
                        todo.extend(self.requests(id, &u).into_iter().map(|u| (u, depth + 1, true)));
                    }
                    continue;
                }
                left += usize::from(wanted);
                if seen.insert(key.clone()) {
                    if wanted { queue.push_back((u, depth)) } else { spare.push_back((u, depth)) }
                } else if wanted && let Some(i) = spare.iter().position(|(s, _)| s.to_string() == key) {
                    queue.extend(spare.remove(i));
                }
            }
            let ends = bare_net::parallel::ends();
            let mut here = None;
            // One download alone gains nothing from a worker thread, while the server is quick.
            let together = queue.len() + spare.len() + flying.len() >= 2 || self.net.client.parallel_pays();
            while let Some((u, depth)) = queue.pop_front() {
                let has = self.dom.scripts.preloads.borrow().has_script(&u) || self.https_only && u.scheme == bare_url::Scheme::Http;
                let net_key = Net::key(Expect::Module, &u);
                if !has && together {
                    let kept = self.kept();
                    self.net.start(Expect::Module, &u, &self.lim.resources, self.deadline, kept);
                }
                if self.net.started.contains_key(&net_key) {
                    flying.push((u, depth, net_key));
                } else if has || flying.is_empty() {
                    here = Some((u, depth));
                    break;
                } else {
                    // The window is full.
                    queue.push_front((u, depth));
                    break;
                }
            }
            // The later scripts leave half of the window to the files that a script waits for.
            while here.is_none() && queue.is_empty() && together && let Some((u, depth)) = spare.pop_front() {
                let net_key = Net::key(Expect::Module, &u);
                if self.dom.scripts.preloads.borrow().has_script(&u) {
                    here = Some((u, depth));
                    break;
                }
                if self.net.started.len() < super::WINDOW / 2 && !(self.https_only && u.scheme == bare_url::Scheme::Http) {
                    let kept = self.kept();
                    self.net.start(Expect::Module, &u, &self.lim.resources, self.deadline, kept);
                }
                if !self.net.started.contains_key(&net_key) {
                    spare.push_front((u, depth));
                    break;
                }
                flying.push((u, depth, net_key));
            }
            if left == 0 && here.is_none() {
                let rest = flying.into_iter().map(|(u, depth, _)| (u, depth)).chain(spare);
                self.dom.scripts.modules.borrow_mut().later = rest.collect();
                return Ok(());
            }
            let (url, depth) = match here {
                Some(h) => h,
                None if flying.is_empty() => return Ok(()),
                None => {
                    let done = flying.iter().position(|(_, _, k)| self.net.started.get(k).is_none_or(Task::done));
                    // On the virtual clock the first one that the call waits for: only a wait for it moves the clock.
                    match done.or_else(|| bare_net::vclock::on().then(|| flying.iter().position(|(u, ..)| want.contains(&u.to_string())).unwrap_or(0))) {
                        Some(i) => {
                            let (u, depth, _) = flying.remove(i);
                            (u, depth)
                        }
                        None if bare_net::trace::blocked(|| bare_net::parallel::wait_end(ends, self.deadline)) => continue,
                        None => return Ok(()),
                    }
                }
            };
            let key = url.to_string();
            let wanted = want.contains(&key);
            left -= usize::from(wanted);
            let Ok(text) = self.graph_text(&url, &key) else { continue };
            let parsed = match self.parse_module(&text, &key) {
                Ok(id) => {
                    todo.extend(self.requests(id, &url).into_iter().map(|u| (u, depth + 1, wanted)));
                    Ok(id)
                }
                Err(Load::Throw(v)) => Err(v),
                Err(e) => return Err(e),
            };
            self.dom.scripts.modules.borrow_mut().ready.insert(key, parsed);
        }
    }

    /// The module of a `data:` URL: its text is in the URL, so there is no download. Cached by the URL text, like any module. Its own
    /// imports resolve against the document URL (a `data:` base has no path: a relative import is a `TypeError` in a browser; here it
    /// reads the document directory).
    #[cold]
    #[inline(never)]
    fn load_data(&mut self, spec: &str, depth: u32, made: &mut Vec<String>) -> Result<u32, Load<E>> {
        if let Some(&id) = self.dom.scripts.modules.borrow().ids.get(spec) {
            return Ok(id);
        }
        if depth > MAX_DEPTH {
            return Err(Load::Net(format!("module graph deeper than {MAX_DEPTH}")));
        }
        let head = spec.get(5..).and_then(|r| r.split_once(',')).map_or("", |h| h.0);
        let essence = head.split(';').next().unwrap_or("").trim();
        if !JS_TYPES.iter().any(|j| essence.eq_ignore_ascii_case(j)) {
            return Err(Load::Net(format!("a data: module must have a JavaScript MIME type, not \"{essence}\"")));
        }
        let Some(bytes) = crate::images::data_url(spec) else { return Err(Load::Net("bad data: URL".into())) };
        let Some(base) = self.doc_base() else { return Err(Load::Net("no base URL".into())) };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let id = match self.b.it.module_parse_o(&text, spec) {
            Ok(id) => id,
            Err(Fault::Throw(v)) => return Err(Load::Throw(self.b.it.persist_value(v))),
            Err(e) => return Err(Load::Fatal(e)),
        };
        self.dom.scripts.modules.borrow_mut().ids.insert(spec.to_string(), id);
        made.push(spec.to_string());
        self.load_deps(id, &base, depth, false, made)?;
        Ok(id)
    }

    /// Resolve the imports of module `id` (at `url`), load them, and give them to the engine. `whole`: `gather` was here.
    fn load_deps(&mut self, id: u32, url: &Url, depth: u32, whole: bool, made: &mut Vec<String>) -> Result<(), Load<E>> {
        let specs = self.b.it.module_requests_o(id);
        let mut urls = Vec::with_capacity(specs.len());
        for s in &specs {
            urls.push(if is_data(s) { Dep::Data(s.clone()) } else { Dep::Url(self.resolve_spec(s, url)?) });
        }
        if !whole {
            let files = urls.iter().filter_map(|d| match d {
                Dep::Url(u) => Some(copy(u)),
                Dep::Data(_) => None,
            });
            self.gather(files.collect(), depth + 1)?;
        }
        let mut deps = Vec::with_capacity(urls.len());
        for u in &urls {
            deps.push(match u {
                Dep::Url(u) => self.load_rec(u, None, depth + 1, made)?,
                Dep::Data(s) => self.load_data(s, depth + 1, made)?,
            });
        }
        self.b.it.module_set_requested_o(id, &deps);
        Ok(())
    }

    /// A module script element has its text (or why it failed): load the graph, run it, and send the events.
    pub(super) fn finish_module(&mut self, node: NodeId, what: &str, url: &Url, text: Result<String, String>, external: bool) -> Flow {
        self.budget()?;
        if external {
            // The turn of the script is here: `gather` does not get its file again.
            self.dom.scripts.modules.borrow_mut().later.retain(|(u, _)| u.path != url.path || u.to_string() != url.to_string());
        }
        let text = match text {
            Ok(t) => t,
            Err(why) => return self.module_failed(node, what, &why),
        };
        self.res.scripts_run += 1;
        self.res.tasks += 1;
        let graph = if external { self.load_graph(url, Some(text)) } else { self.load_inline(url, &text, what) };
        match graph {
            Err(Load::Net(why)) => return self.module_failed(node, what, &why),
            Err(Load::Throw(v)) => {
                let v = self.b.it.persistent_value(&v);
                self.script_threw(v, what);
            }
            Err(Load::Fatal(e)) => return Err(self.fatal(e, what)),
            Ok(id) => self.run_graph(id, what)?,
        }
        if external {
            self.after_js()?;
            self.fire(EvTarget::Node(node), "load", false)?;
        }
        Ok(())
    }

    /// Link and evaluate. A link error is reported. The promise of the evaluation is watched (`settle_evals`).
    fn run_graph(&mut self, id: u32, what: &str) -> Flow {
        match self.b.it.module_link_o(id) {
            Ok(()) => {}
            Err(Fault::Throw(v)) => {
                self.script_threw(v, what);
                return Ok(());
            }
            Err(e) => return Err(self.fatal(e, what)),
        }
        match self.b.it.module_evaluate_o(id) {
            Ok(p) => {
                let p = self.b.it.persist_value(E::obj_raw(p));
                self.dom.scripts.modules.borrow_mut().evals.push((p, what.to_string()));
            }
            Err(Fault::Throw(v)) => self.script_threw(v, what),
            Err(e) => return Err(self.fatal(e, what)),
        }
        Ok(())
    }

    fn module_failed(&mut self, node: NodeId, what: &str, why: &str) -> Flow {
        self.res.tasks += 1;
        self.res.load_errors += 1;
        self.diag(format!("script failed: {what}: {why}"));
        self.fire(EvTarget::Node::<E>(node), "error", false)
    }

    /// Report the evaluations that were seen rejected since the last checkpoint.
    pub(super) fn settle_evals(&mut self) {
        let list = std::mem::take(&mut self.dom.scripts.modules.borrow_mut().evals);
        if list.is_empty() {
            return;
        }
        let mut keep = Vec::new();
        for (p, what) in list {
            match self.b.it.promise_status(self.b.it.persistent_value(&p)) {
                Some(PState::Pending) => keep.push((p, what)),
                Some(PState::Rejected(v)) => self.script_threw(v, &what),
                _ => {}
            }
        }
        self.dom.scripts.modules.borrow_mut().evals.extend(keep);
    }

    /// What an `import()` in the module `referrer` (or in the document) resolves against. The referrer of a `data:` module has no URL:
    /// the document stands in (see `load_data`).
    fn import_base(&mut self, referrer: Option<u32>) -> Option<Url> {
        match referrer {
            Some(m) => Url::parse(self.b.it.module_url_o(m)).ok().or_else(|| self.doc_base()),
            None => self.doc_base(),
        }
    }

    /// The promise object of an `import()` request. The handle is the only reference the host keeps: read it where it is used.
    fn import_promise(&self, p: &Persistent) -> E::Obj {
        let Val::Object(o) = E::kind(self.b.it.persistent_value(p)) else { unreachable!("an import promise is an object") };
        o
    }

    /// Answer the `import()` calls that ran. True when there were any (the caller runs the microtasks again).
    pub(super) fn serve_imports(&mut self) -> Result<bool, Stop> {
        let reqs = bare_js_api::Engine::take_dynamic_imports(&mut self.b.it);
        if reqs.is_empty() {
            return Ok(false);
        }
        self.start_module_links();
        // The calls of one checkpoint ask for their files together.
        let mut files = Vec::new();
        for r in reqs.iter().filter(|r| !is_data(&r.specifier)) {
            if let Some(base) = self.import_base(r.referrer) {
                files.extend(self.resolve_spec(&r.specifier, &base).ok());
            }
        }
        if let Err(Load::Fatal(e)) = self.gather(files, 0) {
            return Err(self.fatal(e, "import()"));
        }
        for r in reqs {
            self.budget()?;
            self.res.tasks += 1;
            let base = self.import_base(r.referrer);
            let loaded = match base {
                Some(_) if is_data(&r.specifier) => {
                    let mut made = Vec::new();
                    let r = self.load_data(&r.specifier, 0, &mut made);
                    if r.is_err() {
                        let mut m = self.dom.scripts.modules.borrow_mut();
                        for k in made {
                            m.ids.remove(&k);
                        }
                    }
                    r
                }
                None => Err(Load::Net("no base URL".into())),
                Some(base) => match self.resolve_spec(&r.specifier, &base) {
                    Ok(u) => self.load_graph(&u, None).map_err(|e| match e {
                        Load::Net(why) if why.starts_with(&format!("{}: ", label(&u))) => Load::Net(format!("Failed to fetch dynamically imported module: {why}")),
                        Load::Net(why) => Load::Net(format!("Failed to fetch dynamically imported module: {}: {why}", label(&u))),
                        e => e,
                    }),
                    Err(e) => Err(e),
                },
            };
            let promise = self.import_promise(&r.promise);
            let done = match loaded {
                Ok(id) => self.b.it.finish_dynamic_import_o(promise, id),
                Err(Load::Net(msg)) => {
                    self.diag(msg.clone());
                    self.b.it.fail_dynamic_import_o(promise, &msg)
                }
                Err(Load::Throw(v)) => self.b.it.reject_dynamic_import_o(promise, Fault::Throw(self.b.it.persistent_value(&v))),
                Err(Load::Fatal(e)) => return Err(self.fatal(e, "import()")),
            };
            if let Err(e) = done {
                return Err(self.fatal(e, "import()"));
            }
        }
        Ok(true)
    }
}
