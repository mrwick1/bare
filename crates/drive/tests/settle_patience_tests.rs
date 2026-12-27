//! `snap::settle` gives patience to what it waits for, not to a call. A `fetch` that never gets a reply holds the first read for 2 s and
//! no later read once it is 5 s old; a new request gets its own 2 s. A loop of short timers holds the first read for 300 ms and no later read, until an
//! action or a new timer changes the page. A reply that comes later still shows in the next read.

mod common;

use bare::eng_new::Peek;
use bare::page::Page;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

static OPEN: [AtomicBool; 12] = [const { AtomicBool::new(false) }; 12];

/// `/gate/N` holds its reply until a test sets `OPEN[N]`.
fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    if let Some(n) = target.strip_prefix("/gate/").and_then(|n| n.parse::<usize>().ok()) {
        let t = Instant::now();
        while !OPEN[n].load(SeqCst) && t.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(2));
        }
        return (200, "text/plain", b"late".to_vec());
    }
    // A loop of `ms` that changes the page (`dom`) or not. `CHAIN` builds five children, 15 ms apart.
    const CHAIN: &str = "function chain(i){var d=document.createElement('i');document.getElementById('c').appendChild(d);if(i<5)setTimeout(function(){chain(i+1)},15)}";
    let body: &str = match target {
        "/hang" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>fetch('/gate/0')</script>",
        "/hang2" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>fetch('/gate/7')</script>",
        "/late" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>fetch('/gate/4').then(function(){document.getElementById('o').textContent='done'})</script>",
        // A request that a click starts fills a list when its reply comes, while an old request hangs.
        "/click" => "<!DOCTYPE html><title>t</title><p id=o>x</p><button onclick=\"fetch('/gate/3').then(function(){document.getElementById('o').textContent='list'})\">go</button><script>fetch('/gate/6')</script>",
        "/slow" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>fetch('/gate/5').then(function(){document.getElementById('o').textContent='done'})</script>",
        "/replychain" => return (200, "text/html", format!("<!DOCTYPE html><title>t</title><div id=c></div><script>{CHAIN}fetch('/gate/8').then(function(){{chain(1)}})</script>").into_bytes()),
        "/t4" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>setInterval(function(){},4)</script>",
        "/t4dom" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>var n=0;setInterval(function(){document.getElementById('o').textContent=++n},4)</script>",
        "/t10" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>function f(){setTimeout(f,10)};f()</script>",
        "/t10dom" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>var n=0;function f(){document.getElementById('o').textContent=++n;setTimeout(f,10)};f()</script>",
        "/t19" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>function f(){setTimeout(f,19)};f()</script>",
        "/t19dom" => "<!DOCTYPE html><title>t</title><p id=o>x</p><script>var n=0;function f(){document.getElementById('o').textContent=++n;setTimeout(f,19)};f()</script>",
        "/chain" => "<!DOCTYPE html><title>t</title><div id=c></div><script>function chain(i){var d=document.createElement('i');document.getElementById('c').appendChild(d);if(i<5)setTimeout(function(){chain(i+1)},15)}chain(1)</script>",
        // A loop, and a button that builds the page in five steps of 15 ms.
        "/loopchain" => return (200, "text/html", format!("<!DOCTYPE html><title>t</title><div id=c></div><button onclick=\"chain(1)\">go</button><script>{CHAIN}function f(){{setTimeout(f,10)}};f()</script>").into_bytes()),
        _ => "<!DOCTYPE html><title>t</title><p id=o>x</p>",
    };
    (200, "text/html", body.as_bytes().to_vec())
}

/// Run `f` on a page of `path` and the origin, on a thread with a big stack.
fn with_page(path: &'static str, f: impl FnOnce(&mut Page, &str) + Send + 'static) {
    let origin = common::serve_route(route);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut p = Page::open(&format!("{origin}{path}"), (800, 600)).unwrap();
            let _ = p.wait_load(Duration::from_secs(5));
            f(&mut p, &origin);
        })
        .unwrap()
        .join()
        .unwrap();
}

fn time(p: &mut Page) -> Duration {
    let t = Instant::now();
    bare_drive::snap::settle(p);
    t.elapsed()
}

/// The first settle waits its 2 s. Then let the open request get older than 5 s.
fn stuck(p: &mut Page) -> Duration {
    let first = time(p);
    std::thread::sleep(Duration::from_millis(3100));
    first
}

fn script(p: &mut Page, js: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(js).unwrap();
    b.it.display(v)
}

fn text(p: &mut Page) -> String {
    script(p, "document.getElementById('o').textContent")
}

fn click(p: &mut Page) {
    let h = p.query_all("button").unwrap()[0];
    p.click(h).unwrap();
}

/// Open `gate` after `ms`, on another thread.
fn release(gate: usize, ms: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        OPEN[gate].store(true, SeqCst);
    });
}

const QUICK: Duration = Duration::from_millis(150);
const FULL: Duration = Duration::from_millis(1900);
const CAP: Duration = Duration::from_millis(250);

#[test]
fn a_request_with_no_reply_holds_the_first_read_and_no_later_read() {
    with_page("/hang", |p, _| {
        let first = stuck(p);
        assert!(first >= FULL && first < Duration::from_millis(2600), "first {first:?}");
        for _ in 0..3 {
            let t = time(p);
            assert!(t < QUICK, "a later read took {t:?}");
        }
        // A new request gets its full wait, once.
        script(p, "fetch('/gate/2'); 1");
        let fresh = stuck(p);
        assert!(fresh >= FULL && fresh < Duration::from_millis(2600), "new request {fresh:?}");
        let t = time(p);
        assert!(t < QUICK, "after it {t:?}");
    });
}

#[test]
fn a_request_that_a_click_starts_shows_its_list_while_an_old_request_hangs() {
    with_page("/click", |p, _| {
        assert!(stuck(p) >= FULL);
        click(p);
        release(3, 600);
        let t = time(p);
        assert!(t >= Duration::from_millis(500) && t < Duration::from_millis(1500), "settle after the click took {t:?}");
        assert_eq!(text(p), "list");
    });
}

#[test]
fn a_reply_that_comes_after_the_wait_shows_in_the_next_read() {
    with_page("/late", |p, _| {
        assert!(stuck(p) >= FULL);
        assert_eq!(text(p), "x");
        OPEN[4].store(true, SeqCst);
        // The reply is on its way when the read starts: a request that had its wait does not hold the read for it. It runs in a tick.
        std::thread::sleep(Duration::from_millis(100));
        let t = time(p);
        assert!(t < Duration::from_millis(1000), "the late reply took {t:?}");
        assert_eq!(text(p), "done");
    });
}

#[test]
fn a_new_document_gets_the_full_wait_again() {
    with_page("/hang", |p, origin| {
        assert!(stuck(p) >= FULL);
        assert!(time(p) < QUICK);
        // A reload: the same request again, on a new document.
        p.navigate(None).unwrap();
        let _ = p.wait_load(Duration::from_secs(5));
        let t = time(p);
        assert!(t >= FULL, "the reload took {t:?}");
        // Another address.
        p.navigate(Some(&format!("{origin}/hang2"))).unwrap();
        let _ = p.wait_load(Duration::from_secs(5));
        let t = time(p);
        assert!(t >= FULL, "the new address took {t:?}");
    });
}

fn loop_is_waited_for_once(path: &'static str) {
    with_page(path, move |p, _| {
        let first = time(p);
        assert!(first >= CAP && first < Duration::from_millis(900), "{path}: first {first:?}");
        for _ in 0..3 {
            let t = time(p);
            assert!(t < QUICK, "{path}: a later read took {t:?}");
        }
    });
}

#[test]
fn a_loop_of_4_ms_holds_one_read() {
    loop_is_waited_for_once("/t4");
}

#[test]
fn a_loop_of_4_ms_that_changes_the_page_holds_one_read() {
    loop_is_waited_for_once("/t4dom");
}

#[test]
fn a_loop_of_10_ms_holds_one_read() {
    loop_is_waited_for_once("/t10");
}

#[test]
fn a_loop_of_10_ms_that_changes_the_page_holds_one_read() {
    loop_is_waited_for_once("/t10dom");
}

#[test]
fn a_loop_of_19_ms_holds_no_later_read() {
    for path in ["/t19", "/t19dom"] {
        with_page(path, move |p, _| {
            time(p);
            for _ in 0..3 {
                let t = time(p);
                assert!(t < QUICK, "{path}: a later read took {t:?}");
            }
        });
    }
}

#[test]
fn a_chain_of_short_timers_builds_the_page_before_the_read() {
    with_page("/chain", |p, _| {
        time(p);
        assert_eq!(script(p, "document.getElementById('c').children.length"), "5");
    });
}

#[test]
fn a_chain_that_a_click_starts_is_seen_after_a_loop_held_a_read() {
    with_page("/loopchain", |p, _| {
        assert!(time(p) >= CAP);
        assert!(time(p) < QUICK);
        click(p);
        time(p);
        assert_eq!(script(p, "document.getElementById('c').children.length"), "5");
    });
}

#[test]
fn an_action_gives_the_loop_a_new_wait() {
    with_page("/t10", |p, _| {
        assert!(time(p) >= CAP);
        assert!(time(p) < QUICK);
        script(p, "document.body.appendChild(document.createElement('button')); 1");
        click(p);
        let t = time(p);
        assert!(t >= CAP, "after the action {t:?}");
        assert!(time(p) < QUICK);
    });
}

#[test]
fn a_new_document_gives_the_loop_a_new_wait() {
    with_page("/t10", |p, origin| {
        assert!(time(p) >= CAP);
        assert!(time(p) < QUICK);
        p.navigate(Some(&format!("{origin}/t10dom"))).unwrap();
        let _ = p.wait_load(Duration::from_secs(5));
        let t = time(p);
        assert!(t >= CAP, "the new document took {t:?}");
    });
}

#[test]
fn a_slow_reply_still_shows_in_the_second_read() {
    // The reply comes after about 3 s. The first read gives up after 2 s; the second one waits for it.
    with_page("/slow", |p, _| {
        assert!(time(p) >= FULL);
        assert_eq!(text(p), "x");
        release(5, 800);
        let t = time(p);
        assert!(t >= Duration::from_millis(600) && t < Duration::from_millis(1700), "the second read took {t:?}");
        assert_eq!(text(p), "done");
    });
}

#[test]
fn a_chain_after_a_late_reply_keeps_its_own_wait() {
    // The reply comes after 700 ms and starts a chain of short timers. The 300 ms bound of the call is over then, but the chain had no
    // wait yet, so the next read waits for it.
    with_page("/replychain", |p, _| {
        release(8, 700);
        time(p);
        time(p);
        assert_eq!(script(p, "document.getElementById('c').children.length"), "5");
    });
}
