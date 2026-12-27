//! `DOMParser` with an XML type: a news feed. The expected values are those of Chrome 159.
use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const FEED: &str = r#"<?xml version="1.0" encoding="utf-8"?><feed xmlns="http://www.w3.org/2005/Atom" xmlns:m="urn:m"><title>Blog</title><entry><title>A &amp; B</title><link href="/a"/><m:thumb>t</m:thumb></entry><entry><title>C</title><pubDate>d</pubDate></entry></feed>"#;

fn js(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<!doctype html><p>x</p>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let src = format!("try {{ var d = new DOMParser().parseFromString(`{FEED}`, 'application/xml'); String({src}) }} catch (e) {{ e.name + ': ' + e.message }}");
    let v = b.run_script(&src).expect(&src);
    b.it.display(v)
}

#[test]
fn a_feed_has_its_own_tree() {
    assert_eq!(js("d.documentElement.nodeName + ' ' + d.documentElement.namespaceURI"), "feed http://www.w3.org/2005/Atom");
    assert_eq!(js("[...d.querySelectorAll(':root > entry')].map(e => e.querySelector(':scope > title').textContent)"), "A & B,C");
    assert_eq!(js("d.querySelector('link').getAttribute('href') + d.getElementsByTagName('pubDate').length + d.getElementsByTagName('m:thumb').length"), "/a11");
    assert_eq!(js("d.getElementsByTagNameNS('urn:m', 'thumb')[0].prefix + d.getElementsByTagNameNS('*', 'title').length + d.getElementsByTagNameNS('urn:m', '*').length"), "m31");
}

#[test]
fn an_error_and_no_namespace() {
    assert_eq!(js("new DOMParser().parseFromString('<a><b></a>', 'text/xml').querySelector('parsererror') !== null"), "true");
    assert_eq!(js("new DOMParser().parseFromString('<a/>', 'text/xml').documentElement.namespaceURI"), "null");
    assert_eq!(js("d.querySelector('parsererror')"), "null");
}
