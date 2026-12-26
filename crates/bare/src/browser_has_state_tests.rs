//! A read of a computed style after a change of the focus, of the form state or of a name that a `:has()` argument reads.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(css: &str, body: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>{css}</style></head><body>{body}</body></html>");
    Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{e:?}"));
    b.it.display(v)
}

const BODY: &str = "<main id=m>text</main><p id=p><input id=i><input id=c type=checkbox></p>";
/// The layout read keeps a cascade of the page, which the next reads update.
const COLOR: &str = "m.getBoundingClientRect(), getComputedStyle(m).color";

#[test]
fn the_focus_in_an_argument_moves_the_style_of_other_elements() {
    for css in ["body:has(:focus) main { color: red }", "main:has(+ p > :focus) { color: red }"] {
        let mut b = page(css, BODY);
        assert_eq!(js(&mut b, COLOR), "rgb(0, 0, 0)", "{css}");
        assert_eq!(js(&mut b, &format!("i.focus(); {COLOR}")), "rgb(255, 0, 0)", "{css}");
        assert_eq!(js(&mut b, &format!("i.blur(); {COLOR}")), "rgb(0, 0, 0)", "{css}");
    }
    let mut b = page("p:has(:focus) { color: red }", BODY);
    assert_eq!(js(&mut b, "p.getBoundingClientRect(); i.focus(); p.getBoundingClientRect(); getComputedStyle(p).color"), "rgb(255, 0, 0)");
}

#[test]
fn a_change_that_no_argument_reads_makes_no_new_cascade() {
    let mut b = page("body:has(.open) main { color: red }", BODY);
    js(&mut b, COLOR);
    let before = b.computed_stats().computes;
    js(&mut b, &format!("p.className = 'other'; {COLOR}; p.append(document.createElement('b')); {COLOR}; p.append('x'); {COLOR}"));
    assert_eq!(b.computed_stats().computes, before);
    assert_eq!(js(&mut b, &format!("p.className = 'open'; {COLOR}")), "rgb(255, 0, 0)");
    assert_eq!(js(&mut b, &format!("p.className = ''; {COLOR}")), "rgb(0, 0, 0)");
    assert_eq!(js(&mut b, &format!("c.click(); {COLOR}")), "rgb(0, 0, 0)");
}
