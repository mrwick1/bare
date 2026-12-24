//! An inline `<svg>` with a `viewBox`, no size attribute and a `height` from a rule takes its width from the viewBox ratio. A
//! `flex: 1` sibling keeps the rest of the row. With no height it fills its container. The expected sizes come from headless Chrome 155.
use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn widths(page: &str) -> String {
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let v = b.run_script("['s', 't'].map(function (id) { return document.getElementById(id).getBoundingClientRect().width }).join(' ')").expect("run");
    b.it.display(v)
}

#[test]
fn a_viewbox_svg_flex_item_leaves_the_rest_to_its_sibling() {
    let page = r#"<!doctype html><style>body{margin:0}</style><div style="display:flex;width:300px"><svg id=s viewBox="0 0 200 80" style="height:40px"></svg><div id=t style="flex:1;min-width:0">text</div></div>"#;
    assert_eq!(widths(page), "100 200");
}


#[test]
fn a_height_from_a_rule_sizes_the_width_and_a_width_wins() {
    let svg = r#"viewBox="0 0 200 80""#;
    let page = format!(
        r#"<!doctype html><style>body{{margin:0}}.h{{height:40px}}</style>
<div style="width:300px"><svg class=p {svg}></svg></div>
<div style="width:300px;display:flex"><svg class=p {svg}></svg></div>
<div style="width:300px"><svg class="p h" {svg} style="display:block"></svg></div>
<div style="width:300px"><svg class=p {svg} style="height:auto"></svg></div>
<div style="width:300px"><svg class=p width="100%" {svg} style="height:40px"></svg></div>
<div style="width:300px"><svg class=p {svg} style="height:40px;width:100%"></svg></div>"#
    );
    let mut b = Browser::new(tree::parse(&page), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let v = b.run_script("Array.prototype.map.call(document.querySelectorAll('.p'), function (e) { var r = e.getBoundingClientRect(); return r.width + 'x' + r.height }).join(' ')").expect("run");
    assert_eq!(b.it.display(v), "300x120 300x120 100x40 300x120 300x40 300x40");
}
