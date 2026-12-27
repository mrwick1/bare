//! The `<img>` elements that a script adds with no `src` setter: each one asks the page for its picture once.

use crate::browser::*;
use crate::browser_loader::{PageConfig, PageLimits};
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

/// How many pictures the page is asked for after `src`.
fn asked(src: &str) -> usize {
    let page = "<!doctype html><body><div id=h></div><template id=t><img src=t.png></template></body>";
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    b.run_page(PageConfig { url: "http://example.test/".into(), client: bare_net::http::Client::new(), limits: PageLimits::default(), fetch: None });
    b.img_requests();
    b.run_script(&format!("var h = document.getElementById('h'), t = document.getElementById('t'), d; {src}")).expect(src);
    b.img_requests().len()
}

#[test]
fn added_pictures_are_asked_for() {
    assert_eq!(asked("h.innerHTML = '<p><img src=a.png><img srcset=\"b.png 2x\"><img alt=x></p>'"), 2);
    assert_eq!(asked("h.insertAdjacentHTML('beforeend', '<picture><source srcset=a.png><img></picture>')"), 1);
    assert_eq!(asked("d = document.createElement('div'); d.innerHTML = '<img src=a.png>'"), 1, "also outside the tree");
    assert_eq!(asked("h.append(t.content.cloneNode(true))"), 1);
    assert_eq!(asked("h.innerHTML = '<img src=a.png>'; h.append(h.firstChild); document.body.append(h.firstChild)"), 1, "a move does not ask again");
}

#[test]
fn an_inert_tree_loads_nothing() {
    assert_eq!(asked("t.innerHTML = '<img src=a.png>'"), 0);
    assert_eq!(asked("d = new DOMParser().parseFromString('<img src=a.png>', 'text/html'); d.body.innerHTML = '<img src=b.png>'"), 0);
    assert_eq!(asked("d = new DOMParser().parseFromString('<img src=a.png>', 'text/html'); h.append(d.body.firstChild)"), 1);
}
