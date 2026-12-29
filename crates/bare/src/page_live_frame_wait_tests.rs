//! A frame that waits for the network does not hold the page: the scripts and the timers of the page and of the other frames go on, as in
//! a browser. The slow file of a frame answers only when the page has asked for `/go` from a timer, so a frame that holds the page makes
//! the test run into the limit of the server, and the order of `log` tells.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// A page with `body`, whose frames load `/frame` and have `frame` as their text. The page logs `go` from a timer that starts when a frame
/// has asked for its slow file, and `tick` before it lets the server answer: what comes before `tick` did not wait for the slow file. Gives
/// `log` when `until` is true, and the number of requests for the slow file.
fn page(body: &str, frame: &str, until: &str) -> (String, usize) {
    let html = format!("<!DOCTYPE html><title>t</title><script>var log = []; onload = () => log.push('load'); onmessage = e => log.push(e.data);
        (function poll() {{ fetch('/asked').then(r => r.text()).then(t => {{ if (t == 'yes') {{ log.push('go'); setTimeout(() => {{ log.push('tick'); fetch('/go') }}, 30) }} else setTimeout(poll, 5) }}) }})()</script>{body}");
    let (frame, until) = (format!("<!DOCTYPE html><script>var tell = t => parent.postMessage(t, '*')</script>{frame}"), format!("String(!!({until}))"));
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (go, asked) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
            let server = serve(move |path| match path.split('?').next().unwrap() {
                p @ ("/slow.js" | "/slow.css") => {
                    asked.store(true, SeqCst);
                    let end = Instant::now() + Duration::from_secs(6);
                    while !go.load(SeqCst) && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    if p == "/slow.css" { Reply::css("p { width: 77px }") } else { Reply::js("globalThis.slow = 1; tell('slow')") }
                }
                "/asked" => Reply::js(if asked.load(SeqCst) { "yes" } else { "no" }),
                "/go" => {
                    go.store(true, SeqCst);
                    Reply::js("")
                }
                "/" => Reply::new(200, Some("text/html"), html.as_str()),
                "/mid" => Reply::new(200, Some("text/html"), "<iframe src=/frame></iframe>"),
                "/quick" => Reply::new(200, Some("text/html"), "<script>parent.postMessage('quick', '*')</script>"),
                "/frame" => Reply::new(200, Some("text/html"), frame.as_str()),
                _ => Reply::new(404, Some("text/plain"), "no"),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let mut js = |src: &str| p.browser().map(|b| b.run_script(src).map(|v| b.it.display(v)).unwrap_or_default()).unwrap_or_default();
                if js(&until) == "true" || Instant::now() > end {
                    return (js("String(log)"), server.hits("/slow.js") + server.hits("/slow.css"));
                }
                let (_, next) = p.tick();
                p.nap(next, Duration::from_millis(5), Duration::from_millis(20));
            }
        })
        .unwrap()
        .join()
        .unwrap()
}

const FRAME: &str = "<iframe src=/frame></iframe>";

/// The page goes on (`go`, `tick`) while its frame waits, and its `load` waits for the frame.
fn holds_load_only(frame: &str, last: &str) {
    let (log, slow) = page(FRAME, frame, &format!("log.includes('load') && log.includes('{last}')"));
    assert_eq!(slow, 1);
    assert!(log.starts_with("go,tick,") && log.matches("load").count() == 1, "{frame}: {log}");
}

#[test]
fn a_slow_script_of_a_frame_does_not_hold_the_page() {
    // The script after the slow one waits for it.
    holds_load_only("<script src=/slow.js></script><script>tell('after' + slow)</script>", "after1");
}

#[test]
fn a_slow_deferred_script_and_a_module_of_a_frame_do_not_hold_the_page() {
    holds_load_only("<script defer src=/slow.js></script>", "slow");
    holds_load_only("<script type=module src=/slow.js></script>", "slow");
}

#[test]
fn a_slow_sheet_of_a_frame_does_not_hold_the_page() {
    // The script of the frame waits for the sheet and reads its rules.
    holds_load_only("<link rel=stylesheet href=/slow.css><p id=p>x</p><script>tell('width ' + getComputedStyle(p).width)</script>", "width 77px");
}

#[test]
fn a_slow_fetch_of_a_frame_holds_nothing() {
    let (log, slow) = page(FRAME, "<script>fetch('/slow.js').then(r => r.text()).then(t => tell('text'))</script>", "log.includes('text')");
    assert_eq!(slow, 1);
    assert!(log.ends_with("tick,text") && log.contains("load"), "{log}");
}

#[test]
fn a_slow_frame_does_not_hold_the_other_frames() {
    let (log, slow) = page("<iframe src=/frame></iframe><iframe src=/quick></iframe>", "<script src=/slow.js></script>", "log.includes('load')");
    assert_eq!(slow, 1);
    assert!(log.find("quick") < log.find("tick") && log.find("tick") < log.find("load"), "{log}");
}

#[test]
fn a_frame_in_a_frame_does_not_hold_the_page() {
    // The message of the inner frame goes to the frame in the middle.
    let (log, slow) = page("<iframe src=/mid></iframe>", "<script src=/slow.js></script>", "log.includes('load')");
    assert_eq!((log.as_str(), slow), ("go,tick,load", 1));
}

#[test]
fn a_frame_that_goes_while_it_waits_ends() {
    let body = "<iframe id=f src=/frame></iframe><script>var t = setInterval(() => { if (log.includes('go')) { clearInterval(t); document.getElementById('f').remove(); setTimeout(() => log.push('end'), 60) } })</script>";
    let (log, _) = page(body, "<script src=/slow.js></script>", "log.includes('end') && log.includes('load')");
    assert!(log.starts_with("go") && !log.contains("slow"), "{log}");
}

/// How many turns a page takes in 300 ms while the file `/slow.js` of its frame is on its way.
fn turns_of_a_wait(frame: &'static str) -> usize {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let server = serve(move |path| match path {
                "/slow.js" => {
                    std::thread::sleep(Duration::from_millis(1500));
                    Reply::js("")
                }
                "/" => Reply::new(200, Some("text/html"), "<!DOCTYPE html><iframe src=/frame></iframe>"),
                _ => Reply::new(200, Some("text/html"), frame),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let mut run = |until: &dyn Fn() -> bool| {
                let mut turns = 0;
                while !until() {
                    let (now, next) = p.tick();
                    turns += usize::from(now);
                    p.nap(next, Duration::ZERO, Duration::from_millis(20));
                }
                turns
            };
            let end = Instant::now() + Duration::from_secs(10);
            run(&|| server.hits("/slow.js") > 0 || Instant::now() > end);
            let end = Instant::now() + Duration::from_millis(300);
            let turns = run(&|| Instant::now() > end);
            assert_eq!(server.hits("/slow.js"), 1);
            turns
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_page_does_not_spin_while_its_frame_waits() {
    for frame in ["<script async src=/slow.js></script>", "<script src=/slow.js></script>", "<script defer src=/slow.js></script>", "<link rel=stylesheet href=/slow.js><script>1</script>", "<script>var s = document.createElement('script'); s.src = '/slow.js'; document.head.append(s)</script>"] {
        let turns = turns_of_a_wait(frame);
        assert!(turns < 20, "{frame}: {turns} turns");
    }
}
