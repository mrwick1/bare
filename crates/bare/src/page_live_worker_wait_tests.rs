//! A worker that waits for the network does not hold the page: the scripts and the timers of the page and of the other workers go on, as in
//! a browser. The slow file answers only when the page has asked for `/go` from a timer, so a worker that holds the page makes the test run into
//! the limit of the server, and the order of `log` tells.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// A page that runs `script`. Its files: `/slow.js` answers with `slow` after `/go`, `/w.js` is `worker`. The page logs `go` when the server has the
/// request for the slow file, and `tick` before it lets the server answer. Gives `log` when `until` is true.
pub(crate) fn page(script: &str, slow: &'static str, worker: &'static str, until: &str) -> String {
    let html = format!("<!DOCTYPE html><title>t</title><script>var log = [], hear = e => log.push(e.data);
        (function poll() {{ fetch('/asked').then(r => r.text()).then(t => {{ if (t == 'yes') {{ log.push('go'); setTimeout(() => {{ log.push('tick'); fetch('/go') }}, 30) }} else setTimeout(poll, 5) }}) }})()</script><script>{script}</script>");
    let until = format!("String(!!({until}))");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (go, asked) = (Arc::new(AtomicBool::new(false)), AtomicBool::new(false));
            let server = serve(move |path| match path {
                "/slow.js" => {
                    asked.store(true, SeqCst);
                    let end = Instant::now() + Duration::from_secs(6);
                    while !go.load(SeqCst) && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    if slow.is_empty() { Reply::new(404, Some("text/plain"), "no") } else { Reply::js(slow) }
                }
                "/asked" => Reply::js(if asked.load(SeqCst) { "yes" } else { "no" }),
                "/go" => {
                    go.store(true, SeqCst);
                    Reply::js("")
                }
                "/w.js" => Reply::js(worker),
                "/" => Reply::new(200, Some("text/html"), html.as_str()),
                _ => Reply::new(404, Some("text/plain"), "no"),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let mut js = |src: &str| p.browser().map(|b| b.run_script(src).map(|v| b.it.display(v)).unwrap_or_default()).unwrap_or_default();
                if js(&until) == "true" || Instant::now() > end {
                    return js("String(log)");
                }
                let (_, next) = p.tick();
                p.nap(next, Duration::from_millis(5), Duration::from_millis(20));
            }
        })
        .unwrap()
        .join()
        .unwrap()
}

/// Answers each message, and says at the start that it runs.
const ECHO: &str = "onmessage = e => postMessage('re ' + e.data); postMessage('up')";

#[test]
fn a_slow_worker_script_does_not_hold_the_page_and_gets_its_messages() {
    for kind in ["classic", "module"] {
        let script = format!("var w = new Worker('/slow.js', {{ type: '{kind}' }}); w.onmessage = hear; w.postMessage(1); w.postMessage(2)");
        assert_eq!(page(&script, ECHO, "", "log.includes('re 2')"), "go,tick,up,re 1,re 2", "{kind}");
    }
}

#[test]
fn a_port_for_a_slow_worker_works() {
    let script = "var w = new Worker('/slow.js'), c = new MessageChannel(); c.port1.onmessage = hear; c.port1.postMessage('a'); w.postMessage(0, [c.port2])";
    assert_eq!(page(script, "onmessage = e => { e.ports[0].onmessage = m => e.ports[0].postMessage('port ' + m.data) }", "", "log.length > 2"), "go,tick,port a");
}

#[test]
fn a_slow_fetch_of_a_worker_does_not_hold_the_page_or_the_worker() {
    let worker = "fetch('/slow.js').then(r => r.text()).then(t => postMessage(t)); onmessage = e => postMessage('re ' + e.data)";
    let log = page("var w = new Worker('/w.js'); w.onmessage = hear; w.postMessage(1)", "text", worker, "log.includes('text')");
    assert!(log.contains("re 1,") && log.ends_with("tick,text") && log.find("re 1") < log.find("tick"), "{log}");
}

#[test]
fn a_slow_worker_does_not_hold_the_other_workers() {
    let log = page("for (const u of ['/slow.js', '/w.js']) new Worker(u).onmessage = hear", "postMessage('slow')", "postMessage('quick')", "log.includes('slow')");
    assert!(log.find("quick") < log.find("tick") && log.ends_with("tick,slow"), "{log}");
}

#[test]
fn a_worker_script_that_does_not_load_gives_an_error() {
    let script = "var w = new Worker('/slow.js'); w.onerror = () => log.push('error'); w.onmessage = hear; w.postMessage(1)";
    assert_eq!(page(script, "", "", "log.includes('error')"), "go,tick,error");
}

#[test]
fn a_worker_that_is_ended_while_it_waits_stays_silent() {
    let script = "var w = new Worker('/slow.js'); w.onerror = w.onmessage = () => log.push('no'); w.postMessage(1);
        var t = setInterval(() => { if (log.includes('go')) { clearInterval(t); w.terminate(); setTimeout(() => log.push('end'), 100) } })";
    assert_eq!(page(script, ECHO, "", "log.includes('end')"), "go,tick,end");
}

/// How many turns do work in 300 ms while a worker waits for `/slow.js`.
pub(crate) fn turns_of_a_wait(script: &'static str) -> usize {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let server = serve(move |path| match path {
                "/slow.js" => {
                    std::thread::sleep(Duration::from_millis(1500));
                    Reply::js("")
                }
                "/w.js" => Reply::js("fetch('/slow.js')"),
                "/sw.js" => Reply::js("oninstall = e => e.waitUntil(fetch('/slow.js'))"),
                _ => Reply::new(200, Some("text/html"), script),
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
fn a_page_does_not_spin_while_its_worker_waits() {
    for script in ["<!DOCTYPE html><script>new Worker('/slow.js').postMessage(1)</script>", "<!DOCTYPE html><script>new Worker('/slow.js', { type: 'module' }).postMessage(1)</script>", "<!DOCTYPE html><script>new Worker('/w.js').postMessage(1)</script>"] {
        let turns = turns_of_a_wait(script);
        assert!(turns < 20, "{script}: {turns} turns");
    }
}
