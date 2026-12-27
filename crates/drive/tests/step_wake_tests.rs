//! A step that waits on a page ends when a job of the page ends, not after the 1 s look that `Page::tick` asks for while the caller has a wake
//! (`Session::wake_on_done`: the MCP worker sets one). Each test sets a wake that does nothing, as the worker does for a step it runs itself.
//! One loopback server gives a page for each kind of reply (`/?k=KIND&ms=DELAY`): the click starts the job, the reply sets `#o` to `loaded`.

use bare_drive::run::{Options, Redactor, Session, set_cancel};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const PAGE: &str = r#"<!doctype html><title>t</title><button id=b>go</button><p id=o>-</p><script>
const q = new URLSearchParams(location.search), k = q.get('k'), ms = q.get('ms') || 0, o = document.getElementById('o');
const done = () => { o.textContent = 'loaded' }, fail = () => { o.textContent = 'failed' };
document.getElementById('b').onclick = () => {
  o.textContent = '-';
  if (k == 'fetch') fetch('/echo?ms=' + ms).then(r => r.text()).then(done, fail);
  if (k == 'xhr') { const x = new XMLHttpRequest(); x.open('GET', '/echo?ms=' + ms); x.onload = done; x.onerror = fail; x.send() }
  if (k == 'img') { const i = new Image(); i.onload = done; i.onerror = fail; i.src = '/pic.png?ms=' + ms }
  if (k == 'script') { const s = document.createElement('script'); s.src = '/late.js?ms=' + ms; s.onerror = fail; document.body.appendChild(s) }
  if (k == 'sse') { const e = new EventSource('/sse?ms=' + ms); e.onmessage = done }
  if (k == 'flood') { const e = new EventSource('/flood?ms=' + ms); e.onmessage = m => { o.textContent = m.data == 'end' ? 'loaded' : m.data } }
  if (k == 'ws') { const w = new WebSocket('/ws?ms=' + ms); w.onmessage = done }
  if (k == 'cut') fetch('/cut?ms=' + ms).then(r => r.text()).then(done, fail);
  if (k == 'stream') fetch('/echo?ms=' + ms).then(async r => { const d = r.body.getReader(); while (!(await d.read()).done); done() }, fail);
  if (k == 'rand') fetch('/echo?ms=' + Math.floor(Math.random() * 6)).then(done, fail);
  if (k == 'nav') location.href = '/nav?ms=' + ms;
  if (k == 'iframe') { const f = document.createElement('iframe'); f.onload = done; f.src = '/frame?ms=' + ms; document.body.appendChild(f) }
  if (k == 'sheet') { const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/s.css?ms=' + ms; l.onload = done; l.onerror = fail; document.head.appendChild(l) }
  if (k == 'worker') { const w = new Worker('/w.js?ms=' + ms); w.onmessage = done }
  if (k == 'idb') indexedDB.open('db' + Math.random()).onsuccess = done;
  if (k == 'font') new FontFace('X', 'url(/f.woff2?ms=' + ms + ')').load().then(done, done);
  if (k == 'timer') setTimeout(done, Number(ms));
};
</script>"#;

/// A 1 x 1 PNG.
const PNG: &[u8] = &[0x89, 0x50, 0x4e, 0x47, 0xd, 0xa, 0x1a, 0xa, 0x0, 0x0, 0x0, 0xd, 0x49, 0x48, 0x44, 0x52, 0x0, 0x0, 0x0, 0x1, 0x0, 0x0, 0x0, 0x1, 0x8, 0x6, 0x0, 0x0, 0x0, 0x1f, 0x15, 0xc4, 0x89, 0x0, 0x0, 0x0, 0xd, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x0, 0x5, 0x0, 0x1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x0, 0x0, 0x0, 0x0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82];

fn b64(input: &[u8]) -> String {
    const D: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in input.chunks(3) {
        let n = ((c[0] as u32) << 16) | ((*c.get(1).unwrap_or(&0) as u32) << 8) | *c.get(2).unwrap_or(&0) as u32;
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(if i <= c.len() { D[((n >> shift) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn reply(s: &mut TcpStream, kind: &str, body: &[u8]) {
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\r\n", body.len());
    let _ = s.write_all(body);
}

fn connection(mut s: TcpStream) {
    let (mut seen, mut b) = (Vec::new(), [0u8; 1]);
    while !seen.ends_with(b"\r\n\r\n") {
        if s.read_exact(&mut b).is_err() {
            return;
        }
        seen.push(b[0]);
    }
    let head = String::from_utf8_lossy(&seen).to_string();
    let target = head.split_whitespace().nth(1).unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let ms: u64 = query.split('&').find_map(|p| p.strip_prefix("ms=")).and_then(|v| v.parse().ok()).unwrap_or(0);
    let wait = || std::thread::sleep(Duration::from_millis(ms));
    match path {
        "/echo" => {
            wait();
            reply(&mut s, "text/plain", b"ok");
        }
        "/pic.png" => {
            wait();
            reply(&mut s, "image/png", PNG);
        }
        "/nav" => {
            wait();
            reply(&mut s, "text/html", b"<!doctype html><title>n</title><p id=o>loaded</p>");
        }
        "/frame" => {
            wait();
            reply(&mut s, "text/html", b"<!doctype html><p>f</p>");
        }
        "/s.css" => {
            wait();
            reply(&mut s, "text/css", b"p { color: red }");
        }
        "/w.js" => {
            wait();
            reply(&mut s, "text/javascript", b"postMessage(1)");
        }
        "/f.woff2" => {
            wait();
            reply(&mut s, "font/woff2", b"not a font");
        }
        "/late.js" => {
            wait();
            reply(&mut s, "text/javascript", b"document.getElementById('o').textContent = 'loaded'");
        }
        // The head and half of the body, then the connection ends.
        "/cut" => {
            wait();
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 100\r\n\r\nhalf");
        }
        "/sse" => {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n\r\n");
            wait();
            let _ = s.write_all(b"data: late\n\n");
            let _ = s.read(&mut [0u8; 64]);
        }
        // A message each millisecond for `ms`, then the last one.
        "/flood" => {
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n\r\n");
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(ms) {
                if s.write_all(b"data: m\n\n").is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = s.write_all(b"data: end\n\n");
            let _ = s.read(&mut [0u8; 64]);
        }
        "/ws" => {
            let Some(key) = head.lines().find_map(|l| l.strip_prefix("Sec-WebSocket-Key: ")) else { return };
            let accept = b64(&bare_tls::sha1::sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
            let _ = write!(s, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
            wait();
            let _ = s.write_all(&[0x81, 4, b'l', b'a', b't', b'e']);
            let _ = s.read(&mut [0u8; 64]);
        }
        _ => reply(&mut s, "text/html", PAGE.as_bytes()),
    }
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            std::thread::spawn(move || connection(s));
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// The tests run one at a time: the wake hooks are one list for the process, and a timing must not see the load of another test.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn opt(timeout: Duration) -> Options {
    Options { size: (800, 600), timeout, out: None, window: false, progress: false }
}

/// A session with a wake that does nothing (as the MCP worker has), opened on `url`.
fn session(url: &str, o: &Options) -> (Session, Redactor) {
    let mut s = Session::new(o);
    s.wake_on_done(|| {});
    let mut red = Redactor::default();
    let open = parse(&format!("open {url}"), &HashMap::new()).unwrap();
    assert!(s.step(&open[0], o, &mut red), "open failed");
    (s, red)
}

/// Run the lines as steps. Gives the time of the steps and whether they all passed.
fn steps(s: &mut Session, red: &mut Redactor, o: &Options, lines: &str) -> (Duration, bool) {
    let t = Instant::now();
    let ok = parse(lines, &HashMap::new()).unwrap().iter().all(|st| s.step(st, o, red));
    (t.elapsed(), ok)
}

const GO: &str = "click css=#b\nexpect css=#o text~loaded";

/// The click starts a job that ends after `ms`; the step must end soon after that, not 1 s later.
fn kind_ends_at_reply(kind: &'static str, ms: u64) {
    let origin = serve();
    big(move || {
        let o = opt(Duration::from_secs(10));
        let (mut s, mut red) = session(&format!("{origin}/?k={kind}&ms={ms}"), &o);
        // A navigation leaves the page that has the button: one run.
        for run in 0..if kind == "nav" { 1 } else { 3 } {
            let (t, ok) = steps(&mut s, &mut red, &o, GO);
            assert!(ok, "{kind} {ms} ms: the step failed (run {run})");
            assert!(t < Duration::from_millis(ms + 250), "{kind} {ms} ms: the step took {t:?} (run {run})");
        }
    });
}

#[test]
fn a_fetch_that_answers_at_once_ends_the_step_at_once() {
    kind_ends_at_reply("fetch", 0);
}

#[test]
fn a_fetch_reply_ends_the_step_at_the_reply() {
    kind_ends_at_reply("fetch", 300);
}

#[test]
fn a_slow_fetch_reply_ends_the_step_at_the_reply() {
    kind_ends_at_reply("fetch", 1500);
}

#[test]
fn a_streamed_fetch_body_ends_the_step_at_the_end() {
    kind_ends_at_reply("stream", 300);
}

#[test]
fn an_xhr_reply_ends_the_step_at_the_reply() {
    kind_ends_at_reply("xhr", 300);
}

#[test]
fn an_image_ends_the_step_at_the_reply() {
    kind_ends_at_reply("img", 300);
}

#[test]
fn a_script_ends_the_step_at_the_reply() {
    kind_ends_at_reply("script", 300);
}

#[test]
fn an_event_stream_message_ends_the_step_at_the_message() {
    kind_ends_at_reply("sse", 300);
}

#[test]
fn a_socket_message_ends_the_step_at_the_message() {
    kind_ends_at_reply("ws", 300);
}

#[test]
fn a_navigation_ends_the_step_at_the_document() {
    kind_ends_at_reply("nav", 300);
}

#[test]
fn an_iframe_ends_the_step_at_its_load() {
    kind_ends_at_reply("iframe", 300);
}

#[test]
fn a_style_sheet_ends_the_step_at_its_load() {
    kind_ends_at_reply("sheet", 300);
}

#[test]
fn a_worker_message_ends_the_step_at_the_message() {
    kind_ends_at_reply("worker", 300);
}

#[test]
fn an_indexeddb_request_ends_the_step_at_once() {
    kind_ends_at_reply("idb", 0);
}

#[test]
fn a_font_ends_the_step_at_its_reply() {
    kind_ends_at_reply("font", 300);
}

#[test]
fn a_timer_ends_the_step_at_the_timer() {
    kind_ends_at_reply("timer", 50);
}

/// Messages that come all the time must not hide the last one, and must not stop the step from trying.
#[test]
fn a_flood_of_messages_ends_the_step_at_the_last_one() {
    kind_ends_at_reply("flood", 500);
}

#[test]
fn a_dropped_connection_shows_at_once() {
    let origin = serve();
    big(move || {
        let o = opt(Duration::from_secs(10));
        let (mut s, mut red) = session(&format!("{origin}/?k=cut&ms=200"), &o);
        let (t, ok) = steps(&mut s, &mut red, &o, "click css=#b\nexpect css=#o text~failed");
        assert!(ok, "the page did not show the failure");
        assert!(t < Duration::from_millis(450), "the failure showed after {t:?} (the connection ends at 200 ms)");
    });
}

/// A reply that comes between the tick and the wait must not be lost: 200 quick fetches with a random delay of 0 to 5 ms.
#[test]
fn a_reply_between_the_tick_and_the_wait_is_not_lost() {
    let origin = serve();
    big(move || {
        let o = opt(Duration::from_secs(10));
        let (mut s, mut red) = session(&format!("{origin}/?k=rand"), &o);
        let mut worst = Duration::ZERO;
        for i in 0..200 {
            let (t, ok) = steps(&mut s, &mut red, &o, GO);
            assert!(ok, "step {i} failed");
            worst = worst.max(t);
        }
        assert!(worst < Duration::from_millis(400), "the slowest of 200 steps took {worst:?}");
    });
}

#[test]
fn a_step_that_cannot_pass_ends_at_its_limit() {
    let origin = serve();
    big(move || {
        let o = opt(Duration::from_millis(500));
        let (mut s, mut red) = session(&format!("{origin}/?k=fetch&ms=3000"), &o);
        let (t, ok) = steps(&mut s, &mut red, &o, GO);
        assert!(!ok, "the step passed before the reply");
        assert!(t >= Duration::from_millis(450) && t < Duration::from_millis(900), "the step took {t:?} (limit 500 ms)");
    });
}

#[test]
fn a_cancel_ends_the_wait_at_once() {
    let origin = serve();
    big(move || {
        let o = opt(Duration::from_secs(10));
        let (mut s, mut red) = session(&format!("{origin}/?k=fetch&ms=3000"), &o);
        let token = Arc::new(AtomicBool::new(false));
        set_cancel(Some(token.clone()));
        let t2 = token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            t2.store(true, Ordering::Relaxed);
        });
        let (t, ok) = steps(&mut s, &mut red, &o, GO);
        set_cancel(None);
        assert!(!ok, "a cancelled step passed");
        assert!(t < Duration::from_millis(600), "the cancel ended the step after {t:?} (cancel at 150 ms)");
    });
}

/// With a token (as the MCP worker has) a reply still ends the wait at the reply.
#[test]
fn a_reply_ends_the_wait_of_a_step_that_has_a_token() {
    let origin = serve();
    big(move || {
        let o = opt(Duration::from_secs(10));
        let (mut s, mut red) = session(&format!("{origin}/?k=fetch&ms=300"), &o);
        set_cancel(Some(Arc::new(AtomicBool::new(false))));
        let (t, ok) = steps(&mut s, &mut red, &o, GO);
        set_cancel(None);
        assert!(ok);
        assert!(t < Duration::from_millis(550), "the step took {t:?}");
    });
}
