//! Tests of the caret of a focused text field (`page.rs`): the window draws it, so the user sees where the text goes.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(400.0, 300.0).unwrap();
    b.set_document_url("http://localhost/p").unwrap();
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

/// The dark pixels of the window in the rows `y0..y1`.
fn dark(p: &mut Page, y0: usize, y1: usize) -> usize {
    p.paint()[y0 * 400..y1 * 400].iter().filter(|&&c| (c >> 16 & 0xff) + (c >> 8 & 0xff) + (c & 0xff) < 300).count()
}

fn caret_shows(field_style: &str) {
    big({
        let html = format!("<!doctype html><body style='margin:0'><input id=s style='position:absolute;left:10px;top:10px;width:300px;height:40px;{field_style}'>");
        move || {
            let mut p = page(&html);
            assert_eq!(dark(&mut p, 12, 48), 0, "an empty field with no focus has no dark pixel");
            p.browser().unwrap().run_script("document.getElementById('s').focus()").unwrap();
            p.touched();
            assert!(dark(&mut p, 12, 48) >= 10, "the caret shows in the focused empty field");
        }
    });
}

#[test]
fn the_caret_shows_in_a_focused_empty_field() {
    caret_shows("padding:0;border:0;font:24px monospace");
}

#[test]
fn the_caret_shows_in_a_microsoft_style_email_field() {
    big(|| {
        let html = "<!doctype html><body style='margin:0'><input id=s type=email style='position:absolute;left:10px;top:10px;width:300px;display:block;box-sizing:border-box;height:36px;padding:6px 0;border:0;border-bottom:1px solid #666;font-size:15px;line-height:20px;color:#1b1b1b;background:transparent'>";
        let mut p = page(html);
        p.browser().unwrap().run_script("document.getElementById('s').focus()").unwrap();
        p.touched();
        assert!(dark(&mut p, 12, 44) >= 10, "the caret shows in the focused empty field");
    });
}

