//! Tests of the API gaps that stopped live sites (Amazon, Notion, AWS docs, Figma, Wikipedia) in the weekly live check.

use crate::browser::*;
use crate::eng_new::{NewFault as Error, Peek};
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(css: &str, body: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>{css}</style></head><body>{body}</body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

/// The content size, the padding offset and the border box width that a `ResizeObserver` reports for `#t`.
fn observed(css: &str, body: &str) -> String {
    let mut b = page(css, body);
    js(&mut b, "var out = 'none'; new ResizeObserver(function (es) { var e = es[0], r = e.contentRect; out = [r.width, r.height, r.x, r.y, e.borderBoxSize[0].inlineSize].join() }).observe(document.getElementById('t'))");
    b.advance_time(20.0, 100).unwrap();
    js(&mut b, "out")
}

#[test]
fn a_resize_observer_resolves_a_percent_and_a_calc_padding() {
    let body = "<div id=p><div id=t></div></div>";
    assert_eq!(observed("#p { width: 200px } #t { width: 100px; height: 40px; padding: 5% 10% }", body), "100,40,20,10,140");
    assert_eq!(observed("#p { width: 200px } #t { width: 100px; height: 40px; padding: 0 calc(10% + 4px) }", body), "100,40,24,0,148");
    assert_eq!(observed("#p { width: 200px; position: relative } #t { position: absolute; width: 100px; height: 40px; padding: 0 10% }", body), "100,40,20,0,140");
}

#[test]
fn a_resize_observer_answers_for_a_grid_item_with_a_percent_padding() {
    let css = "#p { display: grid; width: 200px } #t { height: 40px; padding: 0 10% }";
    assert_eq!(observed(css, "<div id=p><div id=t></div></div>"), "160,40,20,0,200");
}

#[test]
fn inner_html_of_the_html_element_makes_a_head_and_a_body() {
    let mut b = page("", "old");
    assert_eq!(js(&mut b, "document.documentElement.innerHTML = '<title>a</title><p>b</p>'; [document.documentElement.innerHTML, document.title, document.body.firstChild.tagName].join('|')"), "<head><title>a</title></head><body><p>b</p></body>|a|P");
    let set = |b: &mut Browser, html: &str| js(b, &format!("var d = document.implementation.createHTMLDocument(''); d.documentElement.innerHTML = '{html}'; d.documentElement.innerHTML"));
    assert_eq!(set(&mut b, ""), "<head></head><body></body>");
    assert_eq!(set(&mut b, "<head><meta a></head><body class=x>b"), "<head><meta a=\"\"></head><body class=\"x\">b</body>");
    assert_eq!(set(&mut b, "<!doctype html><html><head></head><body>b</body></html><!--c-->"), "<head></head><body>b</body><!--c-->");
}

#[test]
fn text_tracks_are_an_event_target() {
    let mut b = page("", "<video id=v><track></video>");
    assert_eq!(js(&mut b, "var l = document.getElementById('v').textTracks, n = 0, f = function () { n++ }; l.addEventListener('change', f); l.dispatchEvent(new Event('change')); l.removeEventListener('change', f); l.dispatchEvent(new Event('change')); [n, l instanceof EventTarget, l.length].join()"), "1,true,1");
}

#[test]
fn html_document_is_the_interface_of_a_document() {
    let mut b = page("", "");
    assert_eq!(js(&mut b, "[document instanceof HTMLDocument, 'HTMLDocument' in window, Object.keys(window).includes('HTMLDocument')].join()"), "true,true,false");
}

#[test]
fn a_focus_event_has_a_view_after_ui_event_is_used() {
    let mut b = page("", "<input id=i>");
    assert_eq!(js(&mut b, "UIEvent; var out = []; document.addEventListener('focusin', function (e) { out.push(e.view, e.detail) }); document.getElementById('i').focus(); var e = new FocusEvent('x'); out.concat(e.view === null, e.detail, new UIEvent('y', { detail: 3 }).detail).join()"), ",0,true,0,3");
    assert!(js(&mut b, "Object.getOwnPropertyDescriptor(UIEvent.prototype, 'view').get.call({})").starts_with("throw:TypeError"));
}
