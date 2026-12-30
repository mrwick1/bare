//! Tests of a part that opens and closes with `grid-template-rows: 0fr` and `1fr`.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(css: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>#d{{display:grid;grid-template-rows:0fr}} #d>div{{overflow:hidden}} p{{margin:0;height:200px}} {css}</style></head><body><div id=d><div><p></p></div></div></body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    js(&mut b, "var d = document.getElementById('d'), end = 0; d.addEventListener('transitionend', function () { end++ }); d.offsetHeight");
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{src}: {e:?}"),
    }
}

/// Chrome 155: half way the container is 100 px high.
#[test]
fn the_rows_of_a_grid_open_and_close_smoothly() {
    for name in ["grid-template-rows", "all"] {
        let mut b = page(&format!("#d{{transition:{name} 1s linear}} #d.go{{grid-template-rows:1fr}}"));
        assert_eq!(js(&mut b, "d.className = 'go'; d.offsetHeight"), "0");
        b.advance_time(500.0, 1000).unwrap();
        assert_eq!(js(&mut b, "d.offsetHeight"), "100", "{name}");
        // It turns back from where it is.
        js(&mut b, "d.className = ''; d.offsetHeight");
        b.advance_time(250.0, 1000).unwrap();
        assert_eq!(js(&mut b, "d.offsetHeight"), "50", "{name}");
        b.advance_time(300.0, 1000).unwrap();
        assert_eq!(js(&mut b, "d.offsetHeight + ' ' + end"), "0 1", "{name}");
    }
}

#[test]
fn an_animation_of_a_script_opens_the_rows() {
    let mut b = page("");
    js(&mut b, "d.animate([{ gridTemplateRows: '0fr' }, { gridTemplateRows: '1fr' }], 1000)");
    b.advance_time(250.0, 1000).unwrap();
    assert_eq!(js(&mut b, "d.offsetHeight"), "50");
}

/// The same tracks after a change of something else start nothing.
#[test]
fn rows_that_stay_the_same_start_no_transition() {
    let mut b = page("#d{transition:all 1s}");
    js(&mut b, "var run = 0; d.addEventListener('transitionrun', function () { run++ }); var s = document.createElement('style'); s.textContent = 'b{color:red}'; document.head.append(s); d.offsetHeight; d.style.gridTemplateRows = '0fr'; d.offsetHeight");
    b.advance_time(100.0, 1000).unwrap();
    assert_eq!(js(&mut b, "run"), "0");
}
