//! `position: sticky` on an inline box that is not atomic: it sticks as one box, and the page around it is drawn.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;

fn browser(html: &str) -> Browser {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.set_viewport(200.0, 150.0).expect("viewport");
    b
}

const HTML: &str = "<!doctype html><style>body{margin:0}div{height:20px;background:#f00}</style><div></div><p>one <b id=a style='position:sticky;top:0'>two</b> three</p>";

#[test]
fn the_page_around_a_sticky_inline_box_is_drawn() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut p = Page::new(Source::Browser(Box::new(browser(HTML).into())), (200, 150));
            p.whole = 0;
            assert_eq!(p.paint()[10 * 200 + 50], 0xFFFF_0000, "the block before the sticky box");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_sticky_inline_box_has_the_place_of_a_static_one() {
    let read = |html: &str| {
        let mut b = browser(html);
        let v = b.run_script("var r = document.getElementById('a').getBoundingClientRect(); r.left + ',' + r.top + ',' + r.width").expect("a rect");
        b.it.display(v)
    };
    assert_eq!(read(HTML), read(&HTML.replace("position:sticky;top:0", "")));
}

#[test]
fn a_sticky_inline_box_sticks() {
    let mut b = browser("<!doctype html><style>body,p{margin:0}</style><p style='height:500px'><b id=a style='position:sticky;top:30px'>two<br>lines</b></p>");
    let mut top = |src: &str| {
        let v = b.run_script(&format!("{src}; document.getElementById('a').getBoundingClientRect().top")).expect("a rect");
        b.it.display(v).parse::<f32>().expect("a number")
    };
    assert_eq!(top(""), 30.0, "it is pushed down to the inset");
    assert_eq!(top("scrollTo(0, 200)"), 30.0);
    assert!(top("document.getElementById('a').style.position='static'") < -190.0);
}
