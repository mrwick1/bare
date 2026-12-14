//! A `covered` failure names the layout that puts the other element on top: the box and the layout styles of the target, of the
//! element on top, and of their parents up to the first shared one. A report that carries only the error text can then rebuild the page.

mod common;

use bare_drive::run::{Options, Redactor, run};
use bare_drive::steps::parse;
use std::collections::HashMap;
use std::time::Duration;

const PAGE: &str = r#"<!doctype html><title>Cover</title>
<style>body { margin: 0 } input { display: block; width: 300px; height: 40px; border: 0; padding: 0 }</style>
<form id="f"><div class="row"><input id="pw"></div><span class="hint" style="display: flex; margin-top: -40px; width: 300px; height: 40px; background: #000"><button>Go</button></span></form>"#;

fn route(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", PAGE.as_bytes().to_vec())
}

#[test]
fn a_covered_failure_gives_the_layout_of_both_elements() {
    let origin = common::serve_route(route);
    let src = format!("open {origin}/\nclick css=\"#pw\"\n");
    let json = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut red = Redactor::default();
            let steps = parse(&src, &HashMap::new()).unwrap();
            let opt = Options { size: (800, 600), timeout: Duration::from_millis(1500), out: None, window: false, progress: false };
            let rep = run(&steps, &opt, &mut red);
            assert!(!rep.ok);
            rep.json(&red)
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(json.contains("is covered by span.hint"), "{json}");
    for want in ["layout: input#pw 0,0 300x40 block < div.row 0,0 800x40 block", "| span.hint 0,0 300x40 flex margin-top -40px", "< form#f "] {
        assert!(json.contains(want), "missing {want:?} in {json}");
    }
}
