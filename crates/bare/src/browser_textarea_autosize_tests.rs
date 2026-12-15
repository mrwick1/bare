//! Tests of `scrollHeight` of a `<textarea>` whose value was set by script. Auto-size code (for example a hidden "shadow"
//! textarea of zero height) sets `value` and reads `scrollHeight` to find the height of the text.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const SHADOW: &str = "visibility:hidden;position:absolute;overflow:hidden;height:0;top:0;left:0;width:200px;padding:0;border:0;font:20px/20px monospace";

fn height(body: &str, script: &str) -> String {
    let mut b = Browser::new(tree::parse(&format!("<!doctype html><body>{body}</body>")), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    let v = b.run_script(&format!("var t = document.getElementById('t'); {script}")).expect("script");
    b.it.display(v)
}

#[test]
fn a_script_value_counts_in_scroll_height() {
    let body = format!("<textarea id=t style='{SHADOW}'></textarea>");
    assert_eq!(height(&body, "t.value = 'x'; t.scrollHeight"), "20", "one line");
    assert_eq!(height(&body, "t.value = 'x\\ny'; t.scrollHeight"), "40", "two lines");
}

#[test]
fn a_script_value_replaces_the_text_children_in_scroll_height() {
    let body = format!("<textarea id=t style='{SHADOW}'>a\nb\nc</textarea>");
    assert_eq!(height(&body, "t.scrollHeight"), "60", "the text children");
    assert_eq!(height(&body, "t.value = 'x'; t.scrollHeight"), "20", "the dirty value");
}
