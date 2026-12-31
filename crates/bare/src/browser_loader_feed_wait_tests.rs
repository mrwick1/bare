//! A live page that waits for a sheet takes many turns. Those turns must not read every sheet again, and the turn after the download must supply it.

use crate::browser::*;
use crate::browser_fetch::{FetchConfig, FetchLimits};
use crate::browser_loader::*;
use crate::browser_loader_tests::{big, quick};
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::resources::test_server::{Reply, Server, serve};
use bare_html::tree;
use bare_net::http::Client;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const ADD: &str = "function add(u) { var l = document.createElement('link'); l.rel = 'stylesheet'; l.href = u; document.head.appendChild(l) }";

/// A loaded live page. `/slow*` is answered when the flag is set.
fn start() -> (Server, Browser, Arc<AtomicBool>) {
    let open = Arc::new(AtomicBool::new(false));
    let gate = open.clone();
    let srv = serve(move |path| {
        let end = Instant::now() + Duration::from_secs(20);
        while path.starts_with("/slow") && !gate.load(Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        Reply::new(200, Some("text/css"), "p { color: red }")
    });
    let html = "<link rel=stylesheet href=/a.css><p>x</p>";
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    b.configure_fetch(FetchConfig { base_url: Some(srv.url("/page.html")), client: Client::new(), limits: FetchLimits::default() }).unwrap();
    b.run_page(PageConfig { url: srv.url("/page.html"), client: Client::new(), limits: quick(), fetch: None });
    b.dom.fetch.live.set(true);
    b.run_script(ADD).unwrap();
    (srv, b, open)
}

fn turn(b: &mut Browser) -> CssStats {
    b.resume_page(Client::new(), quick(), &[]).css
}

/// Turns until `n` sheets are supplied.
fn until(b: &mut Browser, n: usize) {
    let end = Instant::now() + Duration::from_secs(20);
    while turn(b).loaded < n {
        assert!(Instant::now() < end, "the sheet did not come in");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn turns_that_wait_for_a_sheet_start_no_pass() {
    big(|| {
        let (_srv, mut b, open) = start();
        b.run_script("add('/slow.css')").unwrap();
        turn(&mut b);
        let before = turn(&mut b).feeds;
        for _ in 0..30 {
            turn(&mut b);
        }
        let after = turn(&mut b).feeds;
        assert_eq!(after, before);
        open.store(true, Ordering::SeqCst);
        until(&mut b, 2);
    });
}

#[test]
fn a_sheet_that_comes_in_during_the_wait_is_supplied() {
    big(|| {
        let (_srv, mut b, open) = start();
        b.run_script("add('/slow.css')").unwrap();
        turn(&mut b);
        turn(&mut b);
        b.run_script("add('/b.css')").unwrap();
        until(&mut b, 2);
        // The other one is still on its way.
        b.run_script("add('/slow2.css'); add('/c.css')").unwrap();
        until(&mut b, 3);
        open.store(true, Ordering::SeqCst);
        until(&mut b, 5);
    });
}

#[test]
fn a_page_that_drops_the_link_waits_no_more() {
    big(|| {
        let (_srv, mut b, open) = start();
        b.run_script("add('/slow.css')").unwrap();
        turn(&mut b);
        turn(&mut b);
        b.run_script("document.head.removeChild(document.head.lastElementChild); add('/b.css')").unwrap();
        until(&mut b, 2);
        assert!(turn(&mut b).loaded == 2);
        open.store(true, Ordering::SeqCst);
    });
}
