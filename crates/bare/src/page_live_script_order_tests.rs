//! The order of the scripts that a script adds: each runs when its download is in, except those with `async = false`, which keep their
//! order. The slow file answers only when a fast script has run and asked for `/go`, so the tests do not depend on the speed of the machine.
//! The same pages gave the same order in Chrome.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

const PRE: &str = "<!DOCTYPE html><title>t</title><script>var log = []; onload = () => log.push('load');
function add(src, set) { var s = document.createElement('script'); s.src = src; s.onerror = () => log.push('error'); if (set) set(s); document.head.appendChild(s) }</script>";

/// Load `PRE` and the script `code`, wait until `/slow.js` has run, and give `log`. With `free` the slow file waits for nothing but 200 ms.
fn order(code: &str, free: bool) -> String {
    let html = format!("{PRE}<script>{code}</script>");
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (go, twice) = (AtomicBool::new(free), AtomicUsize::new(0));
            let server = serve(move |path| match path {
                "/slow.js" => {
                    let end = Instant::now() + Duration::from_secs(8);
                    std::thread::sleep(Duration::from_millis(200));
                    while !go.load(SeqCst) && Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Reply::js("log.push('slow'); window.done = 1")
                }
                "/a.js" => Reply::js("log.push('a')"),
                "/go.js" => Reply::js("log.push('go'); fetch('/go')"),
                "/chain.js" => Reply::js("log.push('chain'); add('/go.js')"),
                "/twice.js" => Reply::js(format!("log.push('twice{}')", twice.fetch_add(1, SeqCst))),
                "/go" => {
                    go.store(true, SeqCst);
                    Reply::js("")
                }
                "/" => Reply::new(200, Some("text/html"), html.as_str()),
                _ => Reply::new(404, Some("text/plain"), "no"),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let mut js = |src: &str| p.browser().map(|b| b.run_script(src).map(|v| b.it.display(v)).unwrap_or_default()).unwrap_or_default();
                if js("String(window.done == 1 && log.includes('load'))") == "true" || Instant::now() > end {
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

#[test]
fn a_slow_script_does_not_hold_the_next_one() {
    assert_eq!(order("add('/slow.js'); add('/go.js')", false), "go,slow,load");
}

#[test]
fn a_script_that_a_fast_script_adds_runs_before_the_slow_one() {
    assert_eq!(order("add('/slow.js'); add('/chain.js')", false), "chain,go,slow,load");
}

#[test]
fn a_slow_script_after_load_does_not_hold_the_next_one() {
    assert_eq!(order("addEventListener('load', () => setTimeout(() => { add('/slow.js'); add('/go.js') }))", false), "load,go,slow");
}

#[test]
fn scripts_with_async_false_keep_their_order() {
    assert_eq!(order("var f = s => s.async = false; add('/slow.js', f); add('/a.js', f)", true), "slow,a,load");
}

#[test]
fn async_false_holds_only_its_own_kind() {
    assert_eq!(order("add('/slow.js', s => s.async = false); add('/go.js'); add('/a.js', s => s.async = false)", false), "go,slow,a,load");
    assert_eq!(order("add('/slow.js', s => s.async = false); add('/go.js', s => { s.async = false; s.async = true })", false), "go,slow,load");
}

#[test]
fn a_failed_script_and_a_blob_do_not_wait() {
    assert_eq!(order("add('/slow.js'); add('/none.js', s => s.onerror = () => { log.push('error'); add('/go.js') })", false), "error,go,slow,load");
    assert_eq!(order("add('/slow.js'); add(URL.createObjectURL(new Blob(['log.push(\"blob\"); add(\"/go.js\")'])))", false), "blob,go,slow,load");
}

#[test]
fn two_scripts_with_one_url_both_run() {
    let log = order("add('/slow.js'); add('/twice.js'); add('/twice.js'); addEventListener('load', () => 0); add('/go.js')", false);
    assert_eq!((log.matches("twice").count(), log.matches("slow").count()), (2, 1), "{log}");
}

#[test]
fn an_added_module_loads_once_and_does_not_wait() {
    let log = order("add('/slow.js', s => s.type = 'module'); add('/twice.js', s => { s.type = 'module'; s.onload = () => add('/go.js') })", false);
    // `twice0`: the server gave the first number, so the file was asked for once.
    assert_eq!(log, "twice0,go,slow,load");
}
