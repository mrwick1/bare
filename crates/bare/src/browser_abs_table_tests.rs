//! An absolutely positioned table with a percent height: the percent is of its containing block (the Microsoft sign-in page centers
//! its card this way: `.outer { position: absolute; display: table; height: 100% }` and a middle cell).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn top_of(html: &str, id: &str) -> String {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn({
            let (html, id) = (html.to_string(), id.to_string());
            move || {
                let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
                b.set_viewport(800.0, 600.0).unwrap();
                let v = b.run_script(&format!("var r = document.getElementById('{id}').getBoundingClientRect(); r.top + ',' + r.height")).unwrap();
                b.it.display(v)
            }
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn an_absolute_table_takes_its_percent_height_from_the_viewport() {
    let html = "<!doctype html><body style='margin:0'><div id=t style='position:absolute;display:table;width:100%;height:100%'>\
        <div style='display:table-row'><div style='display:table-cell;vertical-align:middle'><div id=c style='height:100px'></div></div></div></div>";
    assert_eq!(top_of(html, "t"), "0,600");
    assert_eq!(top_of(html, "c"), "250,100");
}
