//! A URL fragment scrolls its target into view, as in Chrome: a load with `#id`, a click on a `#id` link, and `location.hash`.

mod common;

use bare::eng_new::Peek;
use bare::page::Page;
use std::time::{Duration, Instant};

fn page() -> String {
    let mut s = String::from(r##"<!doctype html><meta charset="utf-8"><title>t</title><body style="margin:0"><a id="go" href="#ai">jump</a><a id="up" href="#top">up</a>"##);
    for i in 0..200 {
        s.push_str(&format!("<p>line {i}</p>"));
    }
    s.push_str(r#"<h2 id="ai">AI</h2>"#);
    for i in 0..200 {
        s.push_str(&format!("<p>tail {i}</p>"));
    }
    s.push_str(r#"<a name="old"></a><p>old</p><h2 id="café">x</h2>"#);
    for i in 0..200 {
        s.push_str(&format!("<p>end {i}</p>"));
    }
    s
}

fn route(_: &str, _: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    (200, "text/html", page().into_bytes())
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(src).unwrap();
    b.it.display(v)
}

fn settle(p: &mut Page) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        if p.browser().is_some() && p.idle().is_ok() {
            return;
        }
        let (ran, _) = p.tick();
        if !ran {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    panic!("the page did not settle");
}

/// The top of the element with id `id` in the window.
fn top(p: &mut Page, id: &str) -> String {
    js(p, &format!("Math.round(document.getElementById('{id}').getBoundingClientRect().top)"))
}

#[test]
fn fragment_scrolls_target_into_view() {
    let origin = common::serve_route(route);
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut p = Page::open(&format!("{origin}/page#ai"), (390, 800)).unwrap();
            p.quiet = true;
            settle(&mut p);
            assert_eq!(top(&mut p, "ai"), "0", "a load with #ai");

            js(&mut p, "scrollTo(0, 0)");
            js(&mut p, "document.getElementById('go').click()");
            assert_eq!(js(&mut p, "location.hash"), "#ai");
            assert_eq!(top(&mut p, "ai"), "0", "a click on a #ai link");

            js(&mut p, "document.getElementById('up').click()");
            assert_eq!(js(&mut p, "scrollY"), "0", "#top with no such element is the top of the page");

            js(&mut p, "location.hash = 'old'");
            assert_eq!(js(&mut p, "Math.round(document.getElementsByName('old')[0].getBoundingClientRect().top)"), "0", "an <a name>");

            js(&mut p, "scrollTo(0, 0); location.hash = 'café'");
            assert_eq!(js(&mut p, "location.hash"), "#caf%C3%A9");
            assert_eq!(top(&mut p, "café"), "0", "a percent-encoded fragment");

            js(&mut p, "scrollTo(0, 0); location.hash = 'nothing-here'");
            assert_eq!(js(&mut p, "scrollY"), "0", "no target: no scroll");
        })
        .unwrap()
        .join()
        .unwrap();
}
