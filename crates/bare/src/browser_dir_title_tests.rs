//! `dir` and `title` of an element. The expected values are those of Chrome 159.
use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<!doctype html><p dir=RTL title='A b'>x</p><i dir=up></i><u></u>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let v = b.run_script(&format!("var p = document.querySelector('p'), i = document.querySelector('i'), u = document.querySelector('u'); String({src})")).expect(src);
    b.it.display(v)
}

#[test]
fn dir_reads_only_known_values() {
    assert_eq!(js("[p.dir, i.dir, u.dir].join('|')"), "rtl||");
    assert_eq!(js("(u.dir = 'AUTO', [u.dir, u.getAttribute('dir'), u.outerHTML].join('|'))"), "auto|AUTO|<u dir=\"AUTO\"></u>");
    assert_eq!(js("(p.dir = 'x', [p.dir, p.getAttribute('dir')].join('|'))"), "|x");
}

#[test]
fn title_is_the_attribute() {
    assert_eq!(js("[p.title, u.title, 'title' in u].join('|')"), "A b||true");
    assert_eq!(js("(u.title = 5, u.getAttribute('title'))"), "5");
    assert_eq!(js("(u.dir = 'rtl', getComputedStyle(u).direction)"), "rtl");
}
