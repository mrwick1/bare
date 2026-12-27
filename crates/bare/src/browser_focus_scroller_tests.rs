//! The focus of a box that scrolls. The expectations are from Chrome 159.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

#[test]
fn a_box_with_a_scrollbar_takes_the_focus_from_a_script() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let page = "<!doctype html><style>div { width: 50px; height: 50px } p { height: 100px; margin: 0 }</style>\
            <div id=scroll style='overflow:scroll'></div><div id=auto style='overflow:auto'><p></p></div><div id=fits style='overflow:auto'></div>\
            <div id=hidden style='overflow:hidden'><p></p></div><div id=clip style='overflow:clip'><p></p></div>";
        let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        for (id, want) in [("scroll", "scroll"), ("auto", "auto"), ("fits", ""), ("hidden", ""), ("clip", "")] {
            let src = format!("document.activeElement.blur(); document.getElementById('{id}').focus(); document.activeElement.id + '/' + document.getElementById('{id}').tabIndex");
            assert_eq!(js(&mut b, &src), format!("{want}/-1"), "{id}");
        }
        // The focus goes when the box no longer scrolls.
        assert_eq!(js(&mut b, "var a = document.getElementById('auto'); a.focus(); a.firstChild.remove(); document.activeElement.tagName"), "BODY");
    }).unwrap().join().unwrap();
}
