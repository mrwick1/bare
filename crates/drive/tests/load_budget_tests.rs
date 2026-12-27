//! A call that waits for the `load` of the page (`snap::settle`, `Session::eval`) waits for a document 10 s in all, counted from the time the
//! document came in. It did wait 10 s for each call: a frame that never answers holds `load` for good, so each call of an agent was slow.
//! `/stuck?n=N` is a page with a frame that `/gate/N` holds until a test opens `OPEN[N]`; its `load` handler sets `#o`.

mod common;

use bare::page::Page;
use bare_drive::run::{Options, Redactor, Session};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

static OPEN: [AtomicBool; 8] = [const { AtomicBool::new(false) }; 8];

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let n = target.split_once("n=").and_then(|(_, n)| n.parse::<usize>().ok()).unwrap_or(0);
    if let Some(n) = target.strip_prefix("/gate/").and_then(|n| n.parse::<usize>().ok()) {
        let t = Instant::now();
        while !OPEN[n].load(SeqCst) && t.elapsed() < Duration::from_secs(40) {
            std::thread::sleep(Duration::from_millis(2));
        }
        return (200, "text/html", b"<!DOCTYPE html><p>frame".to_vec());
    }
    if target.starts_with("/stuck") {
        let page = format!("<!DOCTYPE html><title>t</title><p id=o>x</p><button>b</button><iframe src=/gate/{n} width=100 height=40></iframe><script>window.onload=function(){{document.getElementById('o').textContent='loaded'}}</script>");
        return (200, "text/html", page.into_bytes());
    }
    (200, "text/html", b"<!DOCTYPE html><title>t</title><p id=o>x</p>".to_vec())
}

/// Run `f` on a thread with a big stack, and open the gate `n` after it, so that the server thread ends.
fn big(n: usize, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap_or_else(|e| std::panic::resume_unwind(e));
    OPEN[n].store(true, SeqCst);
}

fn opt() -> Options {
    Options { size: (800, 600), timeout: Duration::from_secs(10), out: None, window: false, progress: false }
}

fn session(url: &str) -> Session {
    let o = opt();
    let mut s = Session::new(&o);
    let open = parse(&format!("open {url}"), &HashMap::new()).unwrap();
    assert!(s.step(&open[0], &o, &mut Redactor::default()), "open failed");
    s
}

fn time<T>(f: impl FnOnce() -> T) -> (Duration, T) {
    let t = Instant::now();
    let r = f();
    (t.elapsed(), r)
}

#[test]
fn a_second_read_does_not_wait_again_for_a_frame_that_never_answers() {
    let origin = common::serve_route(route);
    big(1, move || {
        let mut p = Page::open(&format!("{origin}/stuck?n=1"), (800, 600)).unwrap();
        let (first, _) = time(|| bare_drive::snap::settle(&mut p));
        let (second, _) = time(|| bare_drive::snap::settle(&mut p));
        assert!(first > Duration::from_secs(5), "the first read ended at {first:?}: the frame must hold it");
        assert!(second < Duration::from_millis(1500), "the second read took {second:?}");
    });
}

#[test]
fn a_second_eval_does_not_wait_again_for_a_frame_that_never_answers() {
    let origin = common::serve_route(route);
    big(2, move || {
        let mut s = session(&format!("{origin}/stuck?n=2"));
        let (first, v) = time(|| s.eval("document.getElementById('o').textContent".into()));
        assert_eq!(v.unwrap(), "x", "the load did not run");
        let (second, v) = time(|| s.eval("document.getElementById('o').textContent".into()));
        assert_eq!(v.unwrap(), "x");
        assert!(first > Duration::from_secs(5), "the first eval ended at {first:?}: the frame must hold it");
        assert!(second < Duration::from_millis(1500), "the second eval took {second:?}");
    });
}

/// The late part changes the page: the frame ends at 600 ms, the `load` handler sets `#o`, and the call that came first must see it.
#[test]
fn an_eval_waits_for_a_frame_that_ends_in_time() {
    let origin = common::serve_route(route);
    big(3, move || {
        let mut s = session(&format!("{origin}/stuck?n=3"));
        let gate = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(600));
            OPEN[3].store(true, SeqCst);
        });
        let (t, v) = time(|| s.eval("document.getElementById('o').textContent".into()));
        gate.join().unwrap();
        assert_eq!(v.unwrap(), "loaded");
        assert!(t < Duration::from_secs(3), "the eval took {t:?}");
    });
}

#[test]
fn a_read_waits_for_a_frame_that_ends_in_time() {
    let origin = common::serve_route(route);
    big(4, move || {
        let mut p = Page::open(&format!("{origin}/stuck?n=4"), (800, 600)).unwrap();
        let gate = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(600));
            OPEN[4].store(true, SeqCst);
        });
        let (t, _) = time(|| bare_drive::snap::settle(&mut p));
        gate.join().unwrap();
        assert!(p.browser().unwrap().script_true("document.getElementById('o').textContent == 'loaded'").unwrap(), "the read came before the load");
        assert!(t < Duration::from_secs(3), "the read took {t:?}");
    });
}

/// A page with no frame ends the wait at once: the budget must not add a wait to a page that has loaded.
#[test]
fn a_loaded_page_does_not_wait() {
    let origin = common::serve_route(route);
    big(0, move || {
        let mut p = Page::open(&format!("{origin}/plain"), (800, 600)).unwrap();
        bare_drive::snap::settle(&mut p);
        let (t, _) = time(|| bare_drive::snap::settle(&mut p));
        assert!(t < Duration::from_millis(500), "a loaded page took {t:?}");
    });
}
