//! A child page of a live page collects when its heap asks, as the live page does. It collected after each turn that ran a task: an
//! idle Gmail page has 11 frames with timers, and kept one core busy.

use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use std::time::{Duration, Instant};

/// The child counts the collections that it sees: a collection clears a `WeakRef` whose target nothing else holds.
const CHILD: &str = "<script>var n = 0, seen = 0, ref = new WeakRef({}); setInterval(function () {
    n++; if (ref.deref() === undefined) { seen++; ref = new WeakRef({}) }
    if (n === 100) parent.postMessage(seen, '*') }, 2)</script>";

#[test]
fn a_timer_of_a_frame_does_not_collect_each_time() {
    let got = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let server = serve(|path| match path {
                "/c" => Reply::new(200, Some("text/html"), CHILD),
                _ => Reply::new(200, Some("text/html"), "<!DOCTYPE html><title>t</title><script>got = ''; onmessage = function (e) { got = String(e.data) }</script><iframe src='/c'></iframe>"),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
            let _ = p.wait_load(Duration::from_secs(5));
            let end = Instant::now() + Duration::from_secs(20);
            let mut got = String::new();
            while got.is_empty() && Instant::now() < end {
                let (_, next) = p.tick();
                let b = p.browser().unwrap();
                let v = b.run_script("got").unwrap();
                got = b.it.display(v);
                let Some(next) = next else { break };
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            got
        })
        .unwrap()
        .join()
        .unwrap();
    let seen: u32 = got.parse().unwrap_or_else(|_| panic!("the frame did not report: {got:?}"));
    assert!(seen <= 5, "{seen} collections in 100 timer tasks of the frame");
}
