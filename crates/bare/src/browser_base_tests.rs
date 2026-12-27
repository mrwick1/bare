//! `<base href>`: each URL of the page is joined to it.

use crate::browser::*;
use crate::browser_loader::{PageConfig, PageLimits};
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(html: &str) -> Browser {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let client = bare_net::http::Client::new();
    b.run_page(PageConfig { url: "http://example.test/p/page".into(), client: client.fork(), limits: PageLimits::default(), fetch: Some((client, Default::default())) });
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).expect(src);
    b.it.display(v)
}

const ALL: &str = "var s = document.createElement('script'); s.src = 'q'; [document.baseURI, new Request('q').url, document.querySelector('a').href, s.src].join(' ')";

#[test]
fn a_base_moves_all_urls() {
    let mut b = page("<base href='http://other.test/b/c'><a href=q></a>");
    // The pictures and the fonts of the page.
    assert_eq!(b.resolve_url("i/a.png").unwrap(), "http://other.test/b/i/a.png");
    assert_eq!(js(&mut b, ALL), "http://other.test/b/c http://other.test/b/q http://other.test/b/q http://other.test/b/q");
    assert_eq!(js(&mut b, "document.URL"), "http://example.test/p/page");
}

#[test]
fn the_base_follows_scripts() {
    let mut b = page("<a href=q></a>");
    let at = |dir: &str| format!("http://example.test/{dir}q");
    assert_eq!(js(&mut b, ALL), format!("http://example.test/p/page {0} {0} {0}", at("p/")));
    assert_eq!(js(&mut b, &format!("history.pushState(null, '', '/n/m'); {ALL}")), format!("http://example.test/n/m {0} {0} {0}", at("n/")));
    assert_eq!(js(&mut b, &format!("var e = document.createElement('base'); e.href = 'sub/'; document.head.append(e); {ALL}")), format!("http://example.test/n/sub/ {0} {0} {0}", at("n/sub/")));
    assert_eq!(js(&mut b, "history.pushState(null, '', 'k'); location.href"), "http://example.test/n/sub/k");
    assert_eq!(js(&mut b, "e.remove(); document.baseURI"), "http://example.test/n/sub/k");
}

#[test]
fn a_bad_base_changes_nothing() {
    let mut b = page("<base target=_top><base href='data:text/plain,x'><base href='/z/'><a href=q></a>");
    assert_eq!(js(&mut b, "document.baseURI"), "http://example.test/p/page");
}
