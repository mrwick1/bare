//! What went wrong on a page, for an agent: a bounded history of the console and the network, and a report that names the likely cause.
//! The history lives as long as the session. The step reports (`Session::drain`) hand out the same entries once and forget them.

pub use bare::control::Log;
use bare_net::trace::Rec;
use std::collections::VecDeque;

const KEEP: usize = 500;

/// The last 500 console entries and 500 network records. Each entry has a number; a reader keeps the last number that it saw.
#[derive(Default)]
pub struct History {
    logs: VecDeque<(u64, Log)>,
    net: VecDeque<(u64, Rec)>,
    n: u64,
    seen_logs: u64,
    seen_net: u64,
}

impl History {
    pub fn feed(&mut self, logs: impl IntoIterator<Item = Log>, net: impl IntoIterator<Item = Rec>) {
        for l in logs {
            self.n += 1;
            self.logs.push_back((self.n, l));
        }
        for r in net {
            self.n += 1;
            self.net.push_back((self.n, r));
        }
        while self.logs.len() > KEEP {
            self.logs.pop_front();
        }
        while self.net.len() > KEEP {
            self.net.pop_front();
        }
    }

    /// The console entries (not older than the last call when `since_last`), at most `max`, newest last. `level` is `error`, `warn` (and
    /// errors) or `all`. With `peek` the call does not move the position that a later `since_last` call reads from.
    pub fn console(&mut self, level: &str, since_last: bool, peek: bool, max: usize) -> Vec<String> {
        let from = if since_last { self.seen_logs } else { 0 };
        if !peek {
            self.seen_logs = self.n;
        }
        let mut out: Vec<String> = self.logs.iter().filter(|(i, l)| *i > from && wanted(level, l.level)).map(|(_, l)| format!("{} {}", l.level, short(&l.text, 300))).collect();
        cut(&mut out, max);
        out
    }

    /// The network records (not older than the last call when `since_last`), at most `max`. `peek`: as for `console`.
    pub fn network(&mut self, failed_only: bool, contains: Option<&str>, since_last: bool, peek: bool, max: usize) -> Vec<String> {
        let from = if since_last { self.seen_net } else { 0 };
        if !peek {
            self.seen_net = self.n;
        }
        let mut out: Vec<String> = self.net.iter().filter(|(i, r)| *i > from && (!failed_only || failed(r)) && contains.is_none_or(|c| r.url.contains(c))).map(|(_, r)| line(r)).collect();
        cut(&mut out, max);
        out
    }

    /// The number of the newest entry. `logs_since` gives the entries after it.
    pub fn mark(&self) -> u64 {
        self.n
    }

    /// The console entries after `mark`.
    pub fn logs_since(&self, mark: u64) -> impl Iterator<Item = &Log> {
        self.logs.iter().filter(move |(i, _)| *i > mark).map(|(_, l)| l)
    }

    pub fn logs(&self) -> impl Iterator<Item = &Log> {
        self.logs.iter().map(|(_, l)| l)
    }

    pub fn recs(&self) -> impl DoubleEndedIterator<Item = &Rec> {
        self.net.iter().map(|(_, r)| r)
    }
}

fn wanted(want: &str, level: &str) -> bool {
    match want {
        "all" => true,
        "warn" => matches!(level, "error" | "warn" | "exception" | "page"),
        _ => matches!(level, "error" | "exception" | "page"),
    }
}

fn cut(v: &mut Vec<String>, max: usize) {
    if v.len() > max {
        v.drain(..v.len() - max);
    }
}

fn short(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n { s } else { s.chars().take(n).collect::<String>() + "…" }
}

pub fn failed(r: &Rec) -> bool {
    r.error.is_some() || r.status >= 400
}

fn line(r: &Rec) -> String {
    let what = match (&r.error, r.status) {
        (Some(e), _) => short(e, 120),
        (None, s) => s.to_string(),
    };
    let mock = if r.mock == 0 { String::new() } else { format!(" mock #{}", r.mock) };
    let mock = if r.cached { format!("{mock} cached") } else { mock };
    format!("{what} {} {} {}B{mock} {:.0}ms #{}", kind(&r.url), crate::run::safe_url(&r.url), r.bytes, (r.ttfb + r.body) as f64 / 1000.0, r.id)
}

/// The URL of request `id`, while the history still holds its record.
fn url_of(h: &History, id: u64) -> Option<&str> {
    h.recs().rfind(|r| r.id == id).map(|r| r.url.as_str())
}

/// Is the part text? By its type, or by its bytes: no NUL in the first 4 KiB, and UTF-8 (a cut at the end of a character is fine).
fn is_text(content_type: &str, bytes: &[u8]) -> bool {
    let ct = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let typed = ct.starts_with("text/") || ct.ends_with("+json") || ct.ends_with("+xml")
        || matches!(ct.as_str(), "application/json" | "application/xml" | "application/javascript" | "application/x-www-form-urlencoded");
    typed || (!bytes[..bytes.len().min(4096)].contains(&0) && std::str::from_utf8(bytes).map_or_else(|e| e.error_len().is_none(), |_| true))
}

/// The body of request `id` that the capture holds (`network body=N`): a head line, then the text from `offset`, at most `max` bytes, or for
/// a binary part its size and hash. The caller cleans the text of secrets.
pub fn body(h: &History, capture: &bare_net::capture::Capture, id: u64, request: bool, max: usize, offset: usize) -> Result<String, String> {
    let e = capture.get(id)?;
    let side = if request { "request" } else { "response" };
    let part = if request { e.req.as_ref() } else { e.res.as_ref() }.ok_or_else(|| format!("#{id} has no {side} body{}", if request { "" } else { " (it did not end yet, or it came from the cache)" }))?;
    let state = if part.truncated() || !part.ended { "cut" } else { "complete" };
    let mut out = format!("#{id} {} {} {} {} {}B {state}", e.method, crate::run::safe_url(url_of(h, id).unwrap_or("?")), e.status, if part.content_type.is_empty() { "-" } else { &part.content_type }, part.total);
    let kept = part.bytes.len();
    if part.truncated() {
        out += &format!(" (capture kept the first {kept} B; max_bytes of capture)");
    }
    if !is_text(&part.content_type, &part.bytes) {
        out += &format!("\nbinary {kept} bytes fnv1a64={:016x}", bare_net::replay::fnv(&part.bytes));
        return Ok(out);
    }
    let from = offset.min(kept);
    let to = kept.min(from.saturating_add(max));
    out += "\n";
    out += &String::from_utf8_lossy(&part.bytes[from..to]);
    if to < kept {
        out += &format!("\n... {} more bytes: call again with offset={to}", kept - to);
    }
    Ok(out)
}

/// The kind of a request, from its URL: a record does not keep the kind of its caller.
fn kind(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    match path.rsplit('.').next().unwrap_or("") {
        "js" | "mjs" => "script",
        "css" => "stylesheet",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "avif" => "image",
        "woff" | "woff2" | "ttf" | "otf" => "font",
        _ => "fetch",
    }
}

/// One thing that the page waits for: `fetch GET https://x/api (19.4 s)`, or the kind of work that is not a request. Then its state
/// (`Waiting::state`): `not sent` or `reply in` say that it waits for the page thread, not for the network.
pub fn waiting(w: &bare::page::Waiting) -> String {
    if w.url.is_empty() {
        return w.kind.to_string();
    }
    format!("{} {} {} ({:.1} s{})", w.kind, w.method, crate::run::safe_url(&w.url), w.age.as_secs_f64(), if w.state.is_empty() { String::new() } else { format!(", {}", w.state) })
}

/// What `Session::diagnose` read from the page.
pub struct Facts {
    pub url: String,
    pub load_error: Option<String>,
    pub stopped: Option<String>,
    pub nodes: usize,
    /// Snapshot lines of a walk that shows text. 0: nothing shows.
    pub shown: usize,
    pub cpu_ms: f64,
    /// What the page waits for (`Page::pending`).
    pub pending: Vec<bare::page::Waiting>,
    /// The lines of the `facts:` section (`facts`).
    pub facts: Vec<String>,
    /// Is the document still loading?
    pub loading: bool,
    /// Does a known captcha or challenge frame or script sit in the DOM?
    pub challenge: bool,
    /// Does a password field sit in the DOM?
    pub password: bool,
}

/// A page of more nodes than this is not a bare challenge or login page: a receipt does not look at it.
const SMALL: usize = 300;
/// A page that shows this many items or fewer has little else than a challenge frame or a password form.
const LITTLE: usize = 8;

/// The DOM size of the page, how much it shows and the challenge and password signals. `full`: count what it shows also for a big page
/// (a receipt skips that and takes a big page as not empty).
pub fn signals(p: &mut bare::page::Page, full: bool) -> (usize, usize, bool, bool) {
    use bare_html::dom::NodeData;
    let nodes = p.inspect(|d, _| d.len()).unwrap_or(0);
    if !full && nodes > SMALL {
        return (nodes, usize::MAX, false, false);
    }
    let shown = crate::snap::size(p).map_or(0, |s| s.1);
    let (challenge, password) = if nodes > SMALL {
        (false, false)
    } else {
        p.inspect(|d, frame| {
            let cx = crate::locate::Cx { doc: d, styles: &frame.styles };
            let (mut challenge, mut password) = (false, false);
            let mut stack = vec![d.root()];
            while let Some(n) = stack.pop() {
                stack.extend(d.flat_children(n));
                if !matches!(d.data(n), NodeData::Element { .. }) {
                    continue;
                }
                match cx.tag(n) {
                    "iframe" | "script" => challenge |= cx.attr(n, "src").is_some_and(|s| ["challenges.cloudflare.com", "hcaptcha.com", "recaptcha.net", "google.com/recaptcha"].iter().any(|k| s.contains(k))),
                    "input" => password |= cx.input_type(n) == "password",
                    _ => {}
                }
            }
            (challenge, password)
        })
        .unwrap_or_default()
    };
    (nodes, shown, challenge, password)
}

/// What the `diagnose` tool shows: the sections and the most items in each list.
pub struct Sections {
    pub render: bool,
    pub console: bool,
    pub network: bool,
    /// The full `facts:` lines under render: documents, the URL, readiness, stylesheets, frame age, sockets. Too long for the default.
    pub facts: bool,
    pub max: usize,
}

impl Default for Sections {
    fn default() -> Self {
        Sections { render: true, console: true, network: true, facts: false, max: 3 }
    }
}

/// The URL without its query and fragment.
fn origin_path(u: &str) -> &str {
    u.split(['?', '#']).next().unwrap_or(u)
}

/// The `facts:` lines of a page: what it loaded and what it waits for, with no query or fragment in a URL. At most 8 KiB.
pub fn facts(p: &mut bare::page::Page) -> Vec<String> {
    use bare::page::RenderState;
    let mut out = Vec::new();
    let (n, loads) = p.loads();
    out.push(format!("documents {n}"));
    for (i, l) in loads.iter().enumerate() {
        out.push(format!("  document {}: {l}", i + 1));
    }
    out.push(format!("url {}", origin_path(&p.url().unwrap_or_default())));
    out.push(match p.render_state() {
        RenderState::Ok => "render ok".to_string(),
        RenderState::NoFrame => "render: no frame yet".to_string(),
        RenderState::WaitingSheet(t) => format!("render waiting for stylesheet ({} ms)", t.as_millis()),
        RenderState::Failed(e) => format!("render error: {}", short(e.strip_prefix("render: ").unwrap_or(&e), 200)),
    });
    let (sheets, more) = p.missing_sheets();
    for h in sheets.iter().take(20) {
        out.push(format!("stylesheet missing {}", short(origin_path(h), 200)));
    }
    if more || sheets.len() > 20 {
        out.push("stylesheet (+ more)".into());
    }
    if let Some(t) = p.layout_age() {
        out.push(format!("frame age {} ms", t.as_millis()));
    }
    let socks = p.sockets();
    for (u, t) in socks.iter().take(20) {
        out.push(format!("socket {} ({} s)", short(origin_path(u), 200), t.as_secs()));
    }
    if socks.len() > 20 {
        out.push(format!("socket (+{} more)", socks.len() - 20));
    }
    let mut size = 0;
    out.retain(|l| {
        size += l.len() + 1;
        size <= 8 << 10
    });
    out
}

fn base(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

/// The request of the document: the last one for the URL of the page.
fn doc_rec<'a>(h: &'a History, f: &Facts) -> Option<&'a Rec> {
    if f.url.is_empty() { h.recs().next() } else { h.recs().rfind(|r| base(&r.url) == base(&f.url)) }
}

/// The host of a URL, with no port.
fn host(u: &str) -> &str {
    let r = u.split_once("://").map_or(u, |x| x.1).split(['/', '?', '#']).next().unwrap_or("");
    let r = r.rsplit('@').next().unwrap_or(r);
    r.split(':').next().unwrap_or(r)
}

/// Is `u` of another site than the document `doc`? The same host, or a subdomain of it (or the reverse), is the same site.
fn third(u: &str, doc: &str) -> bool {
    let (a, b) = (host(u), host(doc));
    !doc.is_empty() && !(a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}")))
}

/// A URL for a list: the path for the site of the document, host and path for another; no query, at most 48 characters of path.
fn short_url(u: &str, doc: &str) -> String {
    let u = origin_path(u);
    let rest = u.split_once("://").map_or(u, |x| x.1);
    let (h, path) = rest.find('/').map_or((rest, ""), |i| rest.split_at(i));
    let path = if path.chars().count() > 48 { path.chars().take(48).collect::<String>() + "…" } else { path.to_string() };
    if third(u, doc) { format!("{h}{path}") } else if path.is_empty() { "/".into() } else { path }
}

/// The state of the page, by rules: the HTTP status of the document, a captcha frame or script on a page that shows little, a document
/// that still loads, a password field on a page that shows little, a page that shows nothing. `unknown`: no page.
pub fn state(h: &History, f: &Facts) -> String {
    let doc = doc_rec(h, f);
    let status = f.load_error.as_deref().and_then(|e| e.strip_prefix("status ")).and_then(|n| n.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u16>().ok()).or_else(|| doc.filter(|r| r.error.is_none() && r.status >= 400).map(|r| r.status));
    if let Some(s) = status {
        format!("error({s})")
    } else if f.load_error.is_some() || doc.is_some_and(|r| r.error.is_some()) {
        "error(network)".into()
    } else if f.url.is_empty() && doc.is_none() {
        "unknown".into()
    } else if f.challenge && f.shown <= LITTLE {
        "blocked(captcha)".into()
    } else if f.loading {
        "loading".into()
    } else if f.password && f.shown <= LITTLE {
        "login".into()
    } else if f.shown == 0 {
        "empty".into()
    } else {
        "ready".into()
    }
}

/// Add at most `max` items as list lines, then `+N more`.
fn list(out: &mut Vec<String>, items: &[String], max: usize) {
    out.extend(items.iter().take(max).map(|i| format!("  {i}")));
    if items.len() > max {
        out.push(format!("  +{} more", items.len() - max));
    }
}

/// The report: the state and the verdict, then the sections that `o` names (render, console, network), each with its own finding. The
/// verdict reads the render first: a page that rendered is not a network failure for a failed subresource. `clean` removes the secrets.
pub fn report(h: &History, f: &Facts, o: &Sections, clean: &dyn Fn(&str) -> String) -> String {
    let doc = doc_rec(h, f);
    let doc_url = if f.url.is_empty() { doc.map_or("", |r| &r.url) } else { &f.url };
    let (mut thrown, mut gaps, mut errs) = (Vec::new(), Vec::new(), Vec::new());
    for l in h.logs() {
        let t = short(&l.text, 120);
        if uncaught(l) && !thrown.contains(&t) && f.load_error.as_deref() != Some(t.as_str()) {
            thrown.push(t.clone());
        }
        if matches!(l.level, "exception" | "page" | "error" | "warn") && gap(&t) && !gaps.contains(&t) {
            gaps.push(t.clone());
        }
        if l.level == "error" && !uncaught(l) && !gap(&t) && !errs.contains(&t) {
            errs.push(t);
        }
    }
    let bad: Vec<&Rec> = h.recs().filter(|r| failed(r) && base(&r.url) != base(&f.url)).collect();
    let n3 = bad.iter().filter(|r| third(&r.url, doc_url)).count();
    let net_only = !bad.is_empty() && bad.iter().all(|r| r.error.is_some());
    let empty = f.shown == 0;
    let st = state(h, f);
    let verdict = if let Some(n) = f.load_error.as_deref().and_then(|e| e.strip_prefix("status ")) {
        format!("site problem: the document answered HTTP {}", n.split(|c: char| !c.is_ascii_digit()).next().unwrap_or(n))
    } else if f.load_error.is_some() || doc.is_some_and(|r| r.error.is_some()) {
        "network: the document did not load".to_string()
    } else if f.stopped.is_some() {
        "bare gap: the page stopped (a fatal error or a script budget)".to_string()
    } else if let Some(g) = gaps.first() {
        format!("bare gap: {g}")
    } else if let Some(t) = thrown.first() {
        format!("site problem: the script threw: {t}")
    } else if doc.is_some_and(|r| r.status >= 400) {
        format!("site problem: the document answered HTTP {}", doc.map_or(0, |r| r.status))
    } else if st.starts_with("blocked") || st == "login" {
        format!("site problem: the page shows {st}, not its content")
    } else if empty && net_only {
        "network: subresources failed and the page shows nothing".to_string()
    } else if empty && let Some(r) = bad.iter().find(|r| r.status >= 400 && !third(&r.url, doc_url)) {
        format!("site problem: {} answered HTTP {}", short_url(&r.url, doc_url), r.status)
    } else if empty {
        "unclear: the page shows nothing and no error was logged".to_string()
    } else if !bad.is_empty() {
        format!("unclear: the page rendered; {} of its requests failed ({} third-party), see network", bad.len(), n3)
    } else {
        "unclear: no failure seen".to_string()
    };
    let mut out = vec![format!("state: {st}"), format!("verdict: {verdict}")];
    if o.render {
        let ready = f.facts.iter().find_map(|l| l.strip_prefix("render ").or_else(|| l.strip_prefix("render: "))).unwrap_or("?");
        let shown = if empty { "nothing visible".to_string() } else if f.shown == usize::MAX { "visible".to_string() } else { format!("{} visible items", f.shown) };
        out.push(format!("render: {}, {} DOM nodes, {shown}, CPU {:.0} ms, {ready}", if f.loading { "loading" } else { "loaded" }, f.nodes, f.cpu_ms));
        let more: Vec<String> = f.facts.iter().filter(|l| l.starts_with("stylesheet") || l.starts_with("socket")).cloned().collect();
        list(&mut out, &more, o.max);
        if o.facts && !f.facts.is_empty() {
            out.push(format!("facts:\n{}", f.facts.iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n")));
        }
    }
    if o.console {
        let items: Vec<String> = thrown.iter().map(|t| format!("uncaught: {t}")).chain(gaps.iter().map(|t| format!("missing feature: {t}"))).chain(errs.iter().map(|t| format!("error: {t}"))).collect();
        out.push(if items.is_empty() { "console: no errors".to_string() } else { format!("console: {} error(s)", items.len()) });
        list(&mut out, &items, o.max);
    }
    if o.network {
        let head = match doc {
            Some(r) => r.error.as_ref().map_or_else(|| format!("HTTP {}", r.status), |e| format!("failed: {}", short(e, 60))),
            None => "none seen".into(),
        };
        out.push(format!("network: document {head}; {} failed ({} first-party, {n3} third-party)", bad.len(), bad.len() - n3));
        let mut items: Vec<String> = f.pending.iter().filter(|w| w.age.as_secs() >= 5).map(|w| format!("pending {}{}", waiting(w), if w.holds { ", holds the page" } else { "" })).collect();
        for r in &bad {
            let what = r.error.as_ref().map_or_else(|| r.status.to_string(), |e| short(e.split(':').next().unwrap_or(e), 40));
            let it = format!("{} {} {what} {}", if third(&r.url, doc_url) { "3p" } else { "1p" }, kind(&r.url), short_url(&r.url, doc_url));
            if !items.contains(&it) {
                items.push(it);
            }
        }
        list(&mut out, &items, o.max);
    }
    clean(&out.join("\n"))
}

/// Is the entry an uncaught exception or a page error?
pub fn uncaught(l: &Log) -> bool {
    matches!(l.level, "exception" | "page") || (l.level == "error" && l.text.contains("Uncaught"))
}

/// Does the text say that the engine lacks an API or a feature?
fn gap(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    ["not a function", "is not defined", "not supported", "unsupported", "not implemented", "is not a constructor"].iter().any(|k| t.contains(k))
}
