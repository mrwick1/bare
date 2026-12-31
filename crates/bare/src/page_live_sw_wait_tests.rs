//! A service worker that waits for the network does not hold the page (`page_live_worker_wait_tests.rs` has the same for the other workers).

use crate::page_live_worker_wait_tests::page;

/// The page starts the service worker `/w.js`, and sends it `1` and `2`.
const PAGE: &str = "navigator.serviceWorker.onmessage = hear; navigator.serviceWorker.register('/w.js');
    navigator.serviceWorker.ready.then(r => { r.active.postMessage(1); r.active.postMessage(2) })";

#[test]
fn a_slow_fetch_of_a_service_worker_does_not_hold_the_page_or_the_worker() {
    let worker = "onmessage = e => { if (e.data == 1) e.waitUntil(fetch('/slow.js').then(r => r.text()).then(t => e.source.postMessage(t))); else e.source.postMessage('re ' + e.data) }";
    let log = page(PAGE, "text", worker, "log.includes('text')");
    assert!(log.ends_with("tick,text") && log.find("re 2") < log.find("tick"), "{log}");
}

#[test]
fn a_slow_fetch_in_the_install_event_does_not_hold_the_page() {
    let worker = "oninstall = e => e.waitUntil(fetch('/slow.js').then(r => r.text()).then(t => self.got = t)); onmessage = e => e.source.postMessage(self.got + e.data)";
    let log = page(PAGE, "text", worker, "log.includes('text2')");
    assert!(log.starts_with("go,tick,text1"), "{log}");
}

#[test]
fn a_page_does_not_spin_while_its_service_worker_waits() {
    let turns = crate::page_live_worker_wait_tests::turns_of_a_wait("<!DOCTYPE html><script>navigator.serviceWorker.register('/sw.js')</script>");
    assert!(turns < 20, "{turns} turns");
}
