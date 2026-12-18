//! A parsed script that is slow to download holds the parser, `DOMContentLoaded` and `load`, but not the event loop: the timers,
//! the promise jobs and the promises of an agent run while it is on its way, as in a browser.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::time::{Duration, Instant};

const PAGE: &str = "<!DOCTYPE html><title>t</title><div id=r>empty</div><script>setTimeout(() => { r.textContent = 'timer' }, 20)</script><script defer src=/slow.js></script>";

/// The value of `src` as text; empty while the document is not in.
fn js(p: &mut Page, src: &str) -> String {
    let Some(b) = p.browser() else { return String::new() };
    let v = b.run_script(src).unwrap();
    b.it.display(v)
}

/// Tick the page until `src` gives `want`, for at most `limit`.
fn tick_until(p: &mut Page, src: &str, want: &str, limit: Duration) -> String {
    let end = Instant::now() + limit;
    loop {
        let got = js(p, src);
        if got == want || Instant::now() >= end {
            return got;
        }
        let (_, next) = p.tick();
        p.nap(next, Duration::from_millis(5), Duration::from_millis(20));
    }
}

#[test]
fn a_slow_deferred_script_does_not_stop_the_timers_and_the_promises() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let server = serve(|path| match path {
                "/slow.js" => {
                    std::thread::sleep(Duration::from_secs(3));
                    Reply::js("window.slow = document.readyState")
                }
                _ => Reply::new(200, Some("text/html"), PAGE),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            assert_eq!(tick_until(&mut p, "r.textContent", "timer", Duration::from_secs(2)), "timer", "the timer ran while the script was on its way");
            assert_eq!(js(&mut p, "typeof slow"), "undefined", "the deferred script is still on its way");
            assert_eq!(js(&mut p, "document.readyState"), "interactive", "DOMContentLoaded waits for the deferred script");
            js(&mut p, "Promise.resolve().then(() => { window.m = 1 })");
            assert_eq!(tick_until(&mut p, "window.m", "1", Duration::from_secs(1)), "1", "a promise job ran while the script was on its way");
            assert_eq!(js(&mut p, "typeof slow"), "undefined", "the deferred script is still on its way");
            p.wait_load(Duration::from_secs(10)).unwrap();
            assert_eq!(js(&mut p, "slow"), "interactive", "the deferred script ran before DOMContentLoaded");
        })
        .unwrap()
        .join()
        .unwrap();
}
