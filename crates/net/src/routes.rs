//! Mocked requests for an agent (`docs/internal/design-network-control.md`, Design 2, option 1).
//!
//! A session has one `Routes`, and every fork of its client shares it. `Client::start` asks `answer` before it opens a socket. With no
//! rule, a request costs one relaxed load. A rule answers (`fulfill`), fails (`abort`) or waits and then goes to the network (`delay`).
//! The last rule that was added and still matches wins. A request that a rule matches does not use the reply cache and does not fill it.

use bare_url::Url;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, RwLock};
use std::time::Duration;

/// The bytes of an inline body, at most.
pub const MAX_BODY: usize = 1 << 20;
/// The longest `delay`, in milliseconds.
pub const MAX_DELAY_MS: u64 = 30_000;
/// Delayed requests that sleep at once. The workers are few (`parallel::MAX_WORKERS`): a third request waits for a slot.
const SLOTS: usize = 2;
/// The bytes of a `body_file`, at most (the page reads at most 16 MiB of a reply).
pub const MAX_FILE: u64 = 16 << 20;

/// What a `fulfill` rule sends as the body.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Text(Vec<u8>),
    /// Read when the rule answers, so the rule holds no bytes. A regular file, at most `MAX_FILE` bytes.
    File(PathBuf),
}

/// How an `abort` rule fails: the page sees what a real failure of this kind gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fail {
    Failed,
    Refused,
    Timeout,
    Reset,
    Dns,
}

impl Fail {
    pub fn parse(s: &str) -> Result<Fail, String> {
        Ok(match s {
            "failed" => Fail::Failed,
            "refused" => Fail::Refused,
            "timeout" => Fail::Timeout,
            "reset" => Fail::Reset,
            "dns" => Fail::Dns,
            _ => return Err(format!("error is failed, refused, timeout, reset or dns, not {s:?}")),
        })
    }

    fn name(self) -> &'static str {
        match self {
            Fail::Failed => "failed",
            Fail::Refused => "refused",
            Fail::Timeout => "timeout",
            Fail::Reset => "reset",
            Fail::Dns => "dns",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Fulfill { status: u16, headers: Vec<(String, String)>, body: Body },
    Abort(Fail),
    Delay(u64),
}

/// A rule that the agent adds. `url` is a glob: `**` any characters, `*` any but `/`, `?` one character but `/`. A pattern with `://`
/// matches the whole URL. One that starts with `/` matches the path and the query. Any other pattern has `**/` in front of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub url: String,
    /// `None`: every method.
    pub method: Option<String>,
    pub action: Action,
    /// The rule answers this many requests, then goes. `None`: no limit.
    pub times: Option<u32>,
}

/// The fields of a rule as an agent writes them (the `route` tool and the `route` step). `spec` checks them and builds the rule.
#[derive(Default)]
pub struct Parts {
    pub url: String,
    pub method: Option<String>,
    /// `fulfill` (default), `abort` or `delay`.
    pub action: Option<String>,
    pub status: Option<u16>,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub body_file: Option<String>,
    pub content_type: Option<String>,
    pub error: Option<String>,
    pub delay_ms: Option<u64>,
    pub times: Option<u32>,
}

impl Parts {
    pub fn spec(self) -> Result<Spec, String> {
        let action = self.action.as_deref().unwrap_or("fulfill");
        let only = |field: &str, set: bool, applies: &str| if set && action != applies { Err(format!("{field} is for {applies}, not {action}")) } else { Ok(()) };
        only("status", self.status.is_some(), "fulfill")?;
        only("headers", !self.headers.is_empty(), "fulfill")?;
        only("body", self.body.is_some(), "fulfill")?;
        only("body_file", self.body_file.is_some(), "fulfill")?;
        only("content_type", self.content_type.is_some(), "fulfill")?;
        only("error", self.error.is_some(), "abort")?;
        only("delay_ms", self.delay_ms.is_some(), "delay")?;
        let method = self.method.filter(|m| m != "*").map(|m| m.to_ascii_uppercase());
        let action = match action {
            "fulfill" => {
                let body = match (self.body, self.body_file) {
                    (Some(_), Some(_)) => return Err("give body or body_file, not both".into()),
                    (Some(t), None) => Body::Text(t.into_bytes()),
                    (None, Some(f)) => Body::File(bare_os::ipc::absolute(std::path::Path::new(&f))),
                    (None, None) => Body::Text(Vec::new()),
                };
                let mut headers = self.headers;
                if let Some(t) = self.content_type.filter(|_| !headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("content-type"))) {
                    headers.push(("content-type".into(), t));
                }
                Action::Fulfill { status: self.status.unwrap_or(200), headers, body }
            }
            "abort" => Action::Abort(Fail::parse(self.error.as_deref().unwrap_or("failed"))?),
            "delay" => Action::Delay(self.delay_ms.ok_or("delay needs delay_ms")?),
            other => return Err(format!("action is fulfill, abort or delay, not {other:?}")),
        };
        Ok(Spec { url: self.url, method, action, times: self.times })
    }
}

/// What `Client::start` does with a request that a rule answers.
pub enum Answer {
    Fulfill { id: u64, status: u16, headers: Vec<(String, String)>, body: Vec<u8> },
    Abort { id: u64, fail: Fail },
    Delay { id: u64, ms: u64 },
}

/// The facts of a request that a rule needs.
pub struct Asked<'a> {
    pub method: &'a str,
    pub url: &'a Url,
    /// The `Origin` header of the request.
    pub origin: Option<&'a str>,
    pub credentials: bool,
    /// For a preflight: `Access-Control-Request-Method` and `Access-Control-Request-Headers`.
    pub preflight: Option<(&'a str, Option<&'a str>)>,
}

struct Rule {
    id: u64,
    spec: Spec,
    glob: Glob,
    hits: u32,
}

#[derive(Default)]
struct State {
    rules: Vec<Rule>,
    next: u64,
}

#[derive(Default)]
pub struct Routes {
    any: AtomicBool,
    st: RwLock<State>,
    asleep: Mutex<usize>,
    wake: Condvar,
}

impl Routes {
    /// Is there a rule? One relaxed load: the whole cost of a request when the answer is no.
    pub fn any(&self) -> bool {
        self.any.load(Ordering::Relaxed)
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, State> {
        self.st.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, State> {
        self.st.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Add a rule. Gives its number.
    pub fn add(&self, spec: Spec) -> Result<u64, String> {
        if spec.url.is_empty() {
            return Err("a route needs a url pattern".into());
        }
        if spec.times == Some(0) {
            return Err("times is at least 1".into());
        }
        match &spec.action {
            Action::Fulfill { status, headers, body } => {
                if !(100..=599).contains(status) {
                    return Err(format!("status {status} is not an HTTP status"));
                }
                for (n, v) in headers {
                    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) || v.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
                        return Err(format!("{n:?} is not a valid header"));
                    }
                }
                match body {
                    Body::Text(t) if t.len() > MAX_BODY => return Err(format!("body is {} bytes, over {} MiB: use body_file", t.len(), MAX_BODY >> 20)),
                    Body::File(p) => check_file(p)?,
                    Body::Text(_) => {}
                }
            }
            Action::Delay(ms) if *ms > MAX_DELAY_MS => return Err(format!("delay_ms is at most {MAX_DELAY_MS}")),
            _ => {}
        }
        let glob = Glob::new(&spec.url);
        let mut st = self.write();
        st.next += 1;
        let id = st.next;
        st.rules.push(Rule { id, spec, glob, hits: 0 });
        self.any.store(true, Ordering::Relaxed);
        Ok(id)
    }

    pub fn remove(&self, id: u64) -> bool {
        let mut st = self.write();
        let before = st.rules.len();
        st.rules.retain(|r| r.id != id);
        self.any.store(!st.rules.is_empty(), Ordering::Relaxed);
        st.rules.len() < before
    }

    /// Remove every rule. Gives how many there were.
    pub fn clear(&self) -> usize {
        let mut st = self.write();
        let n = st.rules.len();
        st.rules.clear();
        self.any.store(false, Ordering::Relaxed);
        n
    }

    /// One line for each rule: `#3 GET https://x/api/* fulfill 500 body=17B hits=2`.
    pub fn list(&self) -> Vec<String> {
        self.read().rules.iter().map(|r| {
            let what = match &r.spec.action {
                Action::Fulfill { status, body: Body::Text(t), .. } => format!("fulfill {status} body={}B", t.len()),
                Action::Fulfill { status, body: Body::File(p), .. } => format!("fulfill {status} body_file={}", p.display()),
                Action::Abort(f) => format!("abort {}", f.name()),
                Action::Delay(ms) => format!("delay {ms}ms"),
            };
            let left = r.spec.times.map_or(String::new(), |n| format!(" times_left={n}"));
            format!("#{} {} {} {what} hits={}{left}", r.id, r.spec.method.as_deref().unwrap_or("*"), r.spec.url, r.hits)
        }).collect()
    }

    /// Does a rule match this request? (The cache must not answer it.) It changes no count.
    pub fn matches(&self, method: &str, url: &Url) -> bool {
        let st = self.read();
        let target = Target::of(url);
        st.rules.iter().any(|r| r.fits(method, &target))
    }

    /// The answer of the last rule that matches, or `None`. A rule with `times` counts this request.
    pub fn answer(&self, asked: &Asked) -> Option<Answer> {
        let target = Target::of(asked.url);
        let mut st = self.write();
        let preflight = asked.preflight.filter(|_| asked.method.eq_ignore_ascii_case("OPTIONS"));
        // A preflight goes to the last rule for the URL, whatever its method, unless the agent added a rule for OPTIONS: that one wins.
        let explicit = preflight.and_then(|_| st.rules.iter().rposition(|r| r.spec.method.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("OPTIONS")) && r.glob.is(&target)));
        let at = explicit.or_else(|| st.rules.iter().rposition(|r| if preflight.is_some() { r.glob.is(&target) } else { r.fits(asked.method, &target) }))?;
        let rule = &mut st.rules[at];
        let id = rule.id;
        let answer = match (&rule.spec.action, preflight) {
            (Action::Fulfill { .. }, Some((method, headers))) if explicit != Some(at) => {
                // The preflight of the page: answered for the agent, so a test of the API needs no CORS setup. It is not a hit.
                let mut h = vec![("access-control-allow-methods".to_string(), method.to_string()), ("access-control-max-age".into(), "0".into()), ("access-control-allow-credentials".into(), "true".into()), ("content-length".into(), "0".into())];
                if let Some(v) = headers {
                    h.push(("access-control-allow-headers".into(), v.to_string()));
                }
                if let Some(o) = asked.origin {
                    h.push(("access-control-allow-origin".into(), o.to_string()));
                    h.push(("vary".into(), "Origin".into()));
                }
                return Some(Answer::Fulfill { id, status: 204, headers: h, body: Vec::new() });
            }
            (Action::Fulfill { status, headers, body }, _) => {
                let bytes = match body {
                    Body::Text(t) => t.clone(),
                    Body::File(p) => match read_file(p) {
                        Ok(b) => b,
                        Err(e) => {
                            return Some(Answer::Fulfill { id, status: 500, headers: vec![("content-type".into(), "text/plain".into())], body: format!("route #{id}: {e}").into_bytes() });
                        }
                    },
                };
                Answer::Fulfill { id, status: *status, headers: with_defaults(headers, bytes.len(), asked, url_origin(asked.url)), body: bytes }
            }
            (Action::Abort(fail), _) => Answer::Abort { id, fail: *fail },
            (Action::Delay(ms), _) => Answer::Delay { id, ms: *ms },
        };
        rule.hits += 1;
        if let Some(n) = &mut rule.spec.times {
            *n -= 1;
            if *n == 0 {
                st.rules.remove(at);
                self.any.store(!st.rules.is_empty(), Ordering::Relaxed);
            }
        }
        Some(answer)
    }

    /// Sleep `ms` milliseconds. At most `SLOTS` requests sleep at once: another waits for a slot, so the workers stay free for other loads.
    pub fn sleep(&self, ms: u64) {
        let mut asleep = self.asleep.lock().unwrap_or_else(|e| e.into_inner());
        while *asleep >= SLOTS {
            asleep = self.wake.wait(asleep).unwrap_or_else(|e| e.into_inner());
        }
        *asleep += 1;
        drop(asleep);
        std::thread::sleep(Duration::from_millis(ms));
        *self.asleep.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.wake.notify_one();
    }
}

/// The headers of the answer: the content type and length, and the CORS headers of a cross-origin request that the rule did not set.
fn with_defaults(given: &[(String, String)], len: usize, asked: &Asked, origin: String) -> Vec<(String, String)> {
    let mut h: Vec<(String, String)> = given.iter().filter(|(n, _)| !n.eq_ignore_ascii_case("content-length")).map(|(n, v)| (n.to_ascii_lowercase(), v.clone())).collect();
    h.push(("content-length".into(), len.to_string()));
    if let Some(o) = asked.origin.filter(|o| *o != origin && !h.iter().any(|(n, _)| n == "access-control-allow-origin")) {
        h.push(("access-control-allow-origin".into(), o.to_string()));
        if !h.iter().any(|(n, _)| n == "vary") {
            h.push(("vary".into(), "Origin".into()));
        }
        if asked.credentials && !h.iter().any(|(n, _)| n == "access-control-allow-credentials") {
            h.push(("access-control-allow-credentials".into(), "true".into()));
        }
    }
    h
}

/// `https://host:port` of a URL, as the `Origin` header writes it.
fn url_origin(url: &Url) -> String {
    let mut s = url.to_string();
    s.truncate(s.len() - url.path.len());
    s
}

fn check_file(p: &std::path::Path) -> Result<(), String> {
    let meta = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
    if !meta.is_file() {
        return Err(format!("{}: not a regular file", p.display()));
    }
    if meta.len() > MAX_FILE {
        return Err(format!("{}: {} bytes is over the {} MiB limit", p.display(), meta.len(), MAX_FILE >> 20));
    }
    Ok(())
}

fn read_file(p: &std::path::Path) -> Result<Vec<u8>, String> {
    check_file(p)?;
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// The two texts that a glob can match: the whole URL, and its path with the query.
struct Target {
    whole: String,
    path: String,
}

impl Target {
    fn of(url: &Url) -> Target {
        Target { whole: url.to_string(), path: url.path.clone() }
    }
}

impl Rule {
    fn fits(&self, method: &str, target: &Target) -> bool {
        self.spec.method.as_deref().is_none_or(|m| m.eq_ignore_ascii_case(method)) && self.glob.is(target)
    }
}

enum Tok {
    Lit(char),
    One,
    Star,
    Star2,
}

struct Glob {
    toks: Vec<Tok>,
    path_only: bool,
}

impl Glob {
    fn new(pattern: &str) -> Glob {
        let path_only = pattern.starts_with('/') && !pattern.contains("://");
        let full = if path_only || pattern.contains("://") { pattern.to_string() } else { format!("**/{pattern}") };
        let (mut toks, mut chars) = (Vec::new(), full.chars().peekable());
        while let Some(c) = chars.next() {
            toks.push(match c {
                '*' if chars.peek() == Some(&'*') => {
                    chars.next();
                    Tok::Star2
                }
                '*' => Tok::Star,
                '?' => Tok::One,
                c => Tok::Lit(c),
            });
        }
        Glob { toks, path_only }
    }

    fn is(&self, target: &Target) -> bool {
        let s: Vec<char> = if self.path_only { &target.path } else { &target.whole }.chars().collect();
        // `row[j]`: the tokens from `i` match `s[j..]`. Go from the last token to the first.
        let mut row = vec![false; s.len() + 1];
        row[s.len()] = true;
        for tok in self.toks.iter().rev() {
            let mut next = vec![false; s.len() + 1];
            for j in (0..=s.len()).rev() {
                next[j] = match tok {
                    Tok::Lit(c) => s.get(j) == Some(c) && row[j + 1],
                    Tok::One => s.get(j).is_some_and(|c| *c != '/') && row[j + 1],
                    Tok::Star => row[j] || s.get(j).is_some_and(|c| *c != '/') && next[j + 1],
                    Tok::Star2 => row[j] || j < s.len() && next[j + 1],
                };
            }
            row = next;
        }
        row[0]
    }
}
