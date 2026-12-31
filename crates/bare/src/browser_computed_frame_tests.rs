//! A window frame and the reads of a script each keep a cascade of the page, and each updates its own: neither makes the other style the whole
//! page again.

use crate::browser::*;
use crate::browser_ui::Frame;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_css::cascade::Change;
use bare_html::tree;

const PAGE: &str = "<!doctype html><style>.a{width:10px}.b{width:20px}.b::before{content:'x';color:red}.c p{height:9px}p{height:7px}</style><div id=d><p id=x class=a>one<p id=y>two</div>";

fn page() -> Browser {
    Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).expect("script");
    b.it.display(v)
}

fn computes(b: &Browser) -> u64 {
    b.computed_stats().computes
}

fn frame(b: &mut Browser) -> Frame {
    let styles = b.restyle().expect("styles");
    b.render_with(styles, None).expect("frame")
}

#[test]
fn a_frame_and_the_reads_style_the_page_once() {
    let mut b = page();
    assert_eq!(js(&mut b, "var x = document.getElementById('x'), d = document.getElementById('d'); x.offsetWidth"), "10");
    let mut f = frame(&mut b);
    let one = computes(&b);
    for i in 0..4 {
        let (class, wide, high) = if i % 2 == 0 { ("b", "20", "9") } else { ("a", "10", "7") };
        js(&mut b, &format!("x.className = '{class}'; d.className = '{}'", if i % 2 == 0 { "c" } else { "" }));
        // A frame first, then a read, and then the other way.
        if i < 2 {
            assert_eq!(b.refresh(&mut f).expect("refresh"), Some(Change::Layout), "{i}");
        }
        assert_eq!(js(&mut b, "x.offsetWidth + ' ' + x.offsetHeight"), format!("{wide} {high}"), "{i}");
        if i >= 2 {
            assert_eq!(b.refresh(&mut f).expect("refresh"), Some(Change::Layout), "{i}");
        }
        assert_eq!(computes(&b), one, "{i}");
        let new = b.render().expect("render");
        let v = b.run_script("x").expect("script");
        let el = b.node(v).expect("x");
        assert!(f.styles.style(el) == new.styles.style(el), "{i}");
    }
}

#[test]
fn a_new_frame_takes_the_cascade_of_the_reads_after_a_change() {
    let mut b = page();
    js(&mut b, "var x = document.getElementById('x'); x.offsetWidth");
    let one = computes(&b);
    js(&mut b, "x.className = 'b'");
    let f = frame(&mut b);
    assert_eq!(computes(&b), one, "the frame updates the cascade of the read");
    assert_eq!(js(&mut b, "x.offsetWidth"), "20");
    assert_eq!(computes(&b), one);
    drop(f);
}

#[test]
fn a_page_that_only_draws_keeps_one_cascade() {
    let mut b = page();
    let mut f = frame(&mut b);
    for class in ["b", "", "b"] {
        js(&mut b, &format!("document.getElementById('x').className = '{class}'"));
        assert_eq!(b.refresh(&mut f).expect("refresh"), Some(Change::Layout));
        assert!(b.dom.last_styles().is_some_and(|s| std::rc::Rc::ptr_eq(&s, &f.styles)), "no second table of styles");
    }
}

#[test]
fn a_changed_sheet_still_styles_the_page_again() {
    let mut b = page();
    js(&mut b, "var x = document.getElementById('x'); x.offsetWidth");
    let mut f = frame(&mut b);
    js(&mut b, "document.querySelector('style').textContent = '.a{width:33px}'");
    assert_eq!(b.refresh(&mut f).expect("refresh"), None);
    assert_eq!(js(&mut b, "x.offsetWidth"), "33");
    // The same text again: the rules are the same, and only the tree moved.
    let one = computes(&b);
    assert_eq!(js(&mut b, "var s = document.createElement('style'); s.media = 'print'; s.textContent = '.a{width:1px}'; document.head.append(s); x.className = 'a'; x.offsetWidth"), "33");
    assert_eq!(computes(&b), one);
    assert_eq!(js(&mut b, "s.media = 'all'; x.offsetWidth"), "1");
}

#[test]
fn a_pseudo_element_reads_right_while_a_frame_holds_the_styles() {
    let mut b = page();
    js(&mut b, "var x = document.getElementById('x'); x.className = 'b'; x.offsetWidth");
    let f = frame(&mut b);
    assert_eq!(js(&mut b, "getComputedStyle(x, '::before').color"), "rgb(255, 0, 0)");
    assert_eq!(js(&mut b, "getComputedStyle(x, '::before').content"), "\"x\"");
    drop(f);
}
