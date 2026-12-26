//! The style pass at the start of a turn (`Run::feed_turn`). A pass copies the text of every sheet, and a live page takes a turn for each
//! timer of itself and of its frames, so a turn that finds the document as the last pass left it must not start one.

use crate::browser::*;
use crate::browser_fetch::{FetchConfig, FetchLimits};
use crate::browser_loader::*;
use crate::browser_loader_tests::{big, quick};
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::resources::test_server::{Reply, Server, serve};
use bare_css::at_rules::{Prefs, set_prefs};
use bare_html::tree;
use bare_net::http::Client;

/// A loaded page with one sheet, and the passes so far.
fn loaded(html: &str) -> (Server, Browser, usize) {
    let srv = serve(|_| Reply::new(200, Some("text/css"), "p { color: red }"));
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.configure_fetch(FetchConfig { base_url: Some(srv.url("/page.html")), client: Client::new(), limits: FetchLimits::default() }).unwrap();
    let r = b.run_page(PageConfig { url: srv.url("/page.html"), client: Client::new(), limits: quick(), fetch: None });
    (srv, b, r.css.feeds)
}

fn turn(b: &mut Browser) -> CssStats {
    b.resume_page(Client::new(), quick(), &[]).css
}

#[test]
fn a_turn_that_finds_no_change_starts_no_style_pass() {
    big(|| {
        let (_srv, mut b, before) = loaded("<link rel=stylesheet href=/a.css><p>x</p>");
        for _ in 0..20 {
            turn(&mut b);
        }
        let after = turn(&mut b).feeds;
        assert!(after <= before + 1, "{before} passes after the load, {after} after 21 turns");
    });
}

#[test]
fn a_turn_after_a_change_still_loads_the_new_sheet() {
    big(|| {
        let (srv, mut b, _) = loaded("<link rel=stylesheet href=/a.css><p>x</p>");
        turn(&mut b);
        b.run_script("var l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/b.css'; document.head.appendChild(l)").unwrap();
        assert_eq!((turn(&mut b).loaded, srv.hits("/b.css")), (2, 1));
    });
}

#[test]
fn a_turn_after_a_change_of_the_media_features_loads_the_sheet_that_now_matches() {
    big(|| {
        let (srv, mut b, _) = loaded("<link rel=stylesheet href=/a.css><link rel=stylesheet href=/dark.css media='(prefers-color-scheme: dark)'><p>x</p>");
        turn(&mut b);
        assert_eq!(srv.hits("/dark.css"), 0);
        set_prefs(Prefs { dark: Some(true), ..Prefs::DEFAULT });
        turn(&mut b);
        set_prefs(Prefs::DEFAULT);
        assert_eq!(srv.hits("/dark.css"), 1);
    });
}
