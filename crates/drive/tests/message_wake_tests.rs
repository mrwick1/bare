//! A chain of `postMessage` hops between a page and a frame or a Worker runs to its end with no timer and no new call, as in Chrome.
//! Each test runs the loop of a window or of the MCP worker (`Page::tick`, then a sleep until the time that the tick gave or until a wake)
//! on a loopback page that starts the chain on its own. `n` is the number of hops that the page has seen.
//! A chain that stops in the middle leaves the loop asleep until the limit of the test, so a stall shows as a count below the goal.

use bare::eng_new::Peek;
use bare::page::Page;
use bare_drive::run::{Options, Redactor, Session};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The page of each chain: the kind is the path. `n` is the goal (below 0: no end). `cut`: the hop at which the page removes its frame
/// (a chain with a Worker only: ends the Worker). A frame answers with `parent.postMessage`, a Worker with `postMessage`.
const PAGE: &str = r#"<!doctype html><title>t</title><p id=o>idle</p><script>
var q = new URLSearchParams(location.search), n = 0, kind = location.pathname.slice(1), N = +(q.get('n') || 10), cut = +q.get('cut'), f, w;
function next(to) {
  if (cut && cut == n) { if (f) f.remove(); else w.terminate(); return }
  if (N < 0 || n < N) to(); else document.getElementById('o').textContent = 'done ' + n;
}
var toFrame = () => f.contentWindow.postMessage('x', '*'), toWorker = () => w.postMessage('x');
if (kind != 'worker') { f = document.createElement('iframe'); f.src = '/echo'; f.width = 100; f.height = 40; document.body.append(f) }
if (kind != 'frame') w = new Worker('/w.js');
if (kind == 'frame') { onmessage = () => { n++; next(toFrame) }; f.onload = toFrame }
if (kind == 'worker') { w.onmessage = () => { n++; next(toWorker) }; toWorker() }
if (kind == 'both') { onmessage = () => { n++; next(toWorker) }; w.onmessage = () => { n++; next(toFrame) }; f.onload = toFrame }
</script>"#;

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or("/").to_string();
                let (kind, body) = match path.split('?').next().unwrap_or("/") {
                    "/echo" => ("text/html", "<!doctype html><script>onmessage = e => parent.postMessage(e.data, '*')</script>"),
                    "/w.js" => ("text/javascript", "onmessage = e => postMessage(e.data)"),
                    _ => ("text/html", PAGE),
                };
                let r = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                let _ = s.write_all(r.as_bytes());
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// The wake hooks are one list for the process, and a tick count must not see the wakes of another test: the tests run one at a time.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

/// CPU time of the whole process in seconds (`/proc/self/stat`, 100 ticks a second).
fn cpu() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let f: Vec<&str> = stat[stat.rfind(')').unwrap() + 2..].split(' ').collect();
    (f[11].parse::<f64>().unwrap() + f[12].parse::<f64>().unwrap()) / 100.0
}

fn count(p: &mut Page) -> i64 {
    let b = p.browser().unwrap();
    let v = b.run_script("n").unwrap();
    b.it.display(v).parse().unwrap_or(-1)
}

/// Open `path` and set a wake, as the MCP worker does.
fn open(origin: &str, path: &str) -> (Page, mpsc::Receiver<()>) {
    let mut p = Page::open(&format!("{origin}{path}"), (800, 600)).unwrap();
    p.wait_load(Duration::from_secs(10)).unwrap();
    p.quiet = true;
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    p.wake_on_done(move || { let _ = tx.lock().unwrap().send(()); });
    (p, rx)
}

/// The loop of the window: tick, then sleep until the time that the tick gave or until a wake. Ends when `n` reaches `goal`, or after
/// `limit`. Gives the ticks made.
fn run_loop(p: &mut Page, rx: &mpsc::Receiver<()>, limit: Duration, goal: i64) -> u32 {
    let end = Instant::now() + limit;
    let mut ticks = 0;
    while Instant::now() < end {
        let (_, next) = p.tick();
        ticks += 1;
        if count(p) >= goal {
            break;
        }
        let wait = next.map_or(end, |n| n.min(end)).saturating_duration_since(Instant::now());
        let _ = rx.recv_timeout(wait);
    }
    ticks
}

/// The chain `path` with `goal` hops ends with no timer and no call. `again`: runs, each of which must end.
fn chain_ends(path: &'static str, goal: i64, again: u32) {
    let origin = serve();
    big(move || {
        for run in 0..again {
            let (mut p, rx) = open(&origin, &format!("{path}?n={goal}"));
            let t = Instant::now();
            run_loop(&mut p, &rx, Duration::from_secs(4), goal);
            let n = count(&mut p);
            assert_eq!(n, goal, "{path}: the chain stopped at {n} of {goal} hops after {:?} (run {run})", t.elapsed());
        }
    });
}

#[test]
fn a_chain_through_a_frame_runs_to_its_end() {
    chain_ends("/frame", 400, 10);
}

#[test]
fn a_chain_through_a_worker_runs_to_its_end() {
    chain_ends("/worker", 1000, 10);
}

#[test]
fn a_chain_through_a_frame_and_a_worker_runs_to_its_end() {
    chain_ends("/both", 400, 10);
}

/// Two sides that send to each other for ever: `open` ends at its limit, a call answers at once, and the page is not starved.
#[test]
fn an_endless_ping_pong_does_not_hold_open_or_a_call() {
    let origin = serve();
    for path in ["/frame?n=-1", "/worker?n=-1"] {
        let origin = origin.clone();
        big(move || {
            let o = Options { size: (800, 600), timeout: Duration::from_secs(3), out: None, window: false, progress: false };
            // No wake hook: the session polls every 4 ms, as the standalone driver does.
            let mut s = Session::new(&o);
            let mut red = Redactor::default();
            let t = Instant::now();
            let open = parse(&format!("open {origin}{path}"), &HashMap::new()).unwrap();
            s.step(&open[0], &o, &mut red);
            let opened = t.elapsed();
            assert!(opened < Duration::from_secs(8), "{path}: open took {opened:?}");
            let t = Instant::now();
            let v = s.eval("n + 1".into()).unwrap();
            assert!(t.elapsed() < Duration::from_millis(500), "{path}: a call took {:?}", t.elapsed());
            assert!(v.parse::<i64>().is_ok(), "{path}: {v}");
        });
    }
}

/// An `eval` that waits on a promise drives a chain of 1,000 hops through a Worker to its end. It stalled at a few hundred hops.
#[test]
fn an_eval_that_waits_on_a_worker_chain_gets_its_end() {
    let origin = serve();
    big(move || {
        let o = Options { size: (800, 600), timeout: Duration::from_secs(3), out: None, window: false, progress: false };
        for run in 0..5 {
            let mut s = Session::new(&o);
            let mut red = Redactor::default();
            let open = parse(&format!("open {origin}/none"), &HashMap::new()).unwrap();
            assert!(s.step(&open[0], &o, &mut red), "open failed");
            let js = "const w = new Worker('/w.js'); let c = 0; await new Promise(r => { w.onmessage = () => { if (++c == 1000) r(); else w.postMessage('x') }; w.postMessage('x') }); return c";
            let r = s.eval(js.into());
            assert_eq!(r.as_deref(), Ok("1000"), "run {run}");
        }
    });
}

/// A frame that leaves the document, or a Worker that ends, in the middle of a chain: the chain stops, and the loop goes to sleep.
#[test]
fn a_frame_removed_in_the_middle_of_a_chain_leaves_the_page_asleep() {
    removed_in_the_middle("/frame");
}

#[test]
fn a_worker_ended_in_the_middle_of_a_chain_leaves_the_page_asleep() {
    removed_in_the_middle("/worker");
}

fn removed_in_the_middle(path: &'static str) {
    let origin = serve();
    big(move || {
        let (mut p, rx) = open(&origin, &format!("{path}?n=1000&cut=50"));
        run_loop(&mut p, &rx, Duration::from_secs(3), 1000);
        assert_eq!(count(&mut p), 50, "{path}: the chain must end where the page cut it");
        // Asleep: a few ticks and almost no CPU in a second.
        let c0 = cpu();
        let ticks = run_loop(&mut p, &rx, Duration::from_secs(1), 1000);
        assert!(ticks < 10, "{path}: {ticks} ticks in 1 s after the cut");
        assert!(cpu() - c0 < 0.05, "{path}: {:.3} s CPU in 1 s after the cut", cpu() - c0);
        assert!(p.stopped().is_none(), "{path}: the page stopped: {:?}", p.stopped());
    });
}

/// A page with a frame and a Worker that send nothing sleeps.
#[test]
fn an_idle_page_with_a_frame_and_a_worker_sleeps() {
    let origin = serve();
    big(move || {
        let (mut p, rx) = open(&origin, "/idle");
        run_loop(&mut p, &rx, Duration::from_millis(500), i64::MAX);
        let (c0, t0) = (cpu(), Instant::now());
        let ticks = run_loop(&mut p, &rx, Duration::from_secs(2), i64::MAX);
        let (used, wall) = (cpu() - c0, t0.elapsed().as_secs_f64());
        eprintln!("idle with a frame and a Worker: {ticks} ticks, {used:.3} s CPU in {wall:.1} s");
        assert!(ticks < 10, "{ticks} ticks in 2 s");
        assert!(used / wall < 0.01, "{used:.3} s CPU in {wall:.1} s");
    });
}
