//! The `width` and `height` attributes of an `<svg>` are CSS lengths: `1em` is the font size, not 1 pixel (OFS-152).
//! The expected sizes are those of Chrome.
use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn em_and_rem_size_attributes_use_the_font_size() {
    // One svg per block, so the box starts at x 0 and the width has no rounding from the text before it.
    let page = r#"<!doctype html><style>body{margin:0;font-size:40px}</style>
<div><svg class=p width="1em" height="1em" viewBox="0 0 10 10"></svg></div>
<div><svg class=p style="width:1em;height:1em" viewBox="0 0 10 10"></svg></div>
<div><svg class=p width="2em" viewBox="0 0 10 10"></svg></div>
<div><svg class=p height="1em" viewBox="0 0 20 10"></svg></div>
<div><svg class=p width="1rem" height="1.5EM"></svg></div>
<div><svg class=p width="24" height="12px"></svg></div>"#;
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let v = b.run_script("Array.prototype.map.call(document.querySelectorAll('.p'), function (e) { var r = e.getBoundingClientRect(); return r.width + 'x' + r.height }).join(' ')").expect("run");
    assert_eq!(b.it.display(v), "40x40 40x40 80x80 80x40 16x60 24x12");
}
