//! `fetch`, `Headers`, `Request`, `Response` and a byte reader over a buffered response, for the DOM/JS bridge.
//!
//! How it works
//! - `fetch(...)` only validates and queues. It returns a genuine pending `Promise` (`Interp::host_new_promise`) and no socket
//!   opens. The embedder calls [`Browser::run_network_tasks`] after the script. That call does the blocking I/O with the real
//!   `bare_net::http::Client` (verified TLS, pooling, a POST is never sent twice), builds the `Response`, settles the promise
//!   through the evaluator's resolve/reject machinery and runs a microtask checkpoint. Promise callbacks stay microtasks.
//! - The document origin comes from [`Browser::configure_fetch`] and [`Browser::update_fetch_base_url`]. Another part of the
//!   browser owns the real document URL and calls the hook. Without it nothing leaves the process.
//! - State of every `Headers`, `Request`, `Response`, stream and reader lives in Rust (`FetchState`), keyed by the JS object.
//!   `Host::trace` reports the JS objects each one keeps, `Host::prune` drops the entries of dead objects, and each pending request holds a
//!   persistent handle of its promise (or its `XMLHttpRequest` object). The constants of the realm are persistent handles too. No `RefCell` borrow is held while JS runs (getters, `toString`, callbacks).
//!
//! Policy: same origin, and CORS for another origin
//! - A request to the document origin (one origin compare at queue time) runs as before: no `Origin`, no check, no preflight.
//! - A request to another origin follows the CORS protocol of the Fetch Standard in `run_one`, on the worker thread:
//!   - `mode: "cors"` (the default, and all of XHR): sends `Origin`, then checks `Access-Control-Allow-Origin` (the exact origin or `*`;
//!     with `credentials: "include"` or `withCredentials` the exact origin and `Access-Control-Allow-Credentials: true`). The page sees
//!     the safelisted response headers and those of `Access-Control-Expose-Headers`. `response.type` is `"cors"`.
//!   - A request that is not simple (a method other than GET, HEAD, POST, or a header that is not safelisted, or a `Content-Type`
//!     other than form, multipart and text) sends a preflight `OPTIONS` first, with `Access-Control-Request-Method` and `-Headers`, and
//!     no body or credentials. `Access-Control-Allow-Methods`, `-Headers` and `-Max-Age` (5 s by default, 600 s at most) decide. The
//!     passed preflights are kept for the process, by (origin, credentials, URL, method, header names).
//!   - `mode: "no-cors"`: only GET, HEAD and POST, only safelisted headers, no check, and an opaque response (`type` `"opaque"`, status 0,
//!     no header, no body, empty `url`). A POST sends `Origin`.
//!   - `mode: "same-origin"` rejects before any socket.
//!   - A failed check rejects with `TypeError: Failed to fetch` (XHR: an `error` event, status 0) and puts one line in the console, as
//!     Chrome does. The line names the origins and the reason; it has no path or query.
//!   - A `http:` URL from an `https:` page is blocked (mixed content), except loopback.
//! - Every redirect is checked before the next hop opens a socket. A redirect from https to http ends the request. A redirect to another
//!   origin is followed in `cors` and `no-cors` mode, with the CORS check of each reply (also the redirect reply) and a preflight
//!   for each cross-origin hop that needs one. `Origin` is `null` once a redirect leaves a hop that is not the document origin.
//!   `Authorization` is dropped when a redirect changes the origin. `redirect: "error"` is supported. `"manual"` stops at the
//!   first redirect and gives an `opaqueredirect` response (status 0, no header, no body, the `url` of the hop), as Chrome does. 301/302 (POST) and 303 (all but GET and HEAD) turn the request into a GET without a body; 307/308 keep both.
//! - JS cannot set `Host`, `Content-Length`, `Cookie`, `Origin`, `Referer`, `Connection`, `Transfer-Encoding`, `Accept-Encoding`,
//!   `Sec-*`, `Proxy-*` and the other forbidden names of the Fetch Standard: they are dropped, as a browser does. `Host` and
//!   `Content-Length` come from the client. `Set-Cookie` of a response is never put in `response.headers`. Cookies: the
//!   jar of the client (`bare_net::cookie`, shared with `document.cookie`) fills from every reply and gives the `Cookie` header of every hop. `credentials`
//!   decides: `omit` sends and stores none, `same-origin` (the default, and XHR) only for the origin of the document, `include` (and `withCredentials`)
//!   for any origin. A cross-site request sends only `SameSite=None` cookies, and its reply sets only those. `Referer` follows `resources::referrer`. `include` also needs the
//!   exact origin and `Allow-Credentials` for the CORS check, as in Chrome. `Origin` goes to another origin and with every method that is not GET or HEAD.
//! - A failed network request rejects with `TypeError: Failed to fetch`. Errors and diagnostics never hold a header value, a
//!   body byte, a path or a query. [`Browser::take_fetch_diagnostics`] gives fixed labels and the origin.
//!
//! Resource caps (`FetchLimits`) end the call with `Fault::Limit(LimitKind::Host(name))`, never a JS exception: queued requests (1024, and 8 MiB of URL and header text),
//! requests started, URL length, response body bytes, aggregate retained body bytes, live objects, live readers, header
//! count and bytes, redirects. Copies and decoding charge the step budget. Objects count until the embedder collects them
//! (`Browser::collect`): the VM never collects by itself. A request body over `max_request_body` is a `TypeError` instead: the page
//! made it, so the refusal must not stop the page.
//!
//! Streams: `response.body` is a facade over a response that is fully buffered in memory. `getReader().read()` hands out real
//! bytes of that response in `Uint8Array` chunks of `chunk_bytes`, then `{done: true}`. There is no live socket streaming and no
//! backpressure. The exceptions are an XHR event stream (`queue_xhr_stream`): it is not queued, and its own thread reads the body as it comes; and a `fetch`
//! reply of type `text/event-stream` (`stream_response`): the promise resolves at the head, and `body` is a ReadableStream that a thread fills. `cancel`, `releaseLock`, `locked`, `bodyUsed` and the one-consumer rules work. `tee`, `pipeTo`, `pipeThrough`,
//! BYOB readers and transfer are `Unsupported`. `new ReadableStream(...)` with a script source is in
//! `browser_streams.rs`; the stream and reader methods there dispatch on which kind of object `this` is.
//!
//! Bodies ("extract a body"): a string is `text/plain;charset=UTF-8`; a `URLSearchParams` is `application/x-www-form-urlencoded;charset=UTF-8`;
//! an `ArrayBuffer` or a view has no type; a `Blob` or `File` is its bytes with its `type` (none if empty); a `FormData` is
//! `multipart/form-data` with a new random boundary (`Dom::web_body` in `browser_web.rs`). The type is set only when the caller set
//! no `Content-Type`. `blob()` and `formData()` (`application/x-www-form-urlencoded` and `multipart/form-data` only, else `TypeError`)
//! read a body of a `Request` or `Response`. `new Response(stream)` keeps a `ReadableStream` as it is: `body` gives it back, and
//! the body methods read it to the end in `shims/drain.js`, at most `max_request_body` bytes. A request body stream is a `TypeError`.
//!
//! Gates (explicit `Unsupported`, nothing is faked): token methods and a lower-case `patch`; `clone()` of a stream body (tee);
//! `Request.body`;
//! non-ASCII header values; compressed
//! responses (a `Content-Encoding` that `bare_net` cannot undo is a network error; gzip, deflate and br are undone, and the headers stay); subclassing (`class X extends Response`).
//! Headers iteration: `keys`, `values`, `entries` and `[Symbol.iterator]` (the same function as `entries`) make live iterators. Each
//! `next` sorts and combines the list again and takes the entry at its index, so a header added or deleted during the loop shows. They
//! inherit from `%IteratorPrototype%`. A `HeadersInit` with `Symbol.iterator` (read once) is a sequence of pairs read with the engine's own
//! iteration (`Interp::host_iter_*`); each name and value is converted as it is read; a pair has exactly two values (at most three
//! are read). Header validation follows conversion. Sequence errors do not close iterators. A limit, `Unsupported` or heap
//! fault runs no more JS. Any other object is a record (an enumerable symbol key is a `TypeError`). Caps are checked
//! before growth, and a byte view with more keys than `max_headers` is refused before its keys are listed. Existing Headers inputs
//! read their iterator too. A finished iterator is not sticky: it sees later headers (as in Node).
//! Deviations: `statusText` of a network response is "" (the client drops the reason phrase). `Headers.forEach` uses a
//! snapshot of sorted, combined entries. Timeouts are the client's (120 s
//! a reply). A request that already started its blocking I/O cannot be interrupted; [`Browser::abort_fetches`] only rejects
//! requests that are still queued.
//! Cache (`Client::send_once_mode`, the cache that scripts and styles use): a GET with cookies on, or of a CORS request (it carries `Origin`: a copy for each origin, with and without cookies), and no `Authorization`,
//! `Range`, condition or cache header of its own reads and writes the client cache, by `cache`: `default`, `force-cache` (a fresh reply answers; a
//! stale one goes to the network), `no-cache` (always the network, then stored), `reload` (network, then stored), `no-store` (neither), `only-if-cached` (fresh or `TypeError`;
//! `same-origin` mode only). A reply from the cache has a record like one from the server (`Rec.cached`, completion, capture). Only a 200 with an explicit `max-age` (or a validator) is stored, whole. A `credentials: "omit"` request of the document origin,
//! a request that a rule matches and a stream always go to the network. The request headers `Cache-Control` and `Pragma` that the standard adds to
//! `reload`, `no-cache` and `no-store` are not sent.
//! `signal` (`browser_abort.rs`): an aborted signal rejects the promise with its reason at once; a later abort rejects a request that is still queued. A request that runs its blocking I/O is not interrupted. `request.signal` is a new signal that follows `init.signal`.
//!
//! Not browser-verified except against Node for the pure parts (`tools/js/fetch_oracle.mjs`).

pub(crate) use crate::resources::{metadata_site, potentially_trustworthy};
use crate::eng::{Eng, Fault, KeyKind, Ops, Val};
use crate::browser::{Browser, Dom, IdMap, Owner, R};
use crate::browser_scoped::*;
use crate::browser_navigation_url::form_serialize;
use crate::browser_streams as streams;
use crate::js_limits::LimitKind;
use bare_js_api::{Args, Engine, Error as AErr, HostFn, Local, Persistent, Traced, Type};
use bare_net::http::{CacheMode, Client, Cookies, Ctx, Method, Request as NetRequest};
use bare_net::parallel::Task;
use bare_url::{Scheme, Url};
use std::cell::{Cell, OnceCell, RefCell};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A queue shorter than this takes a request without a sum of the bytes of its requests (`FetchLimits::max_pending_bytes`).
const FREE_PENDING: usize = 64;

/// Bytes of the URL and the headers of a request (`FetchLimits::max_pending_bytes`).
fn meta_bytes(url: &Url, headers: &[(String, String)]) -> usize {
    url.host.len() + url.path.len() + headers.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>()
}

/// Does one more request fit the byte bound of the queue? Only a queue of `FREE_PENDING` requests or more sums its bytes.
fn pending_fits<E: Eng>(st: &FetchState<E>, lim: &FetchLimits, add: usize) -> bool {
    st.queue.len() < FREE_PENDING || st.queue.iter().map(Pending::meta_bytes).sum::<usize>().saturating_add(add) <= lim.max_pending_bytes
}

/// Hard bounds of the fetch layer. Each is checked before the thing grows.
#[derive(Clone, Copy, Debug)]
pub struct FetchLimits {
    /// Requests that wait for `run_network_tasks`. A page that calls `fetch` many times in one task (gitlab: 64) needs all of them queued,
    /// as in Chrome. The queue is also bounded by `max_pending_bytes`.
    pub max_pending: usize,
    /// Bytes of the URLs and headers of the queued requests. Their bodies count in `max_retained`. Checked once the queue holds `FREE_PENDING`
    /// requests (fewer hold at most `FREE_PENDING` x (`max_url_bytes` + `max_header_bytes`)).
    pub max_pending_bytes: usize,
    /// Requests started in the life of the browser.
    pub max_started: u64,
    pub max_url_bytes: usize,
    pub max_request_body: usize,
    pub max_response_body: usize,
    /// Body bytes held by all Request/Response objects and queued requests together.
    pub max_retained: usize,
    /// Live Headers, Request, Response, stream and reader objects.
    pub max_objects: usize,
    pub max_readers: usize,
    /// Entries and bytes of one Headers.
    pub max_headers: usize,
    pub max_header_bytes: usize,
    pub max_redirects: usize,
    /// Size of one chunk of a reader.
    pub chunk_bytes: usize,
    /// Kept diagnostics. The oldest is dropped (and counted).
    pub max_diag: usize,
}

impl Default for FetchLimits {
    fn default() -> Self {
        FetchLimits {
            max_pending: 1024,
            max_pending_bytes: 8 << 20,
            max_started: 1 << 16,
            max_url_bytes: 8 << 10,
            max_request_body: 8 << 20,
            max_response_body: 16 << 20,
            max_retained: 64 << 20,
            max_objects: 1 << 14,
            max_readers: 256,
            max_headers: 128,
            max_header_bytes: 64 << 10,
            max_redirects: 20,
            chunk_bytes: 64 << 10,
            max_diag: 64,
        }
    }
}

/// What `configure_fetch` takes. `base_url: None` keeps the network closed.
pub struct FetchConfig {
    /// The document URL. Its origin is the only origin `fetch` may reach, and relative URLs resolve against it.
    pub base_url: Option<String>,
    /// The HTTP client: pool, TLS roots. `Client::new()` trusts the OS roots; a test passes `Client::with_roots`.
    pub client: Client,
    pub limits: FetchLimits,
}

/// Counters for tests and the load tool.
#[derive(Clone, Copy, Debug, Default)]
pub struct FetchStats {
    pub pending: usize,
    pub objects: usize,
    pub readers: usize,
    pub retained_bytes: usize,
    pub queued_bytes: usize,
    pub started: u64,
    pub dropped_diagnostics: u64,
}

// ---------------------------------------------------------------------------------------------- state

#[derive(Clone, Copy, PartialEq, Eq)]
enum Guard {
    None,
    Request,
    Response,
    Immutable,
}

#[derive(Clone)]
struct HeaderList {
    guard: Guard,
    /// Lowercase name and value, in insertion order.
    list: Vec<(String, String)>,
}

enum HErr {
    Immutable,
    Limit(&'static str),
}

const FORBIDDEN: [&str; 21] = [
    "accept-charset", "accept-encoding", "access-control-request-headers", "access-control-request-method", "connection", "content-length", "cookie", "cookie2",
    "date", "dnt", "expect", "host", "keep-alive", "origin", "referer", "set-cookie", "te", "trailer", "transfer-encoding", "upgrade", "via",
];

pub(crate) fn forbidden_request(n: &str) -> bool {
    FORBIDDEN.contains(&n) || n.starts_with("proxy-") || n.starts_with("sec-")
}

impl HeaderList {
    fn new(guard: Guard) -> HeaderList {
        HeaderList { guard, list: Vec::new() }
    }

    /// A name the guard silently ignores (as a browser does).
    fn ignored(&self, n: &str) -> bool {
        match self.guard {
            Guard::Request => forbidden_request(n),
            Guard::Response => n == "set-cookie" || n == "set-cookie2",
            _ => false,
        }
    }

    fn check(&self, lim: &FetchLimits, add: usize) -> Result<(), HErr> {
        if self.guard == Guard::Immutable {
            return Err(HErr::Immutable);
        }
        let bytes: usize = self.list.iter().map(|(n, v)| n.len() + v.len()).sum();
        if self.list.len() >= lim.max_headers {
            return Err(HErr::Limit("fetch-headers"));
        }
        if bytes + add > lim.max_header_bytes {
            return Err(HErr::Limit("fetch-header-bytes"));
        }
        Ok(())
    }

    fn append(&mut self, lim: &FetchLimits, n: String, v: String) -> Result<(), HErr> {
        if self.guard == Guard::Immutable {
            return Err(HErr::Immutable);
        }
        if self.ignored(&n) {
            return Ok(());
        }
        self.check(lim, n.len() + v.len())?;
        self.list.push((n, v));
        Ok(())
    }

    fn set(&mut self, lim: &FetchLimits, n: String, v: String) -> Result<(), HErr> {
        if self.guard == Guard::Immutable {
            return Err(HErr::Immutable);
        }
        if self.ignored(&n) {
            return Ok(());
        }
        let first = self.list.iter().position(|(k, _)| *k == n);
        match first {
            Some(i) => {
                let kept: usize = self.list.iter().filter(|(k, _)| k != &n).map(|(k, v)| k.len() + v.len()).sum();
                if kept.saturating_add(n.len()).saturating_add(v.len()) > lim.max_header_bytes {
                    return Err(HErr::Limit("fetch-header-bytes"));
                }
                self.list[i].1 = v;
                let mut seen = false;
                self.list.retain(|(k, _)| *k != n || !std::mem::replace(&mut seen, true));
                // `retain` keeps the first match (the one we just changed) and drops the rest.
                Ok(())
            }
            None => self.append(lim, n, v),
        }
    }

    fn delete(&mut self, n: &str) -> Result<(), HErr> {
        if self.guard == Guard::Immutable {
            return Err(HErr::Immutable);
        }
        if !self.ignored(n) {
            self.list.retain(|(k, _)| k != n);
        }
        Ok(())
    }

    fn get(&self, n: &str) -> Option<String> {
        let mut it = self.list.iter().filter(|(k, _)| k == n).map(|(_, v)| v.as_str());
        let first = it.next()?;
        Some(it.fold(first.to_string(), |a, v| a + ", " + v))
    }

    /// Entry `i` of `sorted()`, without copying the others (a live iterator asks again at each step).
    fn nth_sorted(&self, i: usize) -> Option<(String, String)> {
        let mut names: Vec<&String> = self.list.iter().map(|(k, _)| k).collect();
        names.sort_unstable();
        names.dedup();
        let n = names.get(i)?;
        Some(((*n).clone(), self.get(n).unwrap_or_default()))
    }

    /// Sorted by name, one entry for each name with the values joined by ", " (the iteration order of the standard).
    fn sorted(&self) -> Vec<(String, String)> {
        let mut names: Vec<&String> = self.list.iter().map(|(k, _)| k).collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(|n| (n.clone(), self.get(n).unwrap_or_default())).collect()
    }
}

/// The bytes of a body init and the content type it implies.
pub(crate) type BodyInit = (Rc<Vec<u8>>, Option<Cow<'static, str>>);

/// A body that is in memory. `None` bytes is a `null` body or a body that was consumed.
struct Body {
    bytes: Option<Rc<Vec<u8>>>,
    /// Offset of the next chunk a reader hands out.
    pos: usize,
    /// Disturbed: a text/json/arrayBuffer call, a read or a cancel happened.
    used: bool,
    locked: bool,
}

impl Body {
    fn new(bytes: Option<Rc<Vec<u8>>>) -> Body {
        Body { bytes, pos: 0, used: false, locked: false }
    }

    fn len(&self) -> usize {
        self.bytes.as_ref().map_or(0, |b| b.len())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Redirect {
    Follow,
    Error,
    Manual,
}

/// The request mode of the Fetch Standard.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cors,
    NoCors,
    SameOrigin,
}

impl Mode {
    fn of(s: &str) -> Mode {
        match s {
            "no-cors" => Mode::NoCors,
            "same-origin" => Mode::SameOrigin,
            _ => Mode::Cors,
        }
    }
}

/// What `run_one` needs for CORS. A request to the origin of the document has `doc: None` and costs one origin compare, at queue time.
struct Cors {
    mode: Mode,
    /// `credentials: "include"` or `withCredentials`.
    include: bool,
    /// `credentials: "omit"`: no cookie goes and no cookie is stored, also for the document origin.
    omit: bool,
    /// The origin of the document, for a request to another origin. `None`: the first URL is the document origin.
    doc: Option<Url>,
    /// The request is not sent: the text for the console.
    blocked: Option<String>,
    /// For the console text: `fetch` or `XMLHttpRequest`.
    api: &'static str,
    /// The document URL, for the `Referer` header (`resources::referrer`). `None`: no header.
    page: Option<Url>,
    /// The `integrity` metadata of a `fetch` (`sri_match`). `None`: no check.
    integrity: Option<String>,
    /// The `cache` option of the request.
    cache: CacheMode,
}

impl Clone for Cors {
    fn clone(&self) -> Cors {
        Cors { mode: self.mode, include: self.include, omit: self.omit, doc: self.doc.as_ref().map(dup), blocked: self.blocked.clone(), api: self.api, page: self.page.as_ref().map(dup), integrity: self.integrity.clone(), cache: self.cache }
    }
}

impl Cors {
    fn same(api: &'static str) -> Cors {
        Cors { mode: Mode::Cors, include: false, omit: false, doc: None, blocked: None, api, page: None, integrity: None, cache: CacheMode::Default }
    }
}

struct Common<E: Eng> {
    headers: Traced<E::Raw>,
    body: Body,
}

struct ReqData<E: Eng> {
    c: Common<E>,
    method: String,
    url: Url,
    redirect: Redirect,
    credentials: &'static str,
    mode: &'static str,
    integrity: String,
    cache: CacheMode,
    /// The signal that follows `init.signal`, made on the first read of `request.signal` or at construction.
    signal: Option<Traced<E::Raw>>,
}

struct RespData<E: Eng> {
    c: Common<E>,
    status: u16,
    status_text: String,
    url: String,
    redirected: bool,
    ty: &'static str,
    stream: Option<Traced<E::Raw>>,
}

/// An entry of a fetch object: the object's host key (`Owner::Fetch`) and its data.
struct Ent<E: Eng> {
    key: u32,
    f: F<E>,
}

enum F<E: Eng> {
    Headers(HeaderList),
    Request(ReqData<E>),
    Response(RespData<E>),
    /// The `body` of a response. Holds the response.
    Stream(Traced<E::Raw>),
    /// `closed` is the promise of the `closed` property, made on its first read.
    Reader { stream: Traced<E::Raw>, released: bool, closed: Option<Traced<E::Raw>> },
    /// A live iterator of a Headers: the position in the sorted, combined list, read again at each step.
    HeadersIter { headers: Traced<E::Raw>, idx: usize, kind: u8 },
}

/// A request that waits for `run_network_tasks`. Plain Rust data and one persistent handle, which is a root until the request ends.
struct Pending<E: Eng> {
    /// The promise of a `fetch`, or the `XMLHttpRequest` object of `xhr`.
    root: Persistent,
    method: Method,
    url: Url,
    headers: Vec<(String, String)>,
    body: Option<Rc<Vec<u8>>>,
    redirect: Redirect,
    cors: Cors,
    /// An `XMLHttpRequest` and its request generation (`browser_xhr.rs`). Then `root` holds the object.
    xhr: Option<(E::Obj, u64)>,
    /// When it was queued: its age for `Page::pending`, and its queue wait for the trace. `None` for a `blob:` reply (no I/O).
    queued: Option<std::time::Instant>,
    /// Its I/O, started on a worker thread before its turn (see `start_queued`). The outcome and the diagnostics. `None`: the job
    /// did not send it (the bodies that wait were at the cap, or the page is gone); the page thread sends it at its turn.
    #[allow(clippy::type_complexity)] // A one-off tuple: a named alias would add nothing.
    started: Option<Task<Option<(Outcome, Vec<String>, std::time::Instant)>>>,
}

/// What a worker thread needs to send a queued request. It owns its data: a `Pending` holds values of the realm.
struct Wire {
    method: Method,
    url: Url,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    redirect: Redirect,
    cors: Cors,
    queued: Option<std::time::Instant>,
}

/// What `run_one` needs to send a request: borrowed from a `Pending` or from a `Wire`.
struct Parts<'a> {
    method: Method,
    url: &'a Url,
    headers: &'a [(String, String)],
    body: Option<&'a [u8]>,
    redirect: Redirect,
    cors: &'a Cors,
}

impl Wire {
    fn parts(&self) -> Parts<'_> {
        Parts { method: self.method, url: &self.url, headers: &self.headers, body: self.body.as_deref(), redirect: self.redirect, cors: &self.cors }
    }
}

impl<E: Eng> Pending<E> {
    /// Bytes of the URL and the headers (the body counts in `FetchState::queued_bytes`).
    fn meta_bytes(&self) -> usize {
        meta_bytes(&self.url, &self.headers)
    }

    fn parts(&self) -> Parts<'_> {
        Parts { method: self.method, url: &self.url, headers: &self.headers, body: self.body.as_ref().map(|b| b.as_slice()), redirect: self.redirect, cors: &self.cors }
    }

    fn wire(&self) -> Wire {
        Wire { method: self.method, url: dup(&self.url), headers: self.headers.clone(), body: self.body.as_deref().cloned(), redirect: self.redirect, cors: self.cors.clone(), queued: self.queued }
    }
}

#[derive(Default)]
struct FetchState<E: Eng> {
    objs: IdMap<<E as Eng>::Obj, Ent<E>>,
    queue: VecDeque<Pending<E>>,
    base: Option<Url>,
    retained: usize,
    queued_bytes: usize,
    readers: usize,
    started: u64,
    diag: VecDeque<String>,
    dropped_diag: u64,
    halted: Option<Fault<E>>,
    /// Body bytes of the replies that workers read and that wait for their turn. `usize::MAX` once the page is gone.
    done: Arc<AtomicUsize>,
    /// Open event streams (`queue_xhr_stream`). They are not in `queue`.
    streams: Vec<OpenStream<E>>,
    /// Live: started GETs that waited for their reply longer than `DETACH_AFTER` (a long-poll). They left `queue` so that they do not
    /// hold the requests behind them or the settle (`sync_detached`). A reply that came goes back to the front of `queue`.
    detached: Vec<Pending<E>>,
}

/// What the thread of an event stream (`run_stream`) sends to the page.
pub(crate) enum StreamMsg {
    /// The status and the headers (an `Outcome::Done` with an empty body), or why the request failed.
    Head(Outcome),
    /// Body bytes, as they came.
    Chunk(Vec<u8>),
    /// The end of the body: `None` when the server ended it, else the cause.
    End(Option<String>),
}

/// An event stream: an `XMLHttpRequest` or a `fetch` reply whose body is read on its own thread and given to the page as it comes.
/// Dropping it drops the receiver, so the thread ends at its next chunk (or at the read timeout of the connection).
struct OpenStream<E: Eng> {
    /// The `XMLHttpRequest`, or `None` for a `fetch`.
    x: Option<(E::Obj, u64)>,
    /// Keeps the `XMLHttpRequest` object alive while the stream is open. For a `fetch`: the controller of its `response.body`.
    root: Rc<Persistent>,
    url: Url,
    rx: std::sync::mpsc::Receiver<StreamMsg>,
    /// Messages taken from `rx` and not delivered yet.
    got: VecDeque<StreamMsg>,
    /// When it opened (its age for `Page::pending`).
    since: std::time::Instant,
}

/// The position of the request to settle next: the first one, or on a live page the first that is ready (not started, or its reply is in).
fn next_ready<E: Eng>(queue: &VecDeque<Pending<E>>, live: bool) -> Option<usize> {
    let ready = |p: &Pending<E>| p.started.as_ref().is_none_or(|t| t.done());
    if live { queue.iter().position(ready) } else { queue.front().map(|_| 0) }
}

/// Open event streams on a page, as the 6 connections of Chrome to one HTTP/1.1 host. One more fails with a network error.
const MAX_STREAMS: usize = 6;
/// Live: a started GET that has no reply after this long is a long-poll and leaves the ordered queue (`Dom::sync_detached`).
const DETACH_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
/// Body bytes of one event stream. A stream that passes it ends with a network error (an `EventSource` then connects again).
const STREAM_BYTES: usize = 1 << 20;

#[derive(Clone, Copy)]
enum Pr {
    Headers,
    Request,
    Response,
    Stream,
    Reader,
    HeadersIter,
}

/// The fetch state of one `Dom`.
pub(crate) struct Fetch<E: Eng> {
    st: RefCell<FetchState<E>>,
    lim: Cell<FetchLimits>,
    pub(crate) client: RefCell<Client>,
    protos: OnceCell<[E::Obj; 6]>,
    /// The prototypes, constructors and templates of this realm. Handles keep them alive; `protos` and the other fields hold their ids.
    fixed: RefCell<Vec<Persistent>>,
    pub(crate) json_parse: OnceCell<Persistent>,
    json_stringify: OnceCell<Persistent>,
    /// The function of `shims/drain.js`, made at the first read of a stream body.
    drain: OnceCell<Persistent>,
    /// Live (the window and the control interface): each request starts on a worker at once, and `run_network_tasks` takes only the
    /// replies that are in. Off: a request that is not in is waited for (a test or a headless run settles the page).
    pub(crate) live: Cell<bool>,
    /// Open WebSockets (`browser_websocket.rs`), and the id of the next one.
    pub(crate) sockets: RefCell<Vec<crate::browser_websocket::Socket>>,
    pub(crate) next_socket: Cell<u32>,
    /// WebRTC connections of the page (`browser_webrtc.rs`).
    pub(crate) webrtc: RefCell<crate::browser_webrtc::Page>,
}

impl<E: Eng> Default for Fetch<E> {
    fn default() -> Fetch<E> {
        let mut client = Client::new();
        client.set_identity(crate::browser_web::wire_identity(None));
        Fetch { st: RefCell::default(), lim: Cell::new(FetchLimits::default()), client: RefCell::new(client), protos: OnceCell::new(), fixed: RefCell::default(), json_parse: OnceCell::new(), json_stringify: OnceCell::new(), drain: OnceCell::new(), live: Cell::new(false), sockets: RefCell::default(), next_socket: Cell::new(0), webrtc: RefCell::default() }
    }
}

impl<E: Eng> Drop for Fetch<E> {
    /// A queued job that has not begun does not send its request: the page is gone, and the workers serve the next document.
    fn drop(&mut self) {
        self.st.borrow().done.store(usize::MAX, Ordering::Relaxed);
    }
}

/// Queued GET and HEAD requests that may run on the workers at once. The workers run `MAX_WORKERS` of them at a time, in order.
const AHEAD: usize = 32;

/// A traced reference to the object `o`.
fn edge<E: Eng>(it: &E::Vm, o: E::Obj) -> Traced<E::Raw> {
    it.trace_value(E::obj_raw(o))
}

/// `edge` for code of the new form, which holds no `Interp`.
fn edge_of<E: Eng>(o: E::Obj) -> Traced<E::Raw> {
    Traced::from_raw(E::obj_raw(o))
}

/// The object of a traced reference that `edge` made.
fn oid<E: Eng>(t: &Traced<E::Raw>) -> E::Obj {
    match E::kind(*t.raw()) {
        Val::Object(o) => o,
        _ => unreachable!("an edge of a fetch object is an object"),
    }
}

// ------------------------------------------------------------------------------------ GC hooks

/// The references of the owner `Owner::Fetch(owner)`.
pub(crate) fn trace<E: Eng>(d: &Dom<E>, owner: E::Obj, t: &mut bare_js_api::Tracer<'_, E::Raw>) {
    match d.fetch.st.borrow().f_get(&owner) {
        Some(F::Request(r)) => {
            t.visit(&r.c.headers);
            if let Some(s) = &r.signal {
                t.visit(s);
            }
        }
        Some(F::Response(r)) => {
            t.visit(&r.c.headers);
            if let Some(s) = &r.stream {
                t.visit(s);
            }
        }
        Some(F::Reader { stream, closed, .. }) => {
            t.visit(stream);
            if let Some(p) = closed {
                t.visit(p);
            }
        }
        Some(F::Stream(o)) | Some(F::HeadersIter { headers: o, .. }) => t.visit(o),
        _ => {}
    }
}

/// Call after the dead keys are released. One pass over the entries: the entries of dead owners go, and their bytes and readers
/// leave the totals.
pub(crate) fn prune<E: Eng>(d: &Dom<E>, st: &crate::browser::State<E>) {
    let mut f = d.fetch.st.borrow_mut();
    let f = &mut *f;
    let (retained, readers) = (&mut f.retained, &mut f.readers);
    f.objs.retain(|_, e| {
        if st.owners.get(e.key).is_some() {
            return true;
        }
        match &e.f {
            F::Request(r) => *retained -= r.c.body.len(),
            F::Response(r) => *retained -= r.c.body.len(),
            F::Reader { .. } => *readers -= 1,
            _ => {}
        }
        false
    });
}

impl<E: Eng> FetchState<E> {
    fn f_get(&self, o: &E::Obj) -> Option<&F<E>> {
        self.objs.get(o).map(|e| &e.f)
    }

    fn f_get_mut(&mut self, o: &E::Obj) -> Option<&mut F<E>> {
        self.objs.get_mut(o).map(|e| &mut e.f)
    }

    fn diag(&mut self, lim: &FetchLimits, text: String) {
        if lim.max_diag == 0 {
            self.dropped_diag = self.dropped_diag.saturating_add(1);
            return;
        }
        if self.diag.len() >= lim.max_diag {
            self.diag.pop_front();
            self.dropped_diag += 1;
        }
        self.diag.push_back(text);
    }
}

fn dup(u: &Url) -> Url {
    Url { scheme: u.scheme, host: u.host.clone(), port: u.port, path: u.path.clone() }
}

/// `scheme://host:port`, no path and no query: safe for a diagnostic.
pub(crate) fn origin(u: &Url) -> String {
    if crate::browser_doc_url::is_opaque(u) {
        return "null".into();
    }
    let u = Url { scheme: u.scheme, host: u.host.clone(), port: u.port, path: String::new() };
    u.to_string()
}

// ---------------------------------------------------------------------------------------------- Dom side

impl<E: Eng> Dom<E> {
    /// The body bytes of the requests that wait in the queue (`navigator.sendBeacon` checks its quota against them).
    pub(crate) fn queued_body_bytes(&self) -> usize {
        self.fetch.st.borrow().queued_bytes
    }

    /// `Browser::survive`: the network tasks stopped on a script budget; let them run again.
    pub(crate) fn clear_budget_halt_fetch(&self) {
        let mut s = self.fetch.st.borrow_mut();
        if s.halted.as_ref().is_some_and(crate::browser::is_budget) {
            s.halted = None;
        }
    }

    /// Requests that wait for `run_network_tasks` (`fetch` and XHR).
    pub(crate) fn fetch_queued(&self) -> usize {
        self.fetch.st.borrow().queue.len()
    }

    /// Start the I/O of the first queued requests on worker threads, so that they run together. They settle in the order of the queue,
    /// as before: only the waiting is shared. Up to `AHEAD` are started, and `MAX_WORKERS` of them run at once: a slow reply holds one
    /// worker, and the others go on with the requests after it. A job does not send its request while the bodies that wait for their
    /// turn hold `max_retained` bytes; the page thread sends it at its turn. So the result does not change, only the time.
    /// A request that is not a GET or a HEAD may change the server. It runs when all before it are done, on the thread that settles
    /// it (a worker gains nothing: nothing after it starts before it is done), so the server sees these requests in the order of the script.
    /// Live: every queued request starts at once, also one alone and one that is not a GET or a HEAD, and each settles when its reply
    /// is in (`fetch_ready`), as in a browser: a request that hangs does not hold the requests after it.
    /// A live page calls this as it queues a request (`queue_now`), so a busy script thread does not hold the request back.
    pub(crate) fn start_queued(&self) {
        let live = self.fetch.live.get();
        if !live && self.fetch.st.borrow().queue.len() < 2 {
            // One request alone gains nothing from a worker thread: this thread makes it.
            return;
        }
        let (lim, client) = (self.fl(), self.fetch.client.borrow());
        if !live && !client.parallel_pays() {
            return;
        }
        let mut st = self.fetch.st.borrow_mut();
        let st = &mut *st;
        for p in st.queue.iter_mut().take(AHEAD) {
            if !p.method.safe() && !live {
                break;
            }
            if p.started.is_none() {
                let (wire, done) = (p.wire(), st.done.clone());
                p.started = Some(client.spawn_at(wire.queued, move |client| {
                    if done.load(Ordering::Relaxed) >= lim.max_retained {
                        return None;
                    }
                    if let Some(t) = wire.queued {
                        bare_net::trace::wanted(t);
                    }
                    let mut diag = Vec::new();
                    let out = run_one(client, &lim, wire.parts(), &mut diag);
                    if let Outcome::Done { body, .. } = &out {
                        // Saturating: `usize::MAX` marks a page that is gone (`Drop for Fetch`).
                        let _ = done.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |d| Some(d.saturating_add(body.len())));
                    }
                    Some((out, diag, std::time::Instant::now()))
                }));
            }
        }
    }

    /// Live: move the long-polls (XHR only: a slow `fetch` still holds the page) out of the queue and the replies that came back into it. A started XHR GET with no body and no reply
    /// after `DETACH_AFTER` is detached: the requests behind it no longer wait for it, and the page can settle with it open. At most
    /// `MAX_WORKERS - 1` are detached, so a worker stays free. Its I/O is not restarted: the body is never sent twice.
    pub(crate) fn sync_detached(&self) {
        if !self.fetch.live.get() {
            return;
        }
        let mut st = self.fetch.st.borrow_mut();
        let st = &mut *st;
        let mut i = 0;
        while i < st.detached.len() {
            if st.detached[i].started.as_ref().is_none_or(|t| t.done()) {
                let p = st.detached.remove(i);
                st.queue.push_front(p);
            } else {
                i += 1;
            }
        }
        let mut i = 0;
        while i < st.queue.len() && st.detached.len() < bare_net::parallel::MAX_WORKERS - 1 {
            let p = &st.queue[i];
            if p.xhr.is_some() && matches!(p.method, Method::Get) && p.body.is_none() && p.started.as_ref().is_some_and(|t| !t.done()) && p.queued.is_some_and(|q| q.elapsed() >= DETACH_AFTER) {
                let p = st.queue.remove(i).expect("position");
                st.detached.push(p);
            } else {
                i += 1;
            }
        }
    }

    /// A live page sends a request as soon as it is queued, not at its next network turn: scripts may keep the thread busy for
    /// seconds. The reply still settles at a turn, in the order of the queue.
    fn queue_now(&self) {
        if self.fetch.live.get() {
            self.start_queued();
        }
    }

    pub(crate) fn fl(&self) -> FetchLimits {
        self.fetch.lim.get()
    }

    fn fproto(&self, p: Pr) -> E::Obj {
        self.fetch.protos.get().expect("installed")[p as usize]
    }

    /// Reserve room for a new object (and `bytes` of body) before it is made.
    fn reserve(&self, it: &mut E::Vm, objects: usize, bytes: usize) -> R<E, ()> {
        let lim = self.fl();
        let st = self.fetch.st.borrow();
        if st.objs.len() + objects > lim.max_objects {
            return Err(self.lim("fetch-objects"));
        }
        if st.retained.saturating_add(st.queued_bytes).saturating_add(bytes) > lim.max_retained {
            return Err(self.lim("fetch-retained"));
        }
        drop(st);
        it.charge_o(objects as u64 + (bytes / 64) as u64)
    }

    fn add_obj(&self, it: &mut E::Vm, p: Pr, f: F<E>) -> R<E, E::Obj> {
        self.add_obj_in(it, self.fproto(p), f)
    }

    /// Like `add_obj` with the prototype `proto` (a subclass instance).
    fn add_obj_in(&self, it: &mut E::Vm, proto: E::Obj, f: F<E>) -> R<E, E::Obj> {
        let o = self.obj(it, proto)?;
        let k = self.st.borrow_mut().owners.key(Owner::Fetch(o));
        it.set_host_owner_obj(o, k);
        let mut st = self.fetch.st.borrow_mut();
        match &f {
            F::Request(r) => st.retained += r.c.body.len(),
            F::Response(r) => st.retained += r.c.body.len(),
            F::Reader { .. } => st.readers += 1,
            _ => {}
        }
        st.objs.insert(o, Ent { key: k, f });
        Ok(o)
    }

    fn headers_obj(&self, it: &mut E::Vm, list: HeaderList) -> R<E, E::Obj> {
        self.headers_obj_in(it, self.fproto(Pr::Headers), list)
    }

    fn headers_obj_in(&self, it: &mut E::Vm, proto: E::Obj, list: HeaderList) -> R<E, E::Obj> {
        self.reserve(it, 1, 0)?;
        self.add_obj_in(it, proto, F::Headers(list))
    }

    fn herr(&self, it: &mut E::Vm, e: HErr) -> Fault<E> {
        match e {
            HErr::Immutable => it.type_error_o("Headers are immutable"),
            HErr::Limit(n) => self.lim(n),
        }
    }

    fn header_name(&self, it: &mut E::Vm, v: E::Raw) -> R<E, String> {
        let s = self.string_arg(it, v)?;
        self.normalize_header_name(it, s)
    }

    fn normalize_header_name(&self, it: &mut E::Vm, s: String) -> R<E, String> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) {
            return Err(it.type_error_o("Invalid header name"));
        }
        Ok(s.to_ascii_lowercase())
    }

    fn normalize_header_value(&self, it: &mut E::Vm, s: String) -> R<E, String> {
        let t = s.trim_matches(['\t', '\n', '\r', ' ']);
        if t.chars().any(|c| matches!(c, '\0' | '\r' | '\n') || c as u32 > 0xFF) {
            return Err(it.type_error_o("Invalid header value"));
        }
        if !t.is_ascii() {
            return Err(Fault::Unsupported("non-ASCII header value (the wire encoding is not Latin-1 safe)"));
        }
        Ok(t.to_string())
    }

    /// One element of a sequence init: an object that is iterable and holds exactly two values, a name and a value. Each is
    /// checked when it is read. At most three values are read (a longer or endless iterable is a `TypeError`).
    fn init_pair(&self, it: &mut E::Vm, x: E::Raw) -> R<E, (String, String)> {
        const BAD: &str = "Invalid header pair: a header is [name, value]";
        if !matches!(E::kind(x), Val::Object(_)) {
            return Err(it.type_error_o("Invalid header pair"));
        }
        let Some(mut inner) = it.host_iter_open(x)? else { return Err(it.type_error_o(BAD)) };
        let (mut name, mut value, mut n) = (None, None, 0);
        loop {
            let step = match it.host_iter_next(&mut inner) {
                Ok(Some(_)) if n == 2 => {
                    let e = it.type_error_o(BAD);
                    return Err(e);
                }
                Ok(Some(v)) if n == 0 => self.string_arg(it, v).map(|s| {
                    name = Some(s);
                    true
                }),
                Ok(Some(v)) => self.string_arg(it, v).map(|s| {
                    value = Some(s);
                    true
                }),
                Ok(None) => Ok(false),
                Err(e) => Err(e),
            };
            match step {
                Ok(true) => n += 1,
                Ok(false) => break,
                Err(e) => return Err(e),
            }
        }
        match (name, value) {
            (Some(a), Some(b)) => Ok((a, b)),
            _ => Err(it.type_error_o(BAD)),
        }
    }

    /// The caps of a `HeadersInit` that is being read, before the next pair is made: entries, then bytes.
    fn init_room(&self, out: &[(String, String)], bytes: usize, add: usize) -> R<E, ()> {
        let lim = self.fl();
        if add == 0 && out.len() >= lim.max_headers {
            return Err(self.lim("fetch-headers"));
        }
        if bytes.saturating_add(add) > lim.max_header_bytes {
            return Err(self.lim("fetch-header-bytes"));
        }
        Ok(())
    }

    /// `(name, value)` pairs of a `HeadersInit`: a Headers, a sequence of pairs (anything with `Symbol.iterator`, read once)
    /// or a record. Nothing is stored yet. Existing Headers use the same iterator path.
    fn init_pairs(&self, it: &mut E::Vm, init: E::Raw) -> R<E, Vec<(String, String)>> {
        let Val::Object(o) = E::kind(init) else { return Err(it.type_error_o("Headers init is not an object or a sequence")) };
        let (mut out, mut bytes) = (Vec::new(), 0usize);
        if let Some(mut outer) = it.host_iter_open(init)? {
            loop {
                let step = (|| {
                    let Some(x) = it.host_iter_next(&mut outer)? else { return Ok(false) };
                    self.init_room(&out, bytes, 0)?;
                    let (n, v) = self.init_pair(it, x)?;
                    self.init_room(&out, bytes, n.len() + v.len())?;
                    bytes += n.len() + v.len();
                    out.push((n, v));
                    Ok(true)
                })();
                match step {
                    Ok(true) => {}
                    Ok(false) => return Ok(out),
                    Err(e) => return Err(e),
                }
            }
        }
        // A byte view lists one key for each byte: refuse a long one before the list is made.
        if it.h_view_parts(o).is_some_and(|(_, _, len)| len > self.fl().max_headers) {
            return Err(self.lim("fetch-headers"));
        }
        let keys = it.h_own_keys(o)?;
        if keys.len() > self.fl().max_headers {
            return Err(self.lim("fetch-headers"));
        }
        for k in keys {
            it.charge_o(1)?;
            let enumerable = it.h_peek_own(o, k)?.is_some_and(|p| p.enumerable());
            if !enumerable {
                continue;
            }
            if matches!(E::key_kind(k), KeyKind::Symbol(_)) {
                return Err(it.type_error_o("Cannot convert a Symbol value to a string"));
            }
            let name = it.h_key_to_value(k)?;
            let v = it.get_value(init, k)?;
            let (n, v) = (self.header_name(it, name)?, self.string_arg(it, v)?);
            self.init_room(&out, bytes, n.len() + v.len())?;
            bytes += n.len() + v.len();
            out.push((n, v));
        }
        Ok(out)
    }

    fn fill(&self, it: &mut E::Vm, list: &mut HeaderList, init: E::Raw) -> R<E, ()> {
        if matches!(E::kind(init), Val::Undefined) {
            return Ok(());
        }
        let lim = self.fl();
        for (n, v) in self.init_pairs(it, init)? {
            let n = self.normalize_header_name(it, n)?;
            let v = self.normalize_header_value(it, v)?;
            list.append(&lim, n, v).map_err(|e| self.herr(it, e))?;
        }
        Ok(())
    }

    fn brand(&self, it: &mut E::Vm, this: E::Raw) -> R<E, E::Obj> {
        match E::kind(this) {
            Val::Object(o) if self.fetch.st.borrow().objs.contains_key(&o) => Ok(o),
            _ => Err(it.type_error_o("Illegal invocation")),
        }
    }

    fn list_len(&self, o: E::Obj) -> usize {
        match self.fetch.st.borrow().f_get(&o) {
            Some(F::Headers(h)) => h.list.len(),
            _ => 0,
        }
    }

    fn list_of(&self, o: E::Obj) -> HeaderList {
        match self.fetch.st.borrow().f_get(&o) {
            Some(F::Headers(h)) => h.clone(),
            _ => HeaderList::new(Guard::None),
        }
    }

    pub(crate) fn fetch_base(&self) -> Option<Url> {
        let configured = self.fetch.st.borrow().base.as_ref().map(dup)?;
        let nav = self.nav.s.borrow();
        // The record of `about:blank` holds the whole URL as its path: the configured base (`doc_url`) is the one to join with.
        Some(nav.entries.get(nav.cur).filter(|e| !e.url.is_alt()).map(|e| dup(&e.url.u)).unwrap_or(configured))
    }

    /// What the URL of a request is joined to: the document URL, moved by `<base href>`.
    pub(crate) fn request_base(&self) -> Option<Url> {
        let page = self.fetch_base()?;
        Some(crate::resources::document_base(&self.doc.borrow(), &page).unwrap_or(page))
    }

    fn resolve_url(&self, it: &mut E::Vm, s: &str) -> R<E, Url> {
        if s.len() > self.fl().max_url_bytes {
            return Err(self.lim("fetch-url"));
        }
        let s = s.trim_matches(|c: char| c <= ' ');
        let r = match &self.request_base() {
            Some(b) => b.join(s),
            None => Url::parse(s),
        };
        match r {
            Ok(u) if u.to_string().len() <= self.fl().max_url_bytes => Ok(u),
            Ok(_) => Err(self.lim("fetch-url")),
            // Another scheme (`ftp:`, `mailto:`, `blob:`) is a network error for this request: the promise rejects, the script goes on.
            Err(_) if crate::browser_navigation_url::scheme_of(s).is_some_and(|(sch, _)| !sch.eq_ignore_ascii_case("http") && !sch.eq_ignore_ascii_case("https")) => Err(it.type_error_o("Failed to fetch")),
            Err(_) => Err(it.type_error_o("Failed to parse URL")),
        }
    }

    /// The bytes of a body init, and its default content type. A copy is charged and bounded before it is made. A body over
    /// `max_request_body` is a `TypeError` (`body_over`): the page made it, so the refusal must not stop the page.
    /// `who` names the call in the error text, e.g. "construct 'Request'".
    pub(crate) fn extract_body(&self, it: &mut E::Vm, v: E::Raw, who: &str) -> R<E, Option<BodyInit>> {
        let lim = self.fl();
        let (bytes, ty): (Vec<u8>, Option<Cow<'static, str>>) = match E::kind(v) {
            Val::Undefined | Val::Null => return Ok(None),
            Val::Object(_) if it.bytes_of(v).is_some() => {
                let n = it.bytes_of(v).map_or(0, <[u8]>::len);
                if n > lim.max_request_body {
                    return Err(body_over(it, who, lim.max_request_body));
                }
                self.reserve(it, 0, n)?;
                (it.bytes_of(v).map(<[u8]>::to_vec).unwrap_or_default(), None)
            }
            Val::Object(_) if let Some(n) = self.web_body_len(v) => {
                if n > lim.max_request_body {
                    return Err(body_over(it, who, lim.max_request_body));
                }
                self.reserve(it, 0, n)?;
                let (bytes, ty) = self.web_body(it, v, lim.max_request_body).map_err(|e| match e {
                    Fault::Limit(LimitKind::Host("fetch-request-body")) => body_over(it, who, lim.max_request_body),
                    e => e,
                })?;
                (bytes, ty.map(Cow::Owned))
            }
            Val::Object(o) if self.nav.s.borrow().params.contains_key(&o) => {
                let s = form_serialize(&self.nav.s.borrow().params[&o].list);
                if s.len() > lim.max_request_body {
                    return Err(body_over(it, who, lim.max_request_body));
                }
                self.reserve(it, 0, s.len())?;
                (s.into_bytes(), Some(Cow::Borrowed("application/x-www-form-urlencoded;charset=UTF-8")))
            }
            Val::Object(_) => {
                let kg = self.key(it, "getReader")?;
                let g = it.get_value(v, kg)?;
                if it.is_callable_value(g) {
                    // `new Response(stream)` takes the streams of this page before it gets here (`response_ctor`).
                    let why = if who.contains("Response") {
                        "the body has a getReader method but is not a ReadableStream of this page"
                    } else {
                        "a ReadableStream body is not supported. bare sends a request body in one piece: pass a string, Blob, ArrayBuffer or FormData"
                    };
                    return Err(it.type_error_o(&format!("Failed to {who}: {why}.")));
                }
                self.text_body(it, v, who)?
            }
            _ => self.text_body(it, v, who)?,
        };
        Ok(Some((Rc::new(bytes), ty)))
    }

    /// A body that is converted to a string (UTF-8, `text/plain`).
    fn text_body(&self, it: &mut E::Vm, v: E::Raw, who: &str) -> R<E, (Vec<u8>, Option<Cow<'static, str>>)> {
        let s = self.string_arg(it, v)?;
        let max = self.fl().max_request_body;
        if s.len() > max {
            return Err(body_over(it, who, max));
        }
        self.reserve(it, 0, s.len())?;
        Ok((s.into_bytes(), Some(Cow::Borrowed("text/plain;charset=UTF-8"))))
    }

    fn prop(&self, it: &mut E::Vm, o: E::Raw, name: &str) -> R<E, E::Raw> {
        let k = self.key(it, name)?;
        it.get_value(o, k)
    }

    /// An enum-like string option: `None` when absent, else one of `allowed` (a `TypeError` otherwise).
    fn choice(&self, it: &mut E::Vm, o: E::Raw, name: &str, allowed: &[&'static str]) -> R<E, Option<&'static str>> {
        let v = self.prop(it, o, name)?;
        if matches!(E::kind(v), Val::Undefined) {
            return Ok(None);
        }
        let s = self.string_arg(it, v)?;
        match allowed.iter().find(|a| **a == s) {
            Some(a) => Ok(Some(a)),
            None => Err(it.type_error_o(&format!("The provided value is not a valid enum value of type {name}"))),
        }
    }
}

impl<E: Eng> Dom<E> {
    /// `reserve` for a handler of the new form.
    fn reserve_s<'s>(&self, s: &mut Sc<'s, E>, objects: usize, bytes: usize) -> Res<'s, ()> {
        let lim = self.fl();
        {
            let st = self.fetch.st.borrow();
            if st.objs.len() + objects > lim.max_objects {
                drop(st);
                return Err(self.lim_s(s, "fetch-objects"));
            }
            if st.retained.saturating_add(st.queued_bytes).saturating_add(bytes) > lim.max_retained {
                drop(st);
                return Err(self.lim_s(s, "fetch-retained"));
            }
        }
        s.charge(objects as u64 + (bytes / 64) as u64)
    }

    /// `add_obj` for a handler of the new form.
    fn add_obj_s<'s>(&self, s: &mut Sc<'s, E>, p: Pr, f: F<E>) -> Res<'s, E::Obj> {
        let o = self.obj_s(s, self.fproto(p))?;
        let k = self.st.borrow_mut().owners.key(Owner::Fetch(o));
        let l = self.obj_local(s, o);
        s.set_host_owner(l, k)?;
        let mut st = self.fetch.st.borrow_mut();
        match &f {
            F::Request(r) => st.retained += r.c.body.len(),
            F::Response(r) => st.retained += r.c.body.len(),
            F::Reader { .. } => st.readers += 1,
            _ => {}
        }
        st.objs.insert(o, Ent { key: k, f });
        Ok(o)
    }

    fn herr_s<'s>(&self, s: &mut Sc<'s, E>, e: HErr) -> AErr<'s> {
        match e {
            HErr::Immutable => s.type_error("Headers are immutable"),
            HErr::Limit(n) => self.lim_s(s, n),
        }
    }

    fn header_name_s<'s>(&self, s: &mut Sc<'s, E>, v: Local<'s>) -> Res<'s, String> {
        let t = self.string_arg_s(s, v)?;
        if t.is_empty() || !t.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) {
            return Err(s.type_error("Invalid header name"));
        }
        Ok(t.to_ascii_lowercase())
    }

    fn header_value_s<'s>(&self, s: &mut Sc<'s, E>, v: Local<'s>) -> Res<'s, String> {
        let t = self.string_arg_s(s, v)?;
        let t = t.trim_matches(['\t', '\n', '\r', ' ']);
        if t.chars().any(|c| matches!(c, '\0' | '\r' | '\n') || c as u32 > 0xFF) {
            return Err(s.type_error("Invalid header value"));
        }
        if !t.is_ascii() {
            return Err(unsupp("non-ASCII header value (the wire encoding is not Latin-1 safe)"));
        }
        Ok(t.to_string())
    }

    fn brand_s<'s>(&self, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, E::Obj> {
        match obj_id::<E>(s, this).filter(|o| self.fetch.st.borrow().objs.contains_key(o)) {
            Some(o) => Ok(o),
            None => Err(s.type_error("Illegal invocation")),
        }
    }

    /// Run `f` on the header list of `this` (a Headers). `f` cannot run JS: it holds the borrow.
    fn on_headers_s<'s, T>(&self, s: &mut Sc<'s, E>, this: Local<'s>, f: impl FnOnce(&mut HeaderList) -> Result<T, HErr>) -> Res<'s, T> {
        let o = self.brand_s(s, this)?;
        let r = match self.fetch.st.borrow_mut().f_get_mut(&o) {
            Some(F::Headers(h)) => f(h),
            _ => return Err(s.type_error("Illegal invocation")),
        };
        match r {
            Ok(v) => Ok(v),
            Err(e) => Err(self.herr_s(s, e)),
        }
    }
}

// ---------------------------------------------------------------------------------------------- Request core

struct Core<E: Eng> {
    method: String,
    url: Url,
    headers: HeaderList,
    body: Option<Rc<Vec<u8>>>,
    redirect: Redirect,
    credentials: &'static str,
    mode: &'static str,
    integrity: String,
    cache: CacheMode,
    /// The `AbortSignal` of `init.signal`, or the one of the `Request` input.
    signal: Option<E::Obj>,
}

/// Build the data of a request from `input` and `init`, the way `new Request(input, init)` and `fetch(input, init)` do.
fn make_core<E: Eng>(d: &Dom<E>, it: &mut E::Vm, input: E::Raw, init: E::Raw) -> R<E, Core<E>> {
    let lim = d.fl();
    let mut transfer: Option<E::Obj> = None;
    let mut core = match E::kind(input) {
        Val::Object(o) if matches!(d.fetch.st.borrow().f_get(&o), Some(F::Request(_))) => {
            let (method, url, redirect, credentials, mode, integrity, cache, hdr, body, used, signal) = match d.fetch.st.borrow().f_get(&o) {
                Some(F::Request(r)) => (r.method.clone(), dup(&r.url), r.redirect, r.credentials, r.mode, r.integrity.clone(), r.cache, oid::<E>(&r.c.headers), r.c.body.bytes.clone(), r.c.body.used || r.c.body.locked, r.signal.as_ref().map(oid::<E>)),
                _ => unreachable!(),
            };
            if used {
                return Err(it.type_error_o("Cannot construct a Request with a Request object that has already been used"));
            }
            transfer = body.is_some().then_some(o);
            let mut headers = d.list_of(hdr);
            headers.guard = Guard::Request;
            Core { method, url, headers, body, redirect, credentials, mode, integrity, cache, signal }
        }
        _ => {
            let s = d.string_arg(it, input)?;
            let url = d.resolve_url(it, &s)?;
            Core { method: "GET".into(), url, headers: HeaderList::new(Guard::Request), body: None, redirect: Redirect::Follow, credentials: "same-origin", mode: "cors", integrity: String::new(), cache: CacheMode::Default, signal: None }
        }
    };
    if !matches!(E::kind(init), Val::Undefined | Val::Null) {
        if !matches!(E::kind(init), Val::Object(_)) {
            return Err(it.type_error_o("The request init is not an object"));
        }
        let m = d.prop(it, init, "method")?;
        if !matches!(E::kind(m), Val::Undefined) {
            let s = d.string_arg(it, m)?;
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)) {
                return Err(it.type_error_o("'method' is not a valid HTTP method"));
            }
            if ["CONNECT", "TRACE", "TRACK"].iter().any(|f| s.eq_ignore_ascii_case(f)) {
                return Err(it.type_error_o(&format!("'{s}' HTTP method is unsupported")));
            }
            core.method = if ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"].iter().any(|f| s.eq_ignore_ascii_case(f)) { s.to_ascii_uppercase() } else { s };
        }
        if let Some(r) = d.choice(it, init, "redirect", &["follow", "error", "manual"])? {
            core.redirect = match r {
                "follow" => Redirect::Follow,
                "error" => Redirect::Error,
                _ => Redirect::Manual,
            };
        }
        if let Some(c) = d.choice(it, init, "credentials", &["omit", "same-origin", "include"])? {
            core.credentials = c;
        }
        if let Some(m) = d.choice(it, init, "mode", &["same-origin", "cors", "no-cors", "navigate"])? {
            match m {
                "navigate" => return Err(it.type_error_o("Request constructor: invalid request mode navigate")),
                _ => core.mode = m,
            }
        }
        if let Some(c) = d.choice(it, init, "cache", &["default", "no-store", "reload", "no-cache", "force-cache", "only-if-cached"])? {
            core.cache = match c {
                "no-store" => CacheMode::NoStore,
                "reload" => CacheMode::Reload,
                "no-cache" => CacheMode::NoCache,
                "force-cache" => CacheMode::ForceCache,
                "only-if-cached" => CacheMode::OnlyIfCached,
                _ => CacheMode::Default,
            };
        }
        if core.cache == CacheMode::OnlyIfCached && core.mode != "same-origin" {
            return Err(it.type_error_o("Failed to construct 'Request': 'only-if-cached' can be set only with 'same-origin' mode"));
        }
        match E::kind(d.prop(it, init, "signal")?) {
            Val::Undefined => {}
            Val::Null => core.signal = None,
            Val::Object(o) if d.is_signal(o) => core.signal = Some(o),
            _ => return Err(it.type_error_o("Failed to construct 'Request': Failed to read the 'signal' property from 'RequestInit': Failed to convert value to 'AbortSignal'.")),
        }
        let integrity = d.prop(it, init, "integrity")?;
        if !matches!(E::kind(integrity), Val::Undefined) {
            core.integrity = d.string_arg(it, integrity)?;
        }
        let h = d.prop(it, init, "headers")?;
        if !matches!(E::kind(h), Val::Undefined) {
            let mut list = HeaderList::new(Guard::Request);
            d.fill(it, &mut list, h)?;
            core.headers = list;
        }
        let b = d.prop(it, init, "body")?;
        if let Some((bytes, ty)) = d.extract_body(it, b, "construct 'Request'")? {
            core.body = Some(bytes);
            transfer = None;
            if let Some(ty) = ty && core.headers.get("content-type").is_none() {
                core.headers.append(&lim, "content-type".into(), ty.into()).map_err(|e| d.herr(it, e))?;
            }
        }
    }
    if core.mode == "no-cors" {
        if !matches!(core.method.as_str(), "GET" | "HEAD" | "POST") {
            return Err(it.type_error_o(&format!("'{}' is unsupported in no-cors mode.", core.method)));
        }
        // The headers of a no-cors request: only the safelisted ones stay (the guard "request-no-cors").
        core.headers.list.retain(|(n, v)| safelisted_request_header(n, v));
    }
    if core.body.is_some() && (core.method == "GET" || core.method == "HEAD") {
        return Err(it.type_error_o("Request with GET/HEAD method cannot have body."));
    }
    if let Some(o) = transfer {
        // The body moves to the new request: the old one is used up.
        let mut st = d.fetch.st.borrow_mut();
        if let Some(F::Request(r)) = st.f_get_mut(&o) {
            r.c.body.used = true;
            let n = r.c.body.len();
            r.c.body.bytes = None;
            st.retained -= n;
        }
    }
    Ok(core)
}

/// The wire method for a normalized method. A token method (`FOO`) and a lower-case `patch` have no `Method` variant: `Unsupported`.
fn wire_method<E: Eng>(m: &str) -> R<E, Method> {
    match m {
        "GET" => Ok(Method::Get),
        "POST" => Ok(Method::Post),
        "PUT" => Ok(Method::Put),
        "PATCH" => Ok(Method::Patch),
        "DELETE" => Ok(Method::Delete),
        "HEAD" => Ok(Method::Head),
        "OPTIONS" => Ok(Method::Options),
        _ => Err(Fault::Unsupported("fetch method other than GET, POST, PUT, PATCH, DELETE, HEAD and OPTIONS")),
    }
}

// ---------------------------------------------------------------------------------------------- settle helpers

/// The refusal of a body over `max` bytes. `who` names the call, e.g. "construct 'Request'".
fn body_over<E: Eng>(it: &mut E::Vm, who: &str, max: usize) -> Fault<E> {
    it.type_error_o(&format!("Failed to {who}: the body is over the limit of {max} bytes."))
}

/// Settle `p` with the outcome of `r`: a value fulfills, a thrown value rejects, any other error is the result.
pub(crate) fn settle<E: Eng>(it: &mut E::Vm, p: E::Raw, r: R<E, E::Raw>) -> R<E, E::Raw> {
    match r {
        Ok(v) => it.host_resolve_promise(p, v)?,
        Err(Fault::Throw(v)) => it.host_reject_promise(p, v)?,
        Err(e) => return Err(e),
    }
    Ok(p)
}

/// `settle` for a handler of the new form.
pub(crate) fn settle_s<'s, E: Eng>(s: &mut Sc<'s, E>, p: Local<'s>, r: Res<'s, Local<'s>>) -> Res<'s, Local<'s>> {
    match r {
        Ok(v) => s.resolve_promise(p, v)?,
        Err(AErr::Throw(v)) => s.reject_promise(p, v)?,
        Err(e) => return Err(e),
    }
    Ok(p)
}

/// The abort algorithm of a queued request: reject its promise with `reason`. A request that already left the queue is not touched.
pub(crate) fn abort_queued<E: Eng>(d: &Dom<E>, it: &mut E::Vm, promise: E::Raw, reason: E::Raw) -> R<E, ()> {
    let found = {
        let mut st = d.fetch.st.borrow_mut();
        match st.queue.iter().position(|t| matches!((E::kind(it.persistent_value(&t.root)), E::kind(promise)), (Val::Object(a), Val::Object(b)) if a == b)) {
            Some(i) => {
                let t = st.queue.remove(i).expect("position");
                st.queued_bytes -= t.body.as_ref().map_or(0, |b| b.len());
                true
            }
            None => false,
        }
    };
    if found {
        it.host_reject_promise(promise, reason)?;
    }
    Ok(())
}

fn thrown_value<E: Eng>(e: Fault<E>) -> R<E, E::Raw> {
    match e {
        Fault::Throw(v) => Ok(v),
        e => Err(e),
    }
}

// ---------------------------------------------------------------------------------------------- Headers methods

/// The prototype for a constructor that reads `new.target`: the one of `new.target`, or the default of `p`.
fn new_target_proto<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, p: Pr) -> Res<'s, E::Obj> {
    let default = d.obj_local(s, d.fproto(p));
    let proto = s.proto_from_new_target(default)?;
    Ok(obj_id::<E>(s, proto).expect("a prototype"))
}

fn headers_ctor<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let proto = new_target_proto(d, s, Pr::Headers)?;
    let init = arg_s::<E>(s, a, 0);
    if s.type_of(init) == Type::Null {
        return Err(s.type_error("Failed to construct 'Headers': The provided value is not of type 'HeadersInit'"));
    }
    let init = s.engine().raw(init);
    old_v::<E>(s, |it| {
        let mut list = HeaderList::new(Guard::None);
        d.fill(it, &mut list, init)?;
        Ok(E::obj_raw(d.headers_obj_in(it, proto, list)?))
    })
}

fn arg<E: Eng>(a: &[E::Raw], i: usize) -> E::Raw {
    a.get(i).copied().unwrap_or(E::undef())
}

fn headers_append<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (x, y) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    let (n, v) = (d.header_name_s(s, x)?, d.header_value_s(s, y)?);
    let lim = d.fl();
    d.on_headers_s(s, this, |h| h.append(&lim, n, v))?;
    Ok(s.undefined())
}

fn headers_set<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (x, y) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    let (n, v) = (d.header_name_s(s, x)?, d.header_value_s(s, y)?);
    let lim = d.fl();
    d.on_headers_s(s, this, |h| h.set(&lim, n, v))?;
    Ok(s.undefined())
}

fn headers_delete<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let x = arg_s::<E>(s, a, 0);
    let n = d.header_name_s(s, x)?;
    d.on_headers_s(s, this, |h| h.delete(&n))?;
    Ok(s.undefined())
}

fn headers_get<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let x = arg_s::<E>(s, a, 0);
    let n = d.header_name_s(s, x)?;
    match d.on_headers_s(s, this, |h| Ok(h.get(&n)))? {
        Some(v) => d.js_str_s(s, &v),
        None => Ok(s.null()),
    }
}

fn headers_has<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let x = arg_s::<E>(s, a, 0);
    let n = d.header_name_s(s, x)?;
    let has = d.on_headers_s(s, this, |h| Ok(h.get(&n).is_some()))?;
    Ok(s.boolean(has))
}

fn headers_get_set_cookie<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    d.on_headers_s(s, this, |_| Ok(()))?;
    s.new_array(&[])
}

fn headers_for_each<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (cb, this_arg) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    if !s.is_callable(cb) {
        return Err(s.type_error("Failed to execute 'forEach' on 'Headers': parameter 1 is not of type 'Function'."));
    }
    let snapshot = d.on_headers_s(s, this, |h| Ok(h.sorted()))?;
    s.charge(snapshot.len() as u64)?;
    for (n, v) in snapshot {
        let (jv, jn) = (d.js_str_s(s, &v)?, d.js_str_s(s, &n)?);
        s.call(cb, this_arg, &[jv, jn, this])?;
    }
    Ok(s.undefined())
}

fn make_iter<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, kind: u8) -> Res<'s, Local<'s>> {
    d.on_headers_s(s, this, |_| Ok(()))?;
    let Some(headers) = obj_id::<E>(s, this) else { return Err(s.type_error("Illegal invocation")) };
    d.reserve_s(s, 1, 0)?;
    let o = d.add_obj_s(s, Pr::HeadersIter, F::HeadersIter { headers: edge_of::<E>(headers), idx: 0, kind })?;
    Ok(d.obj_local(s, o))
}

fn headers_keys<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    make_iter(d, s, this, 0)
}
fn headers_values<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    make_iter(d, s, this, 1)
}
fn headers_entries<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    make_iter(d, s, this, 2)
}

fn headers_iter_next<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = d.brand_s(s, this)?;
    let (headers, idx, kind) = match d.fetch.st.borrow().f_get(&o) {
        Some(F::HeadersIter { headers, idx, kind }) => (oid::<E>(headers), *idx, *kind),
        _ => return Err(s.type_error("Illegal invocation")),
    };
    s.charge(1 + d.list_len(headers) as u64)?;
    let item = match d.fetch.st.borrow().f_get(&headers) {
        Some(F::Headers(h)) => h.nth_sorted(idx),
        _ => None,
    };
    let (value, done) = match item {
        None => (s.undefined(), true),
        Some((n, v)) => {
            if let Some(F::HeadersIter { idx, .. }) = d.fetch.st.borrow_mut().f_get_mut(&o) {
                *idx += 1;
            }
            match kind {
                0 => (d.js_str_s(s, &n)?, false),
                1 => (d.js_str_s(s, &v)?, false),
                _ => {
                    let (jn, jv) = (d.js_str_s(s, &n)?, d.js_str_s(s, &v)?);
                    (s.new_array(&[jn, jv])?, false)
                }
            }
        }
    };
    iter_result_s::<E>(s, value, done)
}

// ---------------------------------------------------------------------------------------------- Request and Response

fn common<E: Eng>(st: &mut FetchState<E>, o: E::Obj) -> Option<&mut Common<E>> {
    match st.f_get_mut(&o)? {
        F::Request(r) => Some(&mut r.c),
        F::Response(r) => Some(&mut r.c),
        _ => None,
    }
}

fn new_request_obj<E: Eng>(d: &Dom<E>, it: &mut E::Vm, core: Core<E>, proto: E::Obj) -> R<E, E::Obj> {
    let n = core.body.as_ref().map_or(0, |b| b.len());
    d.reserve(it, 2, n)?;
    let h = d.headers_obj(it, core.headers)?;
    let signal = match core.signal {
        Some(s) => Some(d.follow_signal(it, s)?),
        None => None,
    };
    d.add_obj_in(it, proto, F::Request(ReqData { c: Common { headers: edge::<E>(it, h), body: Body::new(core.body) }, method: core.method, url: core.url, redirect: core.redirect, credentials: core.credentials, mode: core.mode, integrity: core.integrity, cache: core.cache, signal: signal.map(|s| edge::<E>(it, s)) }))
}

fn request_ctor<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let proto = new_target_proto(d, s, Pr::Request)?;
    if a.is_empty() {
        return Err(s.type_error("Failed to construct 'Request': 1 argument required, but only 0 present."));
    }
    let (input, init) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    let (input, init) = (s.engine().raw(input), s.engine().raw(init));
    old_v::<E>(s, |it| {
        let core = make_core(d, it, input, init)?;
        Ok(E::obj_raw(new_request_obj(d, it, core, proto)?))
    })
}

fn status_null_body(s: u16) -> bool {
    matches!(s, 101 | 103 | 204 | 205 | 304)
}

fn response_ctor<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let proto = new_target_proto(d, s, Pr::Response)?;
    let (body, init) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    let (body, init) = (s.engine().raw(body), s.engine().raw(init));
    old_v::<E>(s, |it| init_response(d, it, proto, body, init, "construct 'Response'", false))
}

/// `Response.json(data, init)`: the body is `data` as JSON text, typed `application/json` unless `init` sets a Content-Type.
/// It uses the intrinsic `JSON.stringify`, as `json()` uses the intrinsic `JSON.parse`.
fn response_json<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (data, init) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    let (data, init) = (s.engine().raw(data), s.engine().raw(init));
    old_v::<E>(s, |it| {
        let Some(stringify) = d.fetch.json_stringify.get().map(|p| it.persistent_value(p)) else { return Err(Fault::Unsupported("Response.json without JSON.stringify")) };
        let text = it.call_o(stringify, E::undef(), &[data])?;
        if !matches!(E::kind(text), Val::String(_)) {
            return Err(it.type_error_o("Failed to execute 'json' on 'Response': Value is not JSON serializable"));
        }
        init_response(d, it, d.fproto(Pr::Response), text, init, "execute 'json' on 'Response'", true)
    })
}

/// A Response with the body `body` (a body init, or the JSON text) and the status, statusText and headers of `init`.
fn init_response<E: Eng>(d: &Dom<E>, it: &mut E::Vm, proto: E::Obj, body: E::Raw, init: E::Raw, who: &str, json: bool) -> R<E, E::Raw> {
    let lim = d.fl();
    let (mut status, mut text, mut list) = (200u16, String::new(), HeaderList::new(Guard::Response));
    if !matches!(E::kind(init), Val::Undefined | Val::Null) {
        if !matches!(E::kind(init), Val::Object(_)) {
            return Err(it.type_error_o("The response init is not an object"));
        }
        let s = d.prop(it, init, "status")?;
        if !matches!(E::kind(s), Val::Undefined) {
            let n = it.to_js_number(s)?;
            if !(200.0..=599.0).contains(&n) {
                return Err(it.range_error_o("init[\"status\"] must be in the range of 200 to 599, inclusive."));
            }
            status = n as u16;
        }
        let t = d.prop(it, init, "statusText")?;
        if !matches!(E::kind(t), Val::Undefined) {
            text = d.string_arg(it, t)?;
            if text.chars().any(|c| matches!(c, '\r' | '\n') || c as u32 > 0xFF) {
                return Err(it.type_error_o("Invalid statusText"));
            }
        }
        let h = d.prop(it, init, "headers")?;
        d.fill(it, &mut list, h)?;
    }
    // A ReadableStream body stays a stream: the body methods read it to the end (`consume`), and `body` gives it back.
    let src = match E::kind(body) {
        Val::Object(o) => lock_state(d, o).map(|ld| (o, ld)),
        _ => None,
    };
    if let Some((_, (locked, disturbed))) = src {
        if locked || disturbed {
            return Err(it.type_error_o("Failed to construct 'Response': Response body object should not be disturbed or locked"));
        }
        if status_null_body(status) {
            return Err(it.type_error_o("Response with null body status cannot have body"));
        }
    }
    let init_body = if src.is_some() { None } else { d.extract_body(it, body, who)? };
    let body = match init_body {
        Some((bytes, ty)) => {
            if status_null_body(status) {
                return Err(it.type_error_o("Response with null body status cannot have body"));
            }
            let ty = if json { Some(Cow::Borrowed("application/json")) } else { ty };
            if let Some(ty) = ty && list.get("content-type").is_none() {
                list.append(&lim, "content-type".into(), ty.into()).map_err(|e| d.herr(it, e))?;
            }
            Some(bytes)
        }
        None => None,
    };
    d.reserve(it, 2, body.as_ref().map_or(0, |b| b.len()))?;
    let h = d.headers_obj(it, list)?;
    let r = RespData { c: Common { headers: edge::<E>(it, h), body: Body::new(body) }, status, status_text: text, url: String::new(), redirected: false, ty: "default", stream: src.map(|s| edge::<E>(it, s.0)) };
    Ok(E::obj_raw(d.add_obj_in(it, proto, F::Response(r))?))
}

/// A ReadableStream of `bytes` (`Blob.stream()`): the `body` of a response that script cannot reach. The stream holds it.
pub(crate) fn bytes_stream<E: Eng>(d: &Dom<E>, it: &mut E::Vm, bytes: Vec<u8>) -> R<E, E::Raw> {
    d.reserve(it, 2, bytes.len())?;
    let h = d.headers_obj(it, HeaderList::new(Guard::Immutable))?;
    let r = RespData { c: Common { headers: edge::<E>(it, h), body: Body::new(Some(Rc::new(bytes))) }, status: 200, status_text: String::new(), url: String::new(), redirected: false, ty: "default", stream: None };
    let o = d.add_obj(it, Pr::Response, F::Response(r))?;
    run_v(it, |s| {
        let l = d.obj_local(s, o);
        resp_body(d, s, l, Args::from_slots(0, 0))
    })
}

/// `(locked, disturbed)` of a ReadableStream: one made by script, or the `body` of a response. `None` if `o` is not a stream.
fn lock_state<E: Eng>(d: &Dom<E>, o: E::Obj) -> Option<(bool, bool)> {
    if let Some(ld) = streams::lock_state(d, o) {
        return Some(ld);
    }
    let st = d.fetch.st.borrow();
    match st.f_get(&o) {
        Some(F::Stream(r)) => match st.f_get(&oid::<E>(r)) {
            Some(F::Response(r)) => Some((r.c.body.locked, r.c.body.used)),
            _ => None,
        },
        _ => None,
    }
}

/// The ReadableStream that `new Response(stream)` got, if `o` is such a response. Its own `body` stream holds `o`; this one does not.
fn stream_src<E: Eng>(d: &Dom<E>, o: E::Obj) -> Option<E::Obj> {
    let st = d.fetch.st.borrow();
    match st.f_get(&o) {
        Some(F::Response(r)) => r.stream.as_ref().map(oid::<E>).filter(|s| !matches!(st.f_get(s), Some(F::Stream(owner)) if oid::<E>(owner) == o)),
        _ => None,
    }
}

/// `text()` and the other body methods of a stream body: `shims/drain.js` reads it to the end. Gives its promise.
fn drain_stream<E: Eng>(d: &Dom<E>, it: &mut E::Vm, this: E::Obj, src: E::Obj, kind: &str) -> R<E, E::Raw> {
    let (locked, disturbed) = lock_state(d, src).unwrap_or((false, false));
    if locked || disturbed {
        let p = it.host_new_promise()?;
        let msg = if disturbed { "Body has already been consumed." } else { "Body is locked." };
        let e = it.type_error_o(msg);
        return settle(it, p, Err(e));
    }
    let f = match d.fetch.drain.get() {
        Some(p) => it.persistent_value(p),
        None => {
            // Not `js_str`: the source is part of the host, not script data.
            let s = it.h_intern(include_str!("shims/drain.js"))?;
            let f = it.eval_global_o(E::str_raw(s))?;
            let _ = d.fetch.drain.set(it.persist_value(f));
            f
        }
    };
    let h = common(&mut d.fetch.st.borrow_mut(), this).map(|c| oid::<E>(&c.headers));
    let ct = h.and_then(|h| d.list_of(h).get("content-type")).unwrap_or_default();
    let (kind, ct) = (d.js_str(it, kind)?, d.js_str(it, &ct)?);
    it.call_o(f, E::undef(), &[E::obj_raw(src), E::num(d.fl().max_request_body as f64), kind, ct])
}

fn with_req<T, E: Eng>(d: &Dom<E>, it: &mut E::Vm, this: E::Raw, f: impl FnOnce(&ReqData<E>) -> T) -> R<E, T> {
    let o = d.brand(it, this)?;
    match d.fetch.st.borrow().f_get(&o) {
        Some(F::Request(r)) => Ok(f(r)),
        _ => Err(it.type_error_o("Illegal invocation")),
    }
}

fn with_resp<T, E: Eng>(d: &Dom<E>, it: &mut E::Vm, this: E::Raw, f: impl FnOnce(&RespData<E>) -> T) -> R<E, T> {
    let o = d.brand(it, this)?;
    match d.fetch.st.borrow().f_get(&o) {
        Some(F::Response(r)) => Ok(f(r)),
        _ => Err(it.type_error_o("Illegal invocation")),
    }
}

fn with_req_s<'s, T, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, f: impl FnOnce(&ReqData<E>) -> T) -> Res<'s, T> {
    let o = d.brand_s(s, this)?;
    match d.fetch.st.borrow().f_get(&o) {
        Some(F::Request(r)) => Ok(f(r)),
        _ => Err(s.type_error("Illegal invocation")),
    }
}

fn with_resp_s<'s, T, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, f: impl FnOnce(&RespData<E>) -> T) -> Res<'s, T> {
    let o = d.brand_s(s, this)?;
    match d.fetch.st.borrow().f_get(&o) {
        Some(F::Response(r)) => Ok(f(r)),
        _ => Err(s.type_error("Illegal invocation")),
    }
}

fn req_method<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_req_s(d, s, this, |r| r.method.clone())?;
    d.js_str_s(s, &v)
}
fn req_url<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_req_s(d, s, this, |r| r.url.to_string())?;
    d.js_str_s(s, &v)
}
fn req_headers<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = with_req_s(d, s, this, |r| oid::<E>(&r.c.headers))?;
    Ok(d.obj_local(s, o))
}
fn req_redirect<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_req_s(d, s, this, |r| match r.redirect { Redirect::Follow => "follow", Redirect::Error => "error", Redirect::Manual => "manual" })?;
    d.js_str_s(s, v)
}
fn req_credentials<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_req_s(d, s, this, |r| r.credentials)?;
    d.js_str_s(s, v)
}
fn req_integrity<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_req_s(d, s, this, |r| r.integrity.clone())?;
    d.js_str_s(s, &v)
}
fn req_mode<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_req_s(d, s, this, |r| r.mode)?;
    d.js_str_s(s, v)
}
fn req_body_used<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_req_s(d, s, this, |r| r.c.body.used)?;
    Ok(s.boolean(v))
}
fn req_clone<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let this = s.engine().raw(this);
    old_v::<E>(s, |it| req_clone_old(d, it, this))
}
fn req_clone_old<E: Eng>(d: &Dom<E>, it: &mut E::Vm, this: E::Raw) -> R<E, E::Raw> {
    let (method, url, redirect, credentials, mode, integrity, cache, hdr, body, used, signal) = with_req(d, it, this, |r| (r.method.clone(), dup(&r.url), r.redirect, r.credentials, r.mode, r.integrity.clone(), r.cache, oid::<E>(&r.c.headers), r.c.body.bytes.clone(), r.c.body.used || r.c.body.locked, r.signal.as_ref().map(oid::<E>)))?;
    if used {
        return Err(it.type_error_o("Failed to execute 'clone' on 'Request': Request body is already used"));
    }
    let mut headers = d.list_of(hdr);
    headers.guard = Guard::Request;
    Ok(E::obj_raw(new_request_obj(d, it, Core { method, url, headers, body, redirect, credentials, mode, integrity, cache, signal }, d.fproto(Pr::Request))?))
}
fn req_signal<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let this = s.engine().raw(this);
    old_v::<E>(s, |it| req_signal_old(d, it, this))
}
fn req_signal_old<E: Eng>(d: &Dom<E>, it: &mut E::Vm, this: E::Raw) -> R<E, E::Raw> {
    let o = d.brand(it, this)?;
    if let Some(F::Request(ReqData { signal: Some(s), .. })) = d.fetch.st.borrow().f_get(&o) {
        return Ok(E::obj_raw(oid::<E>(s)));
    }
    let s = d.fresh_signal(it)?;
    if let Some(F::Request(r)) = d.fetch.st.borrow_mut().f_get_mut(&o) {
        r.signal = Some(edge::<E>(it, s));
    }
    Ok(E::obj_raw(s))
}
fn gate_request_body<'s, E: Eng>(_: &Dom<E>, _: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    Err(unsupp("Request.body (a request body stream)"))
}

fn resp_status<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_resp_s(d, s, this, |r| r.status)?;
    Ok(s.number(v as f64))
}
fn resp_ok<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_resp_s(d, s, this, |r| (200..300).contains(&r.status))?;
    Ok(s.boolean(v))
}
fn resp_status_text<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_resp_s(d, s, this, |r| r.status_text.clone())?;
    d.js_str_s(s, &v)
}
fn resp_url<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_resp_s(d, s, this, |r| r.url.clone())?;
    d.js_str_s(s, &v)
}
fn resp_redirected<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_resp_s(d, s, this, |r| r.redirected)?;
    Ok(s.boolean(v))
}
fn resp_type<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let v = with_resp_s(d, s, this, |r| r.ty)?;
    d.js_str_s(s, v)
}
fn resp_headers<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = with_resp_s(d, s, this, |r| oid::<E>(&r.c.headers))?;
    Ok(d.obj_local(s, o))
}
fn resp_body_used<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let used = with_resp_s(d, s, this, |r| r.c.body.used)?;
    let src = d.brand_s(s, this).ok().and_then(|o| stream_src(d, o));
    let v = used || src.and_then(|x| lock_state(d, x)).is_some_and(|ld| ld.1);
    Ok(s.boolean(v))
}
fn resp_clone<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let this = s.engine().raw(this);
    old_v::<E>(s, |it| resp_clone_old(d, it, this))
}
fn resp_clone_old<E: Eng>(d: &Dom<E>, it: &mut E::Vm, this: E::Raw) -> R<E, E::Raw> {
    let (c_hdr, body, used, status, text, url, redirected, ty) =
        with_resp(d, it, this, |r| (oid::<E>(&r.c.headers), r.c.body.bytes.clone(), r.c.body.used || r.c.body.locked, r.status, r.status_text.clone(), r.url.clone(), r.redirected, r.ty))?;
    if d.brand(it, this).ok().and_then(|o| stream_src(d, o)).is_some() {
        return Err(Fault::Unsupported("Response.clone with a ReadableStream body (it needs tee)"));
    }
    if used {
        return Err(it.type_error_o("Failed to execute 'clone' on 'Response': Response body is already used"));
    }
    let mut list = d.list_of(c_hdr);
    list.guard = if ty == "basic" { Guard::Immutable } else { Guard::Response };
    d.reserve(it, 2, body.as_ref().map_or(0, |b| b.len()))?;
    let h = d.headers_obj(it, list)?;
    let r = RespData { c: Common { headers: edge::<E>(it, h), body: Body::new(body) }, status, status_text: text, url, redirected, ty, stream: None };
    Ok(E::obj_raw(d.add_obj(it, Pr::Response, F::Response(r))?))
}

enum As {
    Blob,
    Form,
    Text,
    Json,
    Buffer,
}

fn take_body<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, Option<Rc<Vec<u8>>>> {
    let o = d.brand_s(s, this)?;
    let mut st = d.fetch.st.borrow_mut();
    let Some(c) = common(&mut st, o) else { return Err(s.type_error("Illegal invocation")) };
    if c.body.used || c.body.locked {
        let msg = if c.body.used { "Body has already been consumed." } else { "Body is locked." };
        return Err(s.type_error(msg));
    }
    // A `null` body is never "used".
    c.body.used = c.body.bytes.is_some();
    let bytes = c.body.bytes.take();
    let n = bytes.as_ref().map_or(0, |b| b.len());
    st.retained -= n;
    Ok(bytes)
}

fn consume<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, how: As) -> Res<'s, Local<'s>> {
    if let Some(o) = obj_id::<E>(s, this) && let Some(src) = stream_src(d, o) {
        let kind = match how {
            As::Blob => "blob",
            As::Form => "formData",
            As::Text => "text",
            As::Json => "json",
            As::Buffer => "arrayBuffer",
        };
        return old_v::<E>(s, |it| drain_stream(d, it, o, src, kind));
    }
    let p = s.new_promise()?;
    let r = (|| -> Res<'s, Local<'s>> {
        let ct = match how {
            As::Blob | As::Form => {
                let o = d.brand_s(s, this)?;
                let h = common(&mut d.fetch.st.borrow_mut(), o).map(|c| oid::<E>(&c.headers));
                h.and_then(|h| d.list_of(h).get("content-type")).unwrap_or_default()
            }
            _ => String::new(),
        };
        let bytes = take_body(d, s, this)?;
        let bytes = bytes.unwrap_or_default();
        let n = bytes.len();
        match how {
            As::Blob => {
                s.charge((n / 64) as u64)?;
                old_v::<E>(s, |it| crate::browser_web::blob_from_bytes(d, it, Rc::try_unwrap(bytes).unwrap_or_else(|rc| (*rc).clone()), ct))
            }
            As::Form => {
                s.charge((n / 16) as u64)?;
                match old::<E, _>(s, |it| crate::browser_web::form_from(d, it, &bytes, &ct))? {
                    Some(v) => Ok(s.engine().raw_local(&v)),
                    None => Err(s.type_error("Failed to fetch")),
                }
            }
            As::Buffer => {
                s.charge((n / 64) as u64)?;
                let v = Rc::try_unwrap(bytes).unwrap_or_else(|rc| (*rc).clone());
                s.new_array_buffer(v)
            }
            As::Text | As::Json => {
                s.charge((n / 16) as u64)?;
                let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
                let text = String::from_utf8_lossy(body);
                // `js_text`: an equal live text is the same string.
                let text = old_v::<E>(s, |it| d.js_text(it, &text))?;
                if let As::Text = how {
                    return Ok(text);
                }
                let Some(parse) = d.fetch.json_parse.get().map(|p| s.local(p)) else { return Err(unsupp("Body.json without JSON.parse")) };
                s.charge((n / 16) as u64)?;
                let u = s.undefined();
                s.call(parse, u, &[text])
            }
        }
    })();
    settle_s::<E>(s, p, r)
}

fn body_text<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    consume(d, s, this, As::Text)
}
fn body_json<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    consume(d, s, this, As::Json)
}
fn body_array_buffer<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    consume(d, s, this, As::Buffer)
}
fn body_blob<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    consume(d, s, this, As::Blob)
}
fn body_form_data<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    consume(d, s, this, As::Form)
}

// ---------------------------------------------------------------------------------------------- streams

fn resp_body<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = d.brand_s(s, this)?;
    let (stream, has_body) = match d.fetch.st.borrow().f_get(&o) {
        Some(F::Response(r)) => (r.stream.as_ref().map(oid::<E>), r.c.body.bytes.is_some() || r.c.body.used),
        _ => return Err(s.type_error("Illegal invocation")),
    };
    if let Some(x) = stream {
        return Ok(d.obj_local(s, x));
    }
    if !has_body {
        return Ok(s.null());
    }
    d.reserve_s(s, 1, 0)?;
    let x = d.add_obj_s(s, Pr::Stream, F::Stream(edge_of::<E>(o)))?;
    if let Some(F::Response(r)) = d.fetch.st.borrow_mut().f_get_mut(&o) {
        r.stream = Some(edge_of::<E>(x));
    }
    Ok(d.obj_local(s, x))
}

fn stream_owner<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, (E::Obj, E::Obj)> {
    let o = d.brand_s(s, this)?;
    match d.fetch.st.borrow().f_get(&o) {
        Some(F::Stream(r)) => Ok((o, oid::<E>(r))),
        _ => Err(s.type_error("Illegal invocation")),
    }
}

pub(crate) fn stream_locked<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (_, r) = stream_owner(d, s, this)?;
    let locked = match d.fetch.st.borrow().f_get(&r) {
        Some(F::Response(r)) => r.c.body.locked,
        _ => false,
    };
    Ok(s.boolean(locked))
}

pub(crate) fn stream_get_reader<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (x, r) = stream_owner(d, s, this)?;
    let opts = arg_s::<E>(s, a, 0);
    if s.type_of(opts) != Type::Undefined {
        let mode = s.get_str(opts, "mode")?;
        if s.type_of(mode) != Type::Undefined {
            return Err(unsupp("ReadableStream BYOB reader"));
        }
    }
    if d.fetch.st.borrow().readers >= d.fl().max_readers {
        return Err(d.lim_s(s, "fetch-readers"));
    }
    d.reserve_s(s, 1, 0)?;
    {
        let mut st = d.fetch.st.borrow_mut();
        match st.f_get_mut(&r) {
            Some(F::Response(resp)) if !resp.c.body.locked => resp.c.body.locked = true,
            _ => {
                drop(st);
                return Err(s.type_error("ReadableStream is locked"));
            }
        }
    }
    let o = d.add_obj_s(s, Pr::Reader, F::Reader { stream: edge_of::<E>(x), released: false, closed: None })?;
    Ok(d.obj_local(s, o))
}

pub(crate) fn stream_cancel<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let p = s.new_promise()?;
    let r = (|| -> Res<'s, Local<'s>> {
        let (_, resp) = stream_owner(d, s, this)?;
        let mut st = d.fetch.st.borrow_mut();
        let Some(c) = common(&mut st, resp) else {
            drop(st);
            return Err(s.type_error("Illegal invocation"));
        };
        if c.body.locked {
            drop(st);
            return Err(s.type_error("Cannot cancel a stream that already has a reader"));
        }
        drop_body(&mut st, resp);
        drop(st);
        Ok(s.undefined())
    })();
    settle_s::<E>(s, p, r)
}

/// Mark the body used and free its bytes.
fn drop_body<E: Eng>(st: &mut FetchState<E>, o: E::Obj) {
    if let Some(c) = common(st, o) {
        c.body.used = true;
        let n = c.body.len();
        c.body.bytes = None;
        st.retained -= n;
    }
}

fn reader_parts<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, (E::Obj, E::Obj, bool)> {
    let o = d.brand_s(s, this)?;
    let (stream, released) = match d.fetch.st.borrow().f_get(&o) {
        Some(F::Reader { stream, released, .. }) => (oid::<E>(stream), *released),
        _ => return Err(s.type_error("Illegal invocation")),
    };
    let resp = match d.fetch.st.borrow().f_get(&stream) {
        Some(F::Stream(r)) => oid::<E>(r),
        _ => return Err(s.type_error("Illegal invocation")),
    };
    Ok((o, resp, released))
}

pub(crate) fn reader_read<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let p = s.new_promise()?;
    let r = (|| -> Res<'s, Local<'s>> {
        let (o, resp, released) = reader_parts(d, s, this)?;
        if released {
            return Err(s.type_error("This readable stream reader has been released and cannot be used to read from its previous owner stream"));
        }
        let chunk_max = d.fl().chunk_bytes.max(1);
        let chunk = {
            let mut st = d.fetch.st.borrow_mut();
            let Some(c) = common(&mut st, resp) else {
                drop(st);
                return Err(s.type_error("Illegal invocation"));
            };
            c.body.used = true;
            let total = c.body.len();
            if c.body.pos >= total {
                None
            } else {
                let n = chunk_max.min(total - c.body.pos);
                let bytes = c.body.bytes.as_ref().expect("pos < len").clone();
                Some((bytes, c.body.pos, n))
            }
        };
        let (value, done) = match chunk {
            None => {
                drop_body(&mut d.fetch.st.borrow_mut(), resp);
                (s.undefined(), true)
            }
            Some((bytes, pos, n)) => {
                s.charge((n / 64) as u64)?;
                let v = s.new_uint8_array(bytes[pos..pos + n].to_vec())?;
                let mut st = d.fetch.st.borrow_mut();
                let finished = match common(&mut st, resp) {
                    Some(c) => {
                        c.body.pos = pos + n;
                        c.body.pos >= c.body.len()
                    }
                    None => false,
                };
                if finished {
                    // Every byte was handed out: free the copy now. The next read says `done`.
                    let keep = common(&mut st, resp).map(|c| c.body.len()).unwrap_or(0);
                    if let Some(c) = common(&mut st, resp) {
                        c.body.bytes = Some(Rc::new(Vec::new()));
                        c.body.pos = 0;
                    }
                    st.retained -= keep;
                }
                (v, false)
            }
        };
        resolve_closed(d, s, o, resp)?;
        iter_result_s::<E>(s, value, done)
    })();
    settle_s::<E>(s, p, r)
}

/// Is every byte of the body handed out or dropped?
fn body_ended<E: Eng>(d: &Dom<E>, resp: E::Obj) -> bool {
    common(&mut d.fetch.st.borrow_mut(), resp).is_none_or(|c| c.body.pos >= c.body.len())
}

fn closed_promise<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, reader: E::Obj) -> Option<Local<'s>> {
    match d.fetch.st.borrow().f_get(&reader) {
        Some(F::Reader { closed: Some(p), .. }) => Some(s.traced(p)),
        _ => None,
    }
}

/// Resolve the `closed` promise of the reader when the body ended. A promise that is settled stays as it is.
fn resolve_closed<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, reader: E::Obj, resp: E::Obj) -> Res<'s, ()> {
    if let Some(p) = closed_promise(d, s, reader)
        && body_ended(d, resp)
    {
        let u = s.undefined();
        s.resolve_promise(p, u)?;
    }
    Ok(())
}

/// `reader.closed` of a response body: a promise that resolves when the last byte is read or the body is cancelled, and rejects on
/// `releaseLock`.
pub(crate) fn reader_closed<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (o, resp, released) = match reader_parts(d, s, this) {
        Ok(x) => x,
        Err(e) => {
            let p = s.new_promise()?;
            return settle_s::<E>(s, p, Err(e));
        }
    };
    if let Some(p) = closed_promise(d, s, o) {
        return Ok(p);
    }
    let p = crate::browser_streams::handled_promise(d, s)?;
    if let Some(F::Reader { closed, .. }) = d.fetch.st.borrow_mut().f_get_mut(&o) {
        *closed = Some(s.trace_ref(p));
    }
    if released {
        let e = s.type_error(crate::browser_streams::RELEASED);
        return settle_s::<E>(s, p, Err(e));
    }
    resolve_closed(d, s, o, resp)?;
    Ok(p)
}

pub(crate) fn reader_cancel<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let p = s.new_promise()?;
    let r = (|| -> Res<'s, Local<'s>> {
        let (o, resp, released) = reader_parts(d, s, this)?;
        if released {
            return Err(s.type_error("This readable stream reader has been released and cannot be used to cancel its previous owner stream"));
        }
        drop_body(&mut d.fetch.st.borrow_mut(), resp);
        resolve_closed(d, s, o, resp)?;
        Ok(s.undefined())
    })();
    settle_s::<E>(s, p, r)
}

pub(crate) fn reader_release<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let (o, resp, released) = reader_parts(d, s, this)?;
    if !released {
        let (pending, ended) = (closed_promise(d, s, o), body_ended(d, resp));
        {
            let mut st = d.fetch.st.borrow_mut();
            if let Some(F::Reader { released, closed, .. }) = st.f_get_mut(&o) {
                *released = true;
                // A settled `closed` stays as it is: the next read of the property makes a new, rejected promise.
                if ended {
                    *closed = None;
                }
            }
            if let Some(c) = common(&mut st, resp) {
                c.body.locked = false;
            }
        }
        if let Some(p) = pending.filter(|_| !ended) {
            let e = s.type_error(crate::browser_streams::RELEASED);
            settle_s::<E>(s, p, Err(e))?;
        }
    }
    Ok(s.undefined())
}

// ---------------------------------------------------------------------------------------------- fetch

pub(crate) fn fetch<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (input, init) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    if crate::browser_sw::intercepts(d) {
        return crate::browser_sw::fetch(d, s, input, init);
    }
    let args = [s.engine().raw(input), s.engine().raw(init)];
    old_v::<E>(s, |it| fetch_args(d, it, &args))
}

/// `fetch(a[0], a[1])` for code of the old form.
pub(crate) fn fetch_args<E: Eng>(d: &Dom<E>, it: &mut E::Vm, a: &[E::Raw]) -> R<E, E::Raw> {
    let p = it.host_new_promise()?;
    match prepare(d, it, p, a) {
        Ok(()) => Ok(p),
        Err(e) => settle(it, p, Err(e)),
    }
}

/// Validate, apply the policy and queue. A `TypeError` rejects the promise; every other error ends the call.
fn prepare<E: Eng>(d: &Dom<E>, it: &mut E::Vm, promise: E::Raw, a: &[E::Raw]) -> R<E, ()> {
    if let Some(url) = data_input(d, it, arg::<E>(a, 0))? {
        let r = if crate::browser_web::is_blob_url(&url) { blob_response(d, it, &url)? } else { data_response(d, it, &url)? };
        return settle(it, promise, Ok(r)).map(|_| ());
    }
    let lim = d.fl();
    {
        let st = d.fetch.st.borrow();
        if st.queue.len() >= lim.max_pending {
            return Err(d.lim("fetch-queue"));
        }
        if st.started >= lim.max_started {
            return Err(d.lim("fetch-requests"));
        }
    }
    let core = make_core(d, it, arg::<E>(a, 0), arg::<E>(a, 1))?;
    if let Some((true, reason)) = core.signal.and_then(|s| d.signal_state(s)) {
        return Err(Fault::Throw(reason));
    }
    // Policy: no DNS and no socket before this passes.
    let method = wire_method(&core.method)?;
    let mut cors = policy(d, &lim, &core.url, Mode::of(core.mode), "fetch")?;
    cors.include = core.credentials == "include";
    cors.omit = core.credentials == "omit";
    cors.cache = core.cache;
    cors.integrity = (!core.integrity.is_empty()).then(|| core.integrity.clone());
    let n = core.body.as_ref().map_or(0, |b| b.len());
    {
        let mut st = d.fetch.st.borrow_mut();
        if st.retained.saturating_add(st.queued_bytes).saturating_add(n) > lim.max_retained {
            return Err(d.lim("fetch-retained"));
        }
        if let Some(s) = core.signal {
            drop(st);
            d.signal_add_algo(s, crate::browser_abort::Algo::Fetch(it.trace_value(promise)))?;
            st = d.fetch.st.borrow_mut();
        }
        st.queued_bytes += n;
        st.started += 1;
        // Wire headers: combined by name. `Accept` has a default. The client adds Host, Content-Length, User-Agent and the client hints.
        let mut headers: Vec<(String, String)> = Vec::new();
        for (name, _) in &core.headers.list {
            if !headers.iter().any(|(k, _)| k == name) {
                headers.push((name.clone(), core.headers.get(name).unwrap_or_default()));
            }
        }
        if !headers.iter().any(|(k, _)| k == "accept") {
            headers.push(("accept".into(), "*/*".into()));
        }
        if !pending_fits(&st, &lim, meta_bytes(&core.url, &headers)) {
            return Err(d.lim("fetch-queue"));
        }
        st.queue.push_back(Pending { root: it.persist_value(promise), method, url: core.url, headers, body: core.body, redirect: core.redirect, cors, xhr: None, queued: Some(std::time::Instant::now()), started: None });
    }
    d.queue_now();
    Ok(())
}

/// The origin policy: a configured document origin. A request to the document origin returns at once (`Cors::same`). A request to another
/// origin keeps the document origin, for the CORS protocol in `run_one`, or a text that blocks it before DNS or a socket.
fn policy<E: Eng>(d: &Dom<E>, lim: &FetchLimits, url: &Url, mode: Mode, api: &'static str) -> R<E, Cors> {
    let base = d.fetch_base();
    let mut st = d.fetch.st.borrow_mut();
    let Some(base) = base else {
        st.diag(lim, "blocked: no document origin is configured".into());
        return Err(Fault::Unsupported("fetch without a configured document origin (Browser::configure_fetch)"));
    };
    let mut cors = Cors { mode, page: Some(dup(&base)), ..Cors::same(api) };
    if base.same_origin(url) {
        return Ok(cors);
    }
    let (doc, to) = (origin(&base), origin(url));
    if mode == Mode::SameOrigin {
        cors.blocked = Some(format!("Fetch API cannot load {to}. Request mode is \"same-origin\" but the URL's origin is not the same as the request origin {doc}."));
    } else if base.scheme == Scheme::Https && url.scheme == Scheme::Http && !potentially_trustworthy(url) {
        cors.blocked = Some(format!("Mixed Content: The page at '{doc}' was loaded over HTTPS, but requested an insecure resource '{to}'. This request has been blocked; the content must be served over HTTPS."));
    }
    match &cors.blocked {
        Some(_) => st.diag(lim, format!("blocked: request to {to} (mode or mixed content)")),
        None => cors.doc = Some(dup(&base)),
    }
    Ok(cors)
}


/// Queue the request of an `XMLHttpRequest` with the policy, the caps and the queue of `fetch`. `headers` are combined by name.
#[allow(clippy::too_many_arguments)] // The request parts; `it` makes the handle of the XHR object.
pub(crate) fn queue_xhr<E: Eng>(d: &Dom<E>, it: &mut E::Vm, x: (E::Obj, u64), method: &str, url: Url, mut headers: Vec<(String, String)>, body: Option<Rc<Vec<u8>>>, with_credentials: bool) -> R<E, ()> {
    let lim = d.fl();
    {
        let st = d.fetch.st.borrow();
        if st.queue.len() >= lim.max_pending {
            return Err(d.lim("fetch-queue"));
        }
        if st.started >= lim.max_started {
            return Err(d.lim("fetch-requests"));
        }
    }
    let method = wire_method(method)?;
    let mut cors = policy(d, &lim, &url, Mode::Cors, "XMLHttpRequest")?;
    cors.include = with_credentials;
    let n = body.as_ref().map_or(0, |b| b.len());
    let mut st = d.fetch.st.borrow_mut();
    if st.retained.saturating_add(st.queued_bytes).saturating_add(n) > lim.max_retained {
        return Err(d.lim("fetch-retained"));
    }
    st.queued_bytes += n;
    st.started += 1;
    if !headers.iter().any(|(k, _)| k == "accept") {
        headers.push(("accept".into(), "*/*".into()));
    }
    if !pending_fits(&st, &lim, meta_bytes(&url, &headers)) {
        return Err(d.lim("fetch-queue"));
    }
    st.queue.push_back(Pending { root: it.persist_value(E::obj_raw(x.0)), method, url, headers, body, redirect: Redirect::Follow, cors, xhr: Some(x), queued: Some(std::time::Instant::now()), started: None });
    drop(st);
    d.queue_now();
    Ok(())
}

/// Queue the reply of an `XMLHttpRequest` to a `blob:` URL: no I/O. `found` is the bytes and type of the Blob, or `None` for a URL that is not in
/// the store (a network error). `url` is a stand-in for `responseURL` (the document URL). The reply settles in its turn, as any other.
#[cold]
#[inline(never)]
pub(crate) fn queue_xhr_blob<E: Eng>(d: &Dom<E>, it: &mut E::Vm, x: (E::Obj, u64), url: Url, found: Option<(Vec<u8>, String)>) -> R<E, ()> {
    let lim = d.fl();
    let mut st = d.fetch.st.borrow_mut();
    if st.queue.len() >= lim.max_pending {
        return Err(d.lim("fetch-queue"));
    }
    if st.started >= lim.max_started {
        return Err(d.lim("fetch-requests"));
    }
    let out = match found {
        Some((body, ty)) => {
            if st.retained.saturating_add(st.queued_bytes).saturating_add(body.len()) > lim.max_retained {
                return Err(d.lim("fetch-retained"));
            }
            let mut headers = vec![("content-length".to_string(), body.len().to_string())];
            if !ty.is_empty() {
                headers.push(("content-type".into(), ty));
            }
            // The turn of the reply subtracts what a worker added (`run_network_tasks_inner`).
            st.done.fetch_add(body.len(), Ordering::Relaxed);
            Outcome::Done { status: 200, url: dup(&url), redirected: false, headers, body, taint: Taint::Basic }
        }
        None => Outcome::Failed("blob URL not found"),
    };
    st.started += 1;
    let started = Some(d.fetch.client.borrow().spawn(move |_| Some((out, Vec::new(), std::time::Instant::now()))));
    st.queue.push_back(Pending { root: it.persist_value(E::obj_raw(x.0)), method: Method::Get, url, headers: Vec::new(), body: None, redirect: Redirect::Follow, cors: Cors::same("XMLHttpRequest"), xhr: Some(x), queued: None, started });
    Ok(())
}

/// Start an `XMLHttpRequest` GET as an event stream: its own thread reads the body and the page gets each chunk as it comes
/// (`Browser::run_streams`). The request is not in the queue, so a stream that never ends does not hold back the requests after it.
/// The same policy, CORS and cookies as `queue_xhr`.
pub(crate) fn queue_xhr_stream<E: Eng>(d: &Dom<E>, it: &mut E::Vm, x: (E::Obj, u64), url: Url, headers: Vec<(String, String)>, with_credentials: bool) -> R<E, ()> {
    let lim = d.fl();
    let mut cors = policy(d, &lim, &url, Mode::Cors, "XMLHttpRequest")?;
    cors.include = with_credentials;
    let mut st = d.fetch.st.borrow_mut();
    if st.started >= lim.max_started {
        return Err(d.lim("fetch-requests"));
    }
    st.started += 1;
    let (tx, rx) = std::sync::mpsc::channel();
    if st.streams.len() >= MAX_STREAMS {
        let _ = tx.send(StreamMsg::Head(Outcome::Failed("too many event streams")));
    } else {
        let mut client = d.fetch.client.borrow().fork();
        let wire = Wire { method: Method::Get, url: dup(&url), headers, body: None, redirect: Redirect::Follow, cors, queued: None };
        let fail = tx.clone();
        if std::thread::Builder::new().name("bare-event-stream".into()).spawn(move || run_stream(&mut client, &lim, &wire, &tx)).is_err() {
            let _ = fail.send(StreamMsg::Head(Outcome::Failed("no thread for the event stream")));
        }
    }
    st.streams.push(OpenStream { x: Some(x), root: Rc::new(it.persist_value(E::obj_raw(x.0))), url, rx, got: VecDeque::new(), since: std::time::Instant::now() });
    Ok(())
}

/// The thread of an event stream: send the request, then each chunk of the body as it is read.
fn run_stream(client: &mut Client, lim: &FetchLimits, wire: &Wire, tx: &std::sync::mpsc::Sender<StreamMsg>) {
    let mut body = None;
    let head = run_hops(client, lim, wire.parts(), &mut Vec::new(), Some(&mut body));
    let ok = matches!(head, Outcome::Done { .. });
    if tx.send(StreamMsg::Head(head)).is_err() || !ok {
        return;
    }
    match body {
        Some(body) => pump(body, STREAM_BYTES, tx),
        None => {
            let _ = tx.send(StreamMsg::End(None));
        }
    }
}

/// Send each chunk of `body` as it is read, then its end. A body over `cap` bytes ends with an error.
fn pump(mut body: bare_net::http::Body, cap: usize, tx: &std::sync::mpsc::Sender<StreamMsg>) {
    use std::io::Read;
    let (mut buf, mut total) = (vec![0u8; 16 << 10], 0usize);
    loop {
        let msg = match body.read(&mut buf) {
            Ok(0) => StreamMsg::End(None),
            Ok(n) if total + n > cap => StreamMsg::End(Some("the event stream passed its byte cap".into())),
            Ok(n) => {
                total += n;
                StreamMsg::Chunk(buf[..n].to_vec())
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => StreamMsg::End(Some(bare_net::cause::describe(&e))),
        };
        let end = matches!(msg, StreamMsg::End(_));
        let gone = tx.send(msg).is_err();
        // A live page sleeps until a thread wakes it (`Page::work`): the chunk must not wait for the next poll.
        bare_net::parallel::wake();
        if gone || end {
            return;
        }
    }
}

/// Take the request of an `XMLHttpRequest` out of the queue, if it is still there.
pub(crate) fn dequeue_xhr<E: Eng>(d: &Dom<E>, x: E::Obj) {
    let mut st = d.fetch.st.borrow_mut();
    st.streams.retain(|s| s.x.is_none_or(|v| v.0 != x));
    st.detached.retain(|t| t.xhr.is_none_or(|(o, _)| o != x));
    if let Some(i) = st.queue.iter().position(|t| t.xhr.is_some_and(|(o, _)| o == x)) {
        let t = st.queue.remove(i).expect("position");
        st.queued_bytes -= t.body.as_ref().map_or(0, |b| b.len());
    }
}

// ---------------------------------------------------------------------------------------------- the network driver

/// What the page may see of a reply (the response tainting of the Fetch Standard).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taint {
    /// The document origin, or the same origin all the way: everything.
    Basic,
    /// Another origin that passed the CORS check: the safelisted and the exposed headers.
    Cors,
    /// `no-cors` to another origin: status 0, no header, no body.
    Opaque,
    /// `redirect: "manual"` met a redirect: status 0, no header, no body, but the URL of the hop.
    OpaqueRedirect,
}

pub(crate) enum Outcome {
    Done { status: u16, url: Url, redirected: bool, headers: Vec<(String, String)>, body: Vec<u8>, taint: Taint },
    /// The CORS check or a policy refused the request (or its reply). The text goes to the console of the page. It holds no path, query or request header value.
    Blocked(String),
    /// A network error or a policy stop. The label holds no header value, path or query.
    Failed(&'static str),
    /// A network error, with its cause (`bare_net::cause::describe`). The text goes to diagnostics only: the page sees `Failed to fetch`.
    Net(String),
    /// The reply is bigger than the cap: a resource error, not a JS error.
    TooBig,
    /// A `text/event-stream` reply of `fetch`: the head, and the body still on the connection. The promise resolves at once, and
    /// `response.body` gives each chunk as it comes (`run_stream`).
    Stream { status: u16, url: Url, redirected: bool, headers: Vec<(String, String)>, taint: Taint, body: bare_net::http::Body },
}


fn run_one(client: &mut Client, lim: &FetchLimits, first: Parts<'_>, diag: &mut Vec<String>) -> Outcome {
    run_hops(client, lim, first, diag, None)
}

/// `run_one`. With `stream`, the last reply is not read: its `Outcome::Done` has an empty body, and `stream` gets the body that reads
/// from the connection (`run_stream`).
fn run_hops(client: &mut Client, lim: &FetchLimits, first: Parts<'_>, diag: &mut Vec<String>, mut stream: Option<&mut Option<bare_net::http::Body>>) -> Outcome {
    let cors = first.cors;
    if let Some(t) = &cors.blocked {
        return Outcome::Blocked(t.clone());
    }
    let first_origin = dup(first.url);
    // A request to the document origin has `doc: None`: its taint is `Basic` until a redirect leaves the origin.
    let doc = cors.doc.as_ref().unwrap_or(&first_origin);
    let mut taint = match (&cors.doc, cors.mode) {
        (None, _) => Taint::Basic,
        (_, Mode::NoCors) => Taint::Opaque,
        _ => Taint::Cors,
    };
    // Fetch standard: set when a redirect leaves a hop that is not the origin of the document. The `Origin` header is then `null`.
    let mut null_origin = false;
    let (mut method, mut url, mut headers, mut body) = (first.method, dup(first.url), first.headers.to_vec(), first.body);
    let mut redirected = false;
    let mut site = "same-origin";
    for hop in 0..=lim.max_redirects {
        site = metadata_site(doc, &url, site);
        // Fetch Standard, "append a request `Origin` header": a CORS request, and every request that is not GET or HEAD, also to the same origin.
        let origin_s = (taint == Taint::Cors || !method.safe()).then(|| if null_origin { "null".to_string() } else { origin(doc) });
        if taint == Taint::Cors && needs_preflight(method, &headers) {
            let o = origin_s.as_deref().unwrap_or("null");
            if let Err(out) = preflight(client, lim, &url, method, &headers, o, cors, doc) {
                return out;
            }
        }
        let metadata = potentially_trustworthy(&url);
        let referer = cors.page.as_ref().and_then(|p| crate::resources::referrer(p, &url));
        let extra = usize::from(origin_s.is_some()) + usize::from(referer.is_some()) + if metadata { 3 } else { 0 };
        let mut wire: Vec<(&str, &str)> = Vec::with_capacity(headers.len() + extra);
        wire.extend(headers.iter().map(|(n, v)| (n.as_str(), v.as_str())));
        if let Some(r) = &referer {
            wire.push(("referer", r));
        }
        if let Some(o) = &origin_s {
            wire.push(("origin", o));
        }
        // Browser metadata is not an author header and must not trigger a preflight. Compute it
        // for each hop, retaining the least-trusted relation across the full redirect chain.
        if metadata {
            wire.push(("sec-fetch-site", site));
            wire.push(("sec-fetch-mode", match cors.mode {
                Mode::Cors => "cors", Mode::NoCors => "no-cors", Mode::SameOrigin => "same-origin",
            }));
            wire.push(("sec-fetch-dest", "empty"));
        }
        // Cookies: `include` sends them to any origin, `same-origin` (the default, and XHR without `withCredentials`) only to the origin of the
        // document, `omit` never. The same rule decides if the reply may set one.
        let cookies = Cookies { on: cors.include || !cors.omit && doc.same_origin(&url), ctx: Ctx::Embedded };
        let req = NetRequest { cookies, method, url: &url, headers: &wire, body: body.unwrap_or(&[]) };
        // A `fetch` whose reply is a `text/event-stream` keeps its body on the connection: such a reply may never end.
        let sniff = stream.is_none() && cors.api == "fetch" && cors.integrity.is_none() && matches!(taint, Taint::Basic | Taint::Cors);
        let mut live = None;
        let sent = match stream.as_deref_mut() {
            None => client.send_once_mode(&req, lim.max_response_body, |r| sniff && event_stream(r), cors.cache).map(|(r, b)| {
                live = b;
                r
            }),
            Some(out) => client.send_stream_once(&req).map(|s| {
                *out = Some(s.body);
                s.response
            }),
        };
        let resp = match sent {
            Ok(r) => r,
            Err(e) if e.to_string() == "the reply is too big" => return Outcome::TooBig,
            Err(e) => return Outcome::Net(bare_net::cause::describe(&*e)),
        };
        let resp = unwrap_arc(resp);
        // Every reply of a CORS request is checked, also a redirect.
        if taint == Taint::Cors
            && let Err(reason) = cors_check(&resp.headers, origin_s.as_deref().unwrap_or("null"), cors.include)
        {
            return Outcome::Blocked(blocked_text(cors, &url, doc, &reason));
        }
        if matches!(resp.status, 301 | 302 | 303 | 307 | 308)
            && let Some(location) = resp.headers.iter().find(|(n, _)| n == "location").map(|(_, v)| v.clone())
        {
            if first.redirect == Redirect::Error {
                return Outcome::Failed("redirect refused (redirect: error)");
            }
            if first.redirect == Redirect::Manual {
                return Outcome::Done { status: 0, url, redirected: false, headers: Vec::new(), body: Vec::new(), taint: Taint::OpaqueRedirect };
            }
            let Ok(target) = url.join(&location) else { return Outcome::Failed("redirect to an invalid URL") };
            // Checked before any DNS or socket for the target.
            if url.scheme == Scheme::Https && target.scheme == Scheme::Http {
                diag.push(format!("blocked: https to http redirect from {}", origin(&url)));
                return Outcome::Failed("https to http redirect refused");
            }
            if !doc.same_origin(&target) {
                if cors.mode == Mode::SameOrigin {
                    diag.push(format!("blocked: cross-origin redirect from {} to {} (mode same-origin)", origin(&url), origin(&target)));
                    return Outcome::Failed("cross-origin redirect refused");
                }
                if taint == Taint::Basic {
                    taint = if cors.mode == Mode::NoCors { Taint::Opaque } else { Taint::Cors };
                }
            }
            if taint == Taint::Cors && !target.same_origin(&url) && !doc.same_origin(&url) {
                null_origin = true;
            }
            if !target.same_origin(&url) {
                headers.retain(|(n, _)| n != "authorization");
            }
            if hop == lim.max_redirects {
                return Outcome::Failed("too many redirects");
            }
            // Fetch standard, "HTTP-redirect fetch": 301/302 turn a POST into a GET; 303 turns all but GET and HEAD into a GET; 307/308 keep both.
            if (method == Method::Post && matches!(resp.status, 301 | 302)) || (resp.status == 303 && !matches!(method, Method::Get | Method::Head)) {
                method = Method::Get;
                body = None;
                headers.retain(|(n, _)| !["content-type", "content-encoding", "content-language", "content-location"].contains(&n.as_str()));
            }
            url = target;
            redirected = true;
            continue;
        }
        if resp.encoded() {
            diag.push(format!("blocked: compressed response from {} (not supported)", origin(&url)));
            return Outcome::Failed("compressed response");
        }
        if let Some(body) = live {
            let headers = if taint == Taint::Cors { expose(resp.headers, cors.include) } else { resp.headers };
            return Outcome::Stream { status: resp.status, url, redirected, headers, taint, body };
        }
        // Subresource Integrity: an opaque reply cannot be checked, so it fails.
        if let Some(m) = &cors.integrity && !(matches!(taint, Taint::Basic | Taint::Cors) && sri_match(m, &resp.body)) {
            diag.push(format!("blocked: the integrity of {url} does not match"));
            return Outcome::Failed("integrity");
        }
        return match taint {
            Taint::Basic => Outcome::Done { status: resp.status, url, redirected, headers: resp.headers, body: resp.body, taint },
            Taint::Cors => Outcome::Done { status: resp.status, url, redirected, headers: expose(resp.headers, cors.include), body: resp.body, taint },
            Taint::Opaque | Taint::OpaqueRedirect => Outcome::Done { status: 0, url, redirected: false, headers: Vec::new(), body: Vec::new(), taint },
        };
    }
    Outcome::Failed("too many redirects")
}

/// A 2xx reply whose media type is `text/event-stream`.
fn event_stream(r: &bare_net::http::Response) -> bool {
    (200..300).contains(&r.status) && r.header("content-type").and_then(|v| v.split(';').next()).is_some_and(|m| m.trim().eq_ignore_ascii_case("text/event-stream"))
}

/// Subresource Integrity, "do bytes match metadataList": the metadata is a list of `sha256-`, `sha384-` or `sha512-` and a base64
/// digest (options after `?` are ignored). Only the strongest algorithm in the list counts; one of its digests must match. A list with
/// no known algorithm matches. The digest may be base64 or base64url, with or without padding.
pub(crate) fn sri_match(metadata: &str, body: &[u8]) -> bool {
    let algs = ["sha256", "sha384", "sha512"];
    let items: Vec<(usize, &str)> = metadata.split_ascii_whitespace().filter_map(|t| {
        let (alg, rest) = t.split_once('-')?;
        Some((algs.iter().position(|a| alg.eq_ignore_ascii_case(a))?, rest.split('?').next().unwrap_or("")))
    }).collect();
    let Some(best) = items.iter().map(|i| i.0).max() else { return true };
    let digest: Vec<u8> = match best {
        0 => bare_tls::sha256::sha256(body).to_vec(),
        1 => bare_tls::sha384::sha384(body).to_vec(),
        _ => bare_tls::sha512::sha512(body).to_vec(),
    };
    let ours = crate::browser_encoding::base64(&digest);
    let ours = ours.trim_end_matches('=');
    items.iter().filter(|i| i.0 == best).any(|(_, v)| {
        let v = v.trim_end_matches('=');
        v.len() == ours.len() && v.bytes().zip(ours.bytes()).all(|(a, b)| a == b || (a, b) == (b'-', b'+') || (a, b) == (b'_', b'/'))
    })
}

// ---------------------------------------------------------------------------------------------- CORS

fn blocked_text(c: &Cors, url: &Url, doc: &Url, reason: &str) -> String {
    format!("Access to {} at '{}' from origin '{}' has been blocked by CORS policy: {reason}", c.api, origin(url), origin(doc))
}

/// The value of a response header with the same name given more than once joined with ", " (the Fetch Standard "get").
fn combined(headers: &[(String, String)], name: &str) -> Option<String> {
    let mut it = headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.trim_matches(['\t', ' ']));
    let mut out = it.next()?.to_string();
    for v in it {
        out.push_str(", ");
        out.push_str(v);
    }
    Some(out)
}

/// The CORS check of the Fetch Standard. `origin` is the serialized request origin (`null` when tainted). The error is the text after
/// "blocked by CORS policy: " in Chrome.
pub(crate) fn cors_check(headers: &[(String, String)], origin: &str, include: bool) -> Result<(), String> {
    let Some(allow) = combined(headers, "access-control-allow-origin") else {
        return Err("No 'Access-Control-Allow-Origin' header is present on the requested resource.".into());
    };
    if allow.contains(',') {
        return Err(format!("The 'Access-Control-Allow-Origin' header contains multiple values '{allow}', but only one is allowed."));
    }
    if allow == "*" {
        if !include {
            return Ok(());
        }
        return Err("The value of the 'Access-Control-Allow-Origin' header in the response must not be the wildcard '*' when the request's credentials mode is 'include'.".into());
    }
    if allow != origin {
        return Err(format!("The 'Access-Control-Allow-Origin' header has a value '{allow}' that is not equal to the supplied origin."));
    }
    if include {
        let v = combined(headers, "access-control-allow-credentials").unwrap_or_default();
        if v != "true" {
            return Err(format!("The value of the 'Access-Control-Allow-Credentials' header in the response is '{v}' which must be 'true' when the request's credentials mode is 'include'."));
        }
    }
    Ok(())
}

/// The headers a script may read from a CORS reply: the safelisted ones and `Access-Control-Expose-Headers` (`*` only without credentials).
fn expose(mut headers: Vec<(String, String)>, include: bool) -> Vec<(String, String)> {
    const SAFE: [&str; 7] = ["cache-control", "content-language", "content-length", "content-type", "expires", "last-modified", "pragma"];
    let list = combined(&headers, "access-control-expose-headers").unwrap_or_default().to_ascii_lowercase();
    let names: Vec<&str> = list.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
    let all = !include && names.contains(&"*");
    headers.retain(|(n, _)| all || SAFE.contains(&n.as_str()) || names.contains(&n.as_str()));
    headers
}

/// A request header that does not need a preflight: the Fetch Standard "CORS-safelisted request-header".
fn safelisted_request_header(n: &str, v: &str) -> bool {
    matches!(n, "accept" | "accept-language" | "content-language" | "content-type")
        && v.len() <= 128
        && !v.bytes().any(|b| (b < b' ' && b != b'\t') || b == 0x7f || b"\"():<>?@[\\]{}".contains(&b))
        && (n != "content-type" || matches!(v.split(';').next().unwrap_or("").trim().to_ascii_lowercase().as_str(), "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"))
}

fn needs_preflight(method: Method, headers: &[(String, String)]) -> bool {
    !matches!(method, Method::Get | Method::Head | Method::Post) || headers.iter().any(|(n, v)| !safelisted_request_header(n, v))
}

/// `Access-Control-Max-Age` in seconds: 5 when it is absent or not a number, at most 600 (the cap of Chrome).
pub(crate) fn preflight_max_age(v: Option<&str>) -> u64 {
    match v.map(str::trim) {
        Some(v) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => v.parse::<u64>().unwrap_or(u64::MAX).min(600),
        _ => 5,
    }
}

/// Preflights that passed: the key (origin, credentials, URL, method, header names) and when the entry ends. One list for the process,
/// as the cache of a browser profile is for all its pages.
static PREFLIGHTS: std::sync::Mutex<Vec<(String, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
const PREFLIGHT_ENTRIES: usize = 256;

/// The preflight of a request to another origin: an `OPTIONS` with `Access-Control-Request-Method` and `-Headers`, no body and no
/// credentials. `Err` holds the outcome of the whole request.
#[allow(clippy::too_many_arguments)]
fn preflight(client: &mut Client, lim: &FetchLimits, url: &Url, method: Method, headers: &[(String, String)], origin_s: &str, cors: &Cors, doc: &Url) -> Result<(), Outcome> {
    let mut names: Vec<&str> = headers.iter().filter(|(n, v)| !safelisted_request_header(n, v)).map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let names = names.join(",");
    let key = format!("{origin_s}\n{}\n{url}\n{}\n{names}", u8::from(cors.include), method.as_str());
    let now = std::time::Instant::now();
    {
        let mut c = PREFLIGHTS.lock().unwrap_or_else(|e| e.into_inner());
        c.retain(|(_, t)| *t > now);
        if c.iter().any(|(k, _)| *k == key) {
            return Ok(());
        }
    }
    let mut h: Vec<(&str, &str)> = vec![("origin", origin_s), ("access-control-request-method", method.as_str()), ("accept", "*/*")];
    if !names.is_empty() {
        h.push(("access-control-request-headers", &names));
    }
    let req = NetRequest { cookies: Default::default(), method: Method::Options, url, headers: &h, body: &[] };
    let resp = match client.send_once(&req, lim.max_response_body) {
        Ok(r) => unwrap_arc(r),
        Err(e) => return Err(Outcome::Net(bare_net::cause::describe(&*e))),
    };
    let fail = |reason: &str| Err(Outcome::Blocked(blocked_text(cors, url, doc, reason)));
    const PRE: &str = "Response to preflight request doesn't pass access control check: ";
    if !(200..300).contains(&resp.status) {
        return fail(&format!("{PRE}It does not have HTTP ok status."));
    }
    if let Err(r) = cors_check(&resp.headers, origin_s, cors.include) {
        return fail(&format!("{PRE}{r}"));
    }
    let list = |name: &str| combined(&resp.headers, name).unwrap_or_default();
    let (methods, allowed) = (list("access-control-allow-methods"), list("access-control-allow-headers").to_ascii_lowercase());
    let methods: Vec<&str> = methods.split(',').map(str::trim).collect();
    let allowed: Vec<&str> = allowed.split(',').map(str::trim).collect();
    let star = !cors.include;
    if !(methods.contains(&method.as_str()) || matches!(method, Method::Get | Method::Head | Method::Post) || (star && methods.contains(&"*"))) {
        return fail(&format!("Method {} is not allowed by Access-Control-Allow-Methods in preflight response.", method.as_str()));
    }
    for n in names.split(',').filter(|n| !n.is_empty()) {
        if !(allowed.contains(&n) || (star && allowed.contains(&"*") && n != "authorization")) {
            return fail(&format!("Request header field {n} is not allowed by Access-Control-Allow-Headers in preflight response."));
        }
    }
    let secs = preflight_max_age(combined(&resp.headers, "access-control-max-age").as_deref());
    if secs > 0 {
        let mut c = PREFLIGHTS.lock().unwrap_or_else(|e| e.into_inner());
        if c.len() >= PREFLIGHT_ENTRIES {
            c.remove(0);
        }
        c.push((key, now + std::time::Duration::from_secs(secs)));
    }
    Ok(())
}

fn unwrap_arc(a: std::sync::Arc<bare_net::http::Response>) -> bare_net::http::Response {
    std::sync::Arc::try_unwrap(a).unwrap_or_else(|a| (*a).clone())
}

fn finish<E: Eng>(d: &Dom<E>, it: &mut E::Vm, promise: E::Raw, outcome: Outcome) -> R<E, ()> {
    let r = match outcome {
        Outcome::Failed(_) | Outcome::Net(_) | Outcome::Blocked(_) => {
            let e = it.type_error_o("Failed to fetch");
            Err(e)
        }
        Outcome::TooBig => return Err(d.lim("fetch-response-body")),
        Outcome::Done { status, url, redirected, headers, body, taint } => build_response(d, it, status, url, redirected, headers, body, taint, None),
        Outcome::Stream { status, url, redirected, headers, taint, body } => stream_response(d, it, status, url, redirected, headers, taint, body),
    };
    settle(it, promise, r).map(|_| ())
}

/// The response of a `text/event-stream` reply: its `body` is a ReadableStream that a thread fills as the bytes come (`pump`,
/// `Browser::run_streams`), at most `max_response_body` bytes. It does not hold the page, as an `EventSource` does not.
#[allow(clippy::too_many_arguments)]
fn stream_response<E: Eng>(d: &Dom<E>, it: &mut E::Vm, status: u16, url: Url, redirected: bool, headers: Vec<(String, String)>, taint: Taint, body: bare_net::http::Body) -> R<E, E::Raw> {
    let (src, ctl) = run::<E, _>(it, |s| {
        let (strm, ctl) = streams::host_stream(d, s)?;
        Ok((s.engine().raw(strm), ctl))
    })?;
    let Val::Object(src) = E::kind(src) else { return Err(Fault::Unsupported("a host stream that is not an object")) };
    let r = build_response(d, it, status, dup(&url), redirected, headers, Vec::new(), taint, Some(src))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let cap = d.fl().max_response_body;
    let mut st = d.fetch.st.borrow_mut();
    if st.streams.len() >= MAX_STREAMS {
        let _ = tx.send(StreamMsg::End(Some("too many event streams".into())));
    } else {
        let fail = tx.clone();
        if std::thread::Builder::new().name("bare-fetch-stream".into()).spawn(move || pump(body, cap, &tx)).is_err() {
            let _ = fail.send(StreamMsg::End(Some("no thread for the event stream".into())));
        }
    }
    st.streams.push(OpenStream { x: None, root: Rc::new(it.persist_value(E::obj_raw(ctl))), url, rx, got: VecDeque::new(), since: std::time::Instant::now() });
    Ok(r)
}

/// The text of a `fetch` input that is a string or a `URL` object, when it is a `data:` or a `blob:` URL.
fn data_input<E: Eng>(d: &Dom<E>, it: &mut E::Vm, v: E::Raw) -> R<E, Option<String>> {
    let s = match E::kind(v) {
        // A string that does not start with `data:` costs no copy.
        Val::String(id) => {
            let Ok(u) = it.h_str_units(id) else { return Ok(None) };
            let u = &u[u.iter().take_while(|&&c| c <= 32).count()..];
            if !u.get(..5).is_some_and(|p| [b"data:", b"blob:"].iter().any(|t| p.iter().zip(*t).all(|(&c, &b)| c < 128 && (c as u8).eq_ignore_ascii_case(&b)))) {
                return Ok(None);
            }
            d.string_arg(it, v)?
        }
        Val::Object(o) if d.nav.s.borrow().urls.contains_key(&o) => d.string_arg(it, v)?,
        _ => return Ok(None),
    };
    let t = s.trim_matches(|c: char| c <= ' ');
    Ok(t.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("data:") || p.eq_ignore_ascii_case("blob:")).then(|| t.to_string()))
}

/// The response of `fetch('data:...')`: status 200, the media type of the URL as `content-type`, the decoded body. No network, no CORS.
/// A URL with no comma or bad base64 is a network error (`TypeError`). The fragment is not part of the body.
fn data_response<E: Eng>(d: &Dom<E>, it: &mut E::Vm, url: &str) -> R<E, E::Raw> {
    let bare = url.split_once('#').map_or(url, |u| u.0);
    let Some(body) = crate::images::data_url(bare) else { return Err(it.type_error_o("Failed to fetch")) };
    let head = bare[5..].split_once(',').map_or("", |h| h.0).trim();
    let head = match head.len().checked_sub(7).filter(|&i| head.is_char_boundary(i) && head[i..].eq_ignore_ascii_case(";base64")) {
        Some(i) => &head[..i],
        None => head,
    };
    let mime = if head.is_empty() { "text/plain;charset=US-ASCII".to_string() } else if head.starts_with(';') { format!("text/plain{head}") } else { head.to_string() };
    plain_response(d, it, url, Some(mime), body)
}

/// The response of `fetch('blob:...')`: status 200, the type of the Blob as `content-type` (none when it is empty), its bytes. No network,
/// no CORS. A URL that is not in the store (never made, revoked) is a network error (`TypeError`).
#[cold]
#[inline(never)]
fn blob_response<E: Eng>(d: &Dom<E>, it: &mut E::Vm, url: &str) -> R<E, E::Raw> {
    let Some((body, ty)) = crate::browser_web::blob_url_read(d, url) else { return Err(it.type_error_o("Failed to fetch")) };
    it.charge_o((body.len() / 64) as u64)?;
    plain_response(d, it, url, (!ty.is_empty()).then_some(ty), body)
}

fn plain_response<E: Eng>(d: &Dom<E>, it: &mut E::Vm, url: &str, mime: Option<String>, body: Vec<u8>) -> R<E, E::Raw> {
    let lim = d.fl();
    let mut list = HeaderList::new(Guard::Response);
    if let Some(mime) = mime {
        list.append(&lim, "content-type".into(), mime).map_err(|e| d.herr(it, e))?;
    }
    list.guard = Guard::Immutable;
    let body = Some(Rc::new(body));
    d.reserve(it, 2, body.as_ref().map_or(0, |b| b.len()))?;
    let h = d.headers_obj(it, list)?;
    let r = RespData { c: Common { headers: edge::<E>(it, h), body: Body::new(body) }, status: 200, status_text: String::new(), url: url.to_string(), redirected: false, ty: "basic", stream: None };
    Ok(E::obj_raw(d.add_obj(it, Pr::Response, F::Response(r))?))
}

// Each argument is a field of the response; a bundle struct would only move the copies.
#[allow(clippy::too_many_arguments)]
/// `stream`: the ReadableStream of a body that is still on the connection (`stream_response`).
fn build_response<E: Eng>(d: &Dom<E>, it: &mut E::Vm, status: u16, url: Url, redirected: bool, headers: Vec<(String, String)>, body: Vec<u8>, taint: Taint, stream: Option<E::Obj>) -> R<E, E::Raw> {
    let lim = d.fl();
    let mut list = HeaderList::new(Guard::Response);
    for (n, v) in headers {
        let v = v.trim_matches(['\t', ' ']).to_string();
        list.append(&lim, n.to_ascii_lowercase(), v).map_err(|e| d.herr(it, e))?;
    }
    list.guard = Guard::Immutable;
    let body = (stream.is_none() && !status_null_body(status) && !matches!(taint, Taint::Opaque | Taint::OpaqueRedirect)).then(|| Rc::new(body));
    d.reserve(it, 2, body.as_ref().map_or(0, |b| b.len()))?;
    let h = d.headers_obj(it, list)?;
    let stream = stream.map(|o| edge::<E>(it, o));
    let r = RespData { c: Common { headers: edge::<E>(it, h), body: Body::new(body) }, status, status_text: String::new(), url: if taint == Taint::Opaque { String::new() } else { url.to_string() }, redirected, ty: ["basic", "cors", "opaque", "opaqueredirect"][taint as usize], stream };
    Ok(E::obj_raw(d.add_obj(it, Pr::Response, F::Response(r))?))
}

impl<E: Eng> Browser<E> {
    /// Set the document origin and the HTTP client. Call it before scripts run. Without it, `fetch` is `Unsupported`.
    pub fn configure_fetch(&mut self, cfg: FetchConfig) -> Result<(), String> {
        let base = cfg.base_url.as_deref().map(crate::browser_doc_url::doc_url).transpose()?;
        let f = &self.dom.fetch;
        f.lim.set(cfg.limits);
        let mut client = cfg.client;
        client.set_identity(crate::browser_web::wire_identity(self.dom.emu.borrow().as_deref()));
        client.set_site(base.as_ref().map(bare_net::cookie::site_of));
        // `document.cookie` uses the jar of the client that `fetch` uses (`run_page` makes all clients of a page share one).
        self.dom.nav.s.borrow_mut().store.use_jar(client.jar());
        *f.client.borrow_mut() = client;
        f.st.borrow_mut().base = base;
        Ok(())
    }

    /// The hook for the document URL (a navigation or `history.pushState` changes it). It sets the origin that `fetch` may
    /// reach and resolves relative URLs. Requests already queued keep the origin they were made for.
    pub fn update_fetch_base_url(&mut self, url: &str) -> Result<(), String> {
        let base = Url::parse(url)?;
        self.dom.fetch.st.borrow_mut().base = Some(base);
        Ok(())
    }

    /// Requests that wait for [`Browser::run_network_tasks`].
    pub fn pending_fetches(&self) -> usize {
        self.dom.sync_detached();
        self.dom.fetch.st.borrow().queue.len()
    }

    /// Requests of the queue that were queued at `t` or later (`Page::hide` waits for them).
    pub(crate) fn fetches_since(&self, t: std::time::Instant) -> usize {
        self.dom.sync_detached();
        self.dom.fetch.st.borrow().queue.iter().filter(|p| p.queued.is_some_and(|q| q >= t)).count()
    }

    /// Add the requests that wait to `out` (`Page::pending`): each fetch and XHR of the queue, and each open event stream. A stream
    /// does not hold the page (`Page::idle`): it can stay open for as long as the page lives.
    pub(crate) fn waiting_requests(&self, out: &mut Vec<crate::page::Waiting>) {
        let st = self.dom.fetch.st.borrow();
        for p in &st.queue {
            let age = p.queued.map_or(std::time::Duration::ZERO, |t| t.elapsed());
            out.push(crate::page::Waiting { kind: if p.xhr.is_some() { "xhr" } else { "fetch" }, method: p.method.as_str(), url: p.url.to_string(), age, holds: true, state: match &p.started {
                None => "not sent",
                Some(t) if t.done() => "reply in",
                Some(_) => "",
            } });
        }
        for p in &st.detached {
            out.push(crate::page::Waiting { kind: if p.xhr.is_some() { "xhr" } else { "fetch" }, method: "GET", url: p.url.to_string(), age: p.queued.map_or(std::time::Duration::ZERO, |t| t.elapsed()), holds: false, state: "" });
        }
        for s in &st.streams {
            out.push(crate::page::Waiting { kind: "stream", method: "GET", url: s.url.to_string(), age: s.since.elapsed(), holds: false, state: "" });
        }
        for k in self.dom.fetch.sockets.borrow().iter() {
            out.push(crate::page::Waiting { kind: "websocket", method: "GET", url: k.url.clone(), age: k.since.elapsed(), holds: false, state: "" });
        }
    }

    /// Can a queued request settle now without a wait? `None`: none is queued. `Some(false)`: no reply is in yet.
    /// A request that has not started counts as ready: its turn starts it. Only the first request counts, but on a live page any one does.
    pub(crate) fn fetch_ready(&self) -> Option<bool> {
        self.dom.sync_detached();
        let st = self.dom.fetch.st.borrow();
        st.queue.front()?;
        Some(next_ready(&st.queue, self.dom.fetch.live.get()).is_some())
    }

    /// Event streams and WebSockets: `Some(true)` when one has a message for the page, `Some(false)` when some are open and none has,
    /// `None` when none is open.
    pub(crate) fn streams_ready(&self) -> Option<bool> {
        if self.dom.fetch.webrtc.borrow_mut().pull() {
            return Some(true);
        }
        let mut socks = self.dom.fetch.sockets.borrow_mut();
        if !socks.is_empty() {
            let mut any = false;
            for k in socks.iter_mut() {
                any |= k.pull();
            }
            if any {
                return Some(true);
            }
        }
        let open = !socks.is_empty();
        drop(socks);
        let mut st = self.dom.fetch.st.borrow_mut();
        if open && st.streams.is_empty() {
            return Some(false);
        }
        if st.streams.is_empty() {
            // A detached long-poll is open and its reply is not in (one that came is back in `queue`).
            return (!st.detached.is_empty()).then_some(false);
        }
        let mut any = false;
        for s in &mut st.streams {
            while let Ok(m) = s.rx.try_recv() {
                s.got.push_back(m);
            }
            any |= !s.got.is_empty();
        }
        Some(any)
    }

    /// Give the page what the event streams received (`Browser::xhr_stream_deliver`). A stream that ended is dropped. Gives how many
    /// messages were delivered.
    pub fn run_streams(&mut self) -> R<E, usize> {
        if self.streams_ready() != Some(true) {
            return Ok(0);
        }
        let sockets = if self.dom.fetch.sockets.borrow().is_empty() { 0 } else { crate::browser_websocket::run_sockets(&self.dom, &mut self.it)? };
        let sockets = sockets + if self.dom.fetch.webrtc.borrow().open() { crate::browser_webrtc::run(&self.dom, &mut self.it)? } else { 0 };
        let dom = self.dom.clone();
        let lim = dom.fl();
        #[allow(clippy::type_complexity)] // A one-off tuple: a named alias would add nothing.
        let msgs: Vec<(Option<(E::Obj, u64)>, Rc<Persistent>, StreamMsg)> = {
            let mut st = dom.fetch.st.borrow_mut();
            let st = &mut *st;
            let (mut msgs, mut diag) = (Vec::new(), Vec::new());
            st.streams.retain_mut(|s| {
                let mut open = true;
                for m in s.got.drain(..) {
                    match &m {
                        StreamMsg::Head(Outcome::Done { .. }) | StreamMsg::Chunk(_) => {}
                        StreamMsg::Head(Outcome::Net(cause)) | StreamMsg::End(Some(cause)) => {
                            diag.push(format!("failed: network error ({}): {cause}", origin(&s.url)));
                            open = false;
                        }
                        StreamMsg::Head(Outcome::Blocked(_)) => {
                            diag.push(format!("failed: blocked by CORS or the request policy ({})", origin(&s.url)));
                            open = false;
                        }
                        _ => open = false,
                    }
                    msgs.push((s.x, s.root.clone(), m));
                }
                open
            });
            for t in diag {
                st.diag(&lim, t);
            }
            msgs
        };
        let n = msgs.len();
        for (x, root, m) in msgs {
            if let StreamMsg::Head(Outcome::Blocked(text)) = &m {
                crate::browser_console::push_text(&dom, &mut self.it, crate::browser_console::ConsoleLevel::Error, text);
            }
            let Some((x, seq)) = x else {
                // A `fetch` body: the response resolved at its head, so only the chunks and the end go to its stream.
                let msg = match &m {
                    StreamMsg::Head(_) => continue,
                    StreamMsg::Chunk(b) => Some(Ok(b.clone())),
                    StreamMsg::End(None) => None,
                    StreamMsg::End(Some(_)) => Some(Err("network error")),
                };
                let open = self.it.host_scope_o(|it| {
                    let ctl = it.persistent_value(&root);
                    let Val::Object(ctl) = E::kind(ctl) else { return Ok(false) };
                    let open = run::<E, _>(it, |s| streams::host_push(&dom, s, ctl, msg))?;
                    it.host_checkpoint()?;
                    Ok(open)
                })?;
                if !open {
                    dom.fetch.st.borrow_mut().streams.retain(|s| !Rc::ptr_eq(&s.root, &root));
                }
                continue;
            };
            self.xhr_stream_deliver(x, seq, m)?;
        }
        Ok(n + sockets)
    }

    /// Run up to `max` queued requests, oldest first (on a live page, the oldest whose reply is in). Each one does its blocking I/O, settles its promise and runs a microtask
    /// checkpoint, so a callback may queue the next request: it runs in this call if `max` allows. Returns how many ran.
    /// A `Limit` ends the call (the VM is then unusable, as for any other limit).
    pub fn run_network_tasks(&mut self, max: usize) -> R<E, usize> {
        let dom = self.dom.clone();
        if let Some(e) = dom.fetch.st.borrow().halted { return Err(e); }
        let result = self.run_network_tasks_inner(max);
        if let Err(e) = result { dom.fetch.st.borrow_mut().halted = Some(e); }
        result
    }

    fn run_network_tasks_inner(&mut self, max: usize) -> R<E, usize> {
        let dom = self.dom.clone();
        self.it.host_scope_o(|it| it.host_checkpoint().map(|_| ()))?;
        let mut n = 0;
        while n < max {
            let lim = dom.fl();
            dom.start_queued();
            if dom.fetch.live.get() && self.fetch_ready() == Some(false) {
                break;
            }
            let Some(mut task) = ({
                let mut st = dom.fetch.st.borrow_mut();
                let t = next_ready(&st.queue, dom.fetch.live.get()).and_then(|i| st.queue.remove(i));
                if let Some(t) = &t {
                    st.queued_bytes -= t.body.as_ref().map_or(0, |b| b.len());
                }
                t
            }) else {
                break;
            };
            n += 1;
            // `arrived`: when the reply came, which may be long before this turn (an XHR timeout counts until then).
            let (outcome, diag, arrived) = bare_net::trace::blocked(|| match task.started.take().map(|t| t.wait()) {
                Some(Some(Some(out))) => {
                    if let Outcome::Done { body, .. } = &out.0 {
                        dom.fetch.st.borrow().done.fetch_sub(body.len(), Ordering::Relaxed);
                    }
                    out
                }
                // A lost worker is a network error.
                Some(None) => (Outcome::Net("worker lost: the thread of the request ended".into()), Vec::new(), std::time::Instant::now()),
                Some(Some(None)) | None => {
                    let mut diag = Vec::new();
                    if let Some(t) = task.queued {
                        bare_net::trace::wanted(t);
                    }
                    (run_one(&mut dom.fetch.client.borrow_mut(), &lim, task.parts(), &mut diag), diag, std::time::Instant::now())
                }
            });
            {
                let mut st = dom.fetch.st.borrow_mut();
                match &outcome {
                    Outcome::Failed(label) => st.diag(&lim, format!("failed: {label} ({})", origin(&task.url))),
                    Outcome::Net(cause) => st.diag(&lim, format!("failed: network error ({}): {cause}", origin(&task.url))),
                    Outcome::Blocked(_) => st.diag(&lim, format!("failed: blocked by CORS or the request policy ({})", origin(&task.url))),
                    _ => {}
                }
                for t in diag {
                    st.diag(&lim, t);
                }
            }
            if let Outcome::Blocked(text) = &outcome {
                crate::browser_console::push_text(&dom, &mut self.it, crate::browser_console::ConsoleLevel::Error, text);
            }
            if let Some((x, seq)) = task.xhr {
                self.xhr_deliver(x, seq, outcome, arrived)?;
                continue;
            }
            self.it.host_scope_o(|it| {
                let promise = it.persistent_value(&task.root);
                finish(&dom, it, promise, outcome)?;
                it.host_checkpoint().map(|_| ())
            })?;
        }
        Ok(n)
    }

    /// Reject every queued request with an `AbortError`. A request that already started its I/O cannot be interrupted (it runs
    /// to its end inside `run_network_tasks`), so this only affects requests that have not begun. Returns how many were aborted.
    pub fn abort_fetches(&mut self) -> R<E, usize> {
        self.run_network_tasks(0)?;
        let result = self.abort_fetches_inner();
        if let Err(e) = result { self.dom.fetch.st.borrow_mut().halted = Some(e); }
        result
    }

    fn abort_fetches_inner(&mut self) -> R<E, usize> {
        let dom = self.dom.clone();
        let tasks: Vec<Pending<E>> = {
            let mut st = dom.fetch.st.borrow_mut();
            let mut t: Vec<Pending<E>> = st.queue.drain(..).collect();
            t.append(&mut st.detached);
            st.queued_bytes = 0;
            t
        };
        let n = tasks.len();
        self.it.host_scope_o(|it| {
            for t in tasks {
                if let Some((x, seq)) = t.xhr {
                    dom.xhr_abort_queued(it, x, seq)?;
                    continue;
                }
                let e = dom.dom_err(it, "AbortError", "The operation was aborted.");
                let v = thrown_value(e)?;
                it.host_reject_promise(it.persistent_value(&t.root), v)?;
            }
            it.host_checkpoint().map(|_| ())
        })?;
        Ok(n)
    }

    /// Notes about requests that were blocked or failed (origin only, never a path, query, header or body; a network error adds its cause: kind and error text). Clears them.
    pub fn take_fetch_diagnostics(&mut self) -> Vec<String> {
        self.dom.fetch.st.borrow_mut().diag.drain(..).collect()
    }

    pub fn fetch_stats(&self) -> FetchStats {
        let st = self.dom.fetch.st.borrow();
        FetchStats { pending: st.queue.len(), objects: st.objs.len(), readers: st.readers, retained_bytes: st.retained, queued_bytes: st.queued_bytes, started: st.started, dropped_diagnostics: st.dropped_diag }
    }
}

// ---------------------------------------------------------------------------------------------- install

use Pr::*;

const fn ms<E: Eng>(on: Pr, name: &'static str, len: u32, h: HS<E>) -> Row<E> {
    Row::method(1 << on as u32, name, len, h)
}

const fn gs<E: Eng>(on: Pr, name: &'static str, h: HS<E>) -> Row<E> {
    Row::get(1 << on as u32, name, h, None)
}

table!(defs = [
    ms(Headers, "append", 2, headers_append),
    ms(Headers, "delete", 1, headers_delete),
    ms(Headers, "get", 1, headers_get),
    ms(Headers, "getSetCookie", 0, headers_get_set_cookie),
    ms(Headers, "has", 1, headers_has),
    ms(Headers, "set", 2, headers_set),
    ms(Headers, "forEach", 1, headers_for_each),
    ms(Headers, "entries", 0, headers_entries),
    ms(Headers, "keys", 0, headers_keys),
    ms(Headers, "values", 0, headers_values),
    ms(HeadersIter, "next", 0, headers_iter_next),
    gs(Request, "method", req_method),
    gs(Request, "url", req_url),
    gs(Request, "headers", req_headers),
    gs(Request, "redirect", req_redirect),
    gs(Request, "credentials", req_credentials),
    gs(Request, "mode", req_mode),
    gs(Request, "integrity", req_integrity),
    gs(Request, "bodyUsed", req_body_used),
    gs(Request, "body", gate_request_body),
    gs(Request, "signal", req_signal),
    ms(Request, "clone", 0, req_clone),
    ms(Request, "text", 0, body_text),
    ms(Request, "json", 0, body_json),
    ms(Request, "arrayBuffer", 0, body_array_buffer),
    ms(Request, "blob", 0, body_blob),
    ms(Request, "formData", 0, body_form_data),
    gs(Response, "status", resp_status),
    gs(Response, "ok", resp_ok),
    gs(Response, "statusText", resp_status_text),
    gs(Response, "url", resp_url),
    gs(Response, "redirected", resp_redirected),
    gs(Response, "type", resp_type),
    gs(Response, "headers", resp_headers),
    gs(Response, "bodyUsed", resp_body_used),
    gs(Response, "body", resp_body),
    ms(Response, "clone", 0, resp_clone),
    ms(Response, "text", 0, body_text),
    ms(Response, "json", 0, body_json),
    ms(Response, "arrayBuffer", 0, body_array_buffer),
    ms(Response, "blob", 0, body_blob),
    ms(Response, "formData", 0, body_form_data),
    gs(Stream, "locked", streams::locked),
    ms(Stream, "getReader", 0, streams::get_reader),
    ms(Stream, "cancel", 1, streams::cancel),
    ms(Stream, "tee", 0, streams::tee),
    ms(Stream, "pipeTo", 1, streams::pipe_to),
    ms(Stream, "pipeThrough", 1, streams::pipe_through),
    ms(Reader, "read", 0, streams::read),
    ms(Reader, "cancel", 1, streams::reader_cancel),
    ms(Reader, "releaseLock", 0, streams::release),
    gs(Reader, "closed", streams::reader_closed),
]);

/// Define the globals `fetch`, `Headers`, `Request`, `Response`, `ReadableStream`, `ReadableStreamDefaultReader`.
pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    let g = s.global();
    // The iterator prototype inherits from %IteratorPrototype%, so `iterator[Symbol.iterator]() === iterator`.
    let ip = s.intrinsic(Intrinsic::IteratorPrototype);
    let ip = obj_id::<E>(s, ip).expect("an object");
    let protos: [E::Obj; 6] = [d.plain_s(s)?, d.plain_s(s)?, d.plain_s(s)?, d.plain_s(s)?, d.plain_s(s)?, d.obj_s(s, ip)?];
    let _ = d.fetch.protos.set(protos);
    let mut fixed = protos.to_vec();
    let targets = protos.map(|o| d.obj_local(s, o));
    d.install_rows(s, &targets, &defs::T::<E>::V)?;
    // `Headers.prototype[Symbol.iterator]` is the same function object as `entries`.
    let entries = s.get_str(targets[Headers as usize], "entries")?;
    let sym = s.intrinsic(Intrinsic::SymbolIterator);
    s.define(targets[Headers as usize], sym, entries, Attrs::METHOD)?;
    // `Headers`, `Request` and `Response` read `new.target`, so a class may extend them.
    let ifaces: [(&str, Pr, HS<E>, HostFn); 5] = [
        ("Headers", Headers, headers_ctor, HostFn::CtorNewTarget),
        ("Request", Request, request_ctor, HostFn::CtorNewTarget),
        ("Response", Response, response_ctor, HostFn::CtorNewTarget),
        ("ReadableStream", Stream, streams::ctor, HostFn::Ctor),
        ("ReadableStreamDefaultReader", Reader, crate::browser::illegal_constructor, HostFn::Method),
    ];
    for (name, p, h, kind) in ifaces {
        let len = if matches!(name, "Headers" | "Response" | "ReadableStream") { 0 } else { 1 };
        let f = d.add_fn_s(s, h, name, len, kind)?;
        fixed.push(d.link_s(s, f, protos[p as usize], name)?);
        if name == "Response" {
            let jf = d.def_method_l(s, f, "json", 1, response_json, false)?;
            fixed.push(obj_id::<E>(s, jf).expect("a function"));
        }
    }
    let f = d.add_fn_s(s, fetch, "fetch", 1, HostFn::Method)?;
    s.define_str(g, "fetch", f, Attrs::METHOD)?;
    fixed.push(obj_id::<E>(s, f).expect("a function"));
    streams::install(d, s, protos[Stream as usize], protos[Reader as usize], &mut fixed)?;
    let mut held = Vec::with_capacity(fixed.len());
    for o in fixed {
        let l = d.obj_local(s, o);
        held.push(s.persist(l));
    }
    *d.fetch.fixed.borrow_mut() = held;
    // The intrinsic JSON.parse and JSON.stringify, so a script that replaces them does not change what `json()` and `Response.json()` run.
    let json = s.get_str(g, "JSON")?;
    if is_object::<E>(s, json) {
        let parse = s.get_str(json, "parse")?;
        if s.is_callable(parse) {
            let _ = d.fetch.json_parse.set(s.persist(parse));
        }
        let stringify = s.get_str(json, "stringify")?;
        if s.is_callable(stringify) {
            let _ = d.fetch.json_stringify.set(s.persist(stringify));
        }
    }
    Ok(())
}
