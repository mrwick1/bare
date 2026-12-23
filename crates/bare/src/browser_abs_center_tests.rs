//! A fixed box with `inset: 0` and `margin: auto` is centred. Teams (Fluent UI) shows its dialogs this way:
//! `position: fixed; inset: 0; margin: auto; max-width: 600px; height: fit-content`.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn rect_of(html: &str, id: &str) -> String {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn({
            let (html, id) = (html.to_string(), id.to_string());
            move || {
                let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
                b.set_viewport(1280.0, 800.0).unwrap();
                let v = b.run_script(&format!("var r = document.getElementById('{id}').getBoundingClientRect(); [r.left, r.top, r.width, r.height].join()")).unwrap();
                b.it.display(v)
            }
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_fluent_dialog_is_centred() {
    let html = "<!doctype html><body style='margin:0'><div id=d style='position:fixed;inset:0;margin:auto;max-width:600px;height:fit-content;box-sizing:border-box'>\
        <div style='height:100px'></div></div>";
    assert_eq!(rect_of(html, "d"), "340,350,600,100");
}

#[test]
fn max_width_with_both_insets_centres_with_auto_margins() {
    let html = "<!doctype html><body style='margin:0'><div id=d style='position:absolute;left:0;right:0;margin:0 auto;max-width:600px;height:10px'></div>";
    assert_eq!(rect_of(html, "d"), "340,0,600,10");
}
