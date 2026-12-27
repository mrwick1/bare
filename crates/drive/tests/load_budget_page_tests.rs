//! `Page::wait_load_call`: the wait for the `load` of a document is counted from the time the document came in. Short limits, so that a
//! test does not wait 10 s. `/stuck?n=N` is a page with a frame that `/gate/N` holds until a test opens `OPEN[N]`.

mod common;

use bare::page::Page;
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
        let page = format!("<!DOCTYPE html><title>t</title><p id=o>x</p><iframe src=/gate/{n} width=100 height=40></iframe>");
        return (200, "text/html", page.into_bytes());
    }
    (200, "text/html", b"<!DOCTYPE html><title>t</title><p id=o>x</p>".to_vec())
}

fn big(n: usize, f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap_or_else(|e| std::panic::resume_unwind(e));
    OPEN[n].store(true, SeqCst);
}

fn time(p: &mut Page, limit: Duration) -> (Duration, Result<(), String>) {
    let t = Instant::now();
    let r = p.wait_load_call(limit);
    (t.elapsed(), r)
}

const LIMIT: Duration = Duration::from_millis(800);

#[test]
fn a_document_gets_its_limit_in_all_and_not_for_each_call() {
    let origin = common::serve_route(route);
    big(5, move || {
        let mut p = Page::open(&format!("{origin}/stuck?n=5"), (800, 600)).unwrap();
        let (first, r) = time(&mut p, LIMIT);
        assert!(r.is_err() && first >= LIMIT - Duration::from_millis(100), "the first call took {first:?}: {r:?}");
        for call in 2..5 {
            let (t, r) = time(&mut p, LIMIT);
            assert!(r.is_err() && t < Duration::from_millis(250), "call {call} took {t:?}: {r:?}");
        }
    });
}

#[test]
fn the_age_of_the_document_is_the_time_that_calls_did_not_wait() {
    let origin = common::serve_route(route);
    big(6, move || {
        let mut p = Page::open(&format!("{origin}/stuck?n=6"), (800, 600)).unwrap();
        // A live page takes its document in the first ticks: the age counts from there.
        let end = Instant::now() + Duration::from_secs(5);
        while p.loading() && Instant::now() < end {
            p.tick();
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(500));
        let (t, r) = time(&mut p, LIMIT);
        assert!(r.is_err() && t > Duration::from_millis(150) && t < Duration::from_millis(500), "the call took {t:?}: {r:?}");
    });
}

#[test]
fn a_frame_that_ends_inside_the_limit_ends_the_wait() {
    let origin = common::serve_route(route);
    big(7, move || {
        let mut p = Page::open(&format!("{origin}/stuck?n=7"), (800, 600)).unwrap();
        let gate = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            OPEN[7].store(true, SeqCst);
        });
        let (t, r) = time(&mut p, Duration::from_secs(5));
        gate.join().unwrap();
        assert!(r.is_ok() && t < Duration::from_millis(2500), "the call took {t:?}: {r:?}");
    });
}

#[test]
fn a_new_document_gets_its_own_wait() {
    let origin = common::serve_route(route);
    big(4, move || {
        let mut p = Page::open(&format!("{origin}/stuck?n=3"), (800, 600)).unwrap();
        let (_, r) = time(&mut p, LIMIT);
        assert!(r.is_err());
        let (t, _) = time(&mut p, LIMIT);
        assert!(t < Duration::from_millis(250), "the old document waited again: {t:?}");
        let g = p.generation();
        p.browser().unwrap().script(&format!("location.href='/stuck?n=4'")).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while p.generation() == g && Instant::now() < end {
            p.tick();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(p.generation() != g, "the next document did not come");
        let (t, r) = time(&mut p, LIMIT);
        assert!(r.is_err() && t >= LIMIT - Duration::from_millis(150), "the new document did not get its wait: {t:?}: {r:?}");
        OPEN[3].store(true, SeqCst);
    });
}
