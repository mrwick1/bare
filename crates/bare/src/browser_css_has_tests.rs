//! `:has()` in a page: a change below an element restyles it. Teams collapses an empty pane with
//! `.x:has([data-tid="iframe-container"]:empty):not(:has([data-tid="entity-header"])) { height: 0 !important }`.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn run(extra: &str) -> Vec<String> {
    let page = format!(r#"<!doctype html><style>
        .x {{ height: 50px }}
        .x:has([data-tid="ic"]:empty):not(:has([data-tid="eh"])) {{ height: 0 !important }}
        {extra}
        </style><body><div class=x id=x><div><div data-tid=ic></div></div></div><div class=y id=y><i class=z id=z></i></div>"#);
    let mut b = Browser::new(tree::parse(&page), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let mut js = |src: &str| {
        let v = b.run_script(src).unwrap();
        b.it.display(v)
    };
    let mut out = Vec::new();
    let h = "getComputedStyle(document.getElementById('x')).height";
    let c = "getComputedStyle(document.getElementById('z')).color";
    out.push(js(h));
    out.push(js(c));
    out.push(js(&format!("document.querySelector('[data-tid=ic]').append(document.createElement('p')); {h}")));
    out.push(js(&format!("document.querySelector('[data-tid=ic]').textContent = ''; {h}")));
    out.push(js(&format!("document.getElementById('x').firstChild.setAttribute('data-tid', 'eh'); {h}")));
    out.push(js(&format!("document.getElementById('y').append(document.createElement('b')); {c}")));
    out.push(js("document.querySelectorAll('div:has(> [data-tid=eh])').length"));
    out
}

#[test]
fn a_change_below_restyles_the_element_with_has() {
    // `:has()` on the subject only: a change restyles its ancestors.
    assert_eq!(run(""), ["0px", "rgb(0, 0, 0)", "50px", "0px", "50px", "rgb(0, 0, 0)", "1"]);
}

#[test]
fn a_has_left_of_a_combinator_restyles_the_page() {
    assert_eq!(run(".y:has(> b) .z { color: rgb(255, 0, 0) }"), ["0px", "rgb(0, 0, 0)", "50px", "0px", "50px", "rgb(255, 0, 0)", "1"]);
}
