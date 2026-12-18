//! Tests of the paint order of the text of a field that has a value from the user or a script (`page.rs`): the text is part of the
//! field, so a box that paints over the field (a fixed modal) hides it, and a field in a fixed box shows its text where the box is.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

/// A field at 10,10 (300x40, 24px text) and a white fixed panel over the top of the window, hidden until `open` shows it. The
/// panel holds a field at 0,200 (200x40). The page is 2000px high, so it can scroll.
const HTML: &str = "<!doctype html><body style='margin:0;height:2000px'>\
<input id=s style='position:absolute;left:10px;top:10px;width:300px;height:40px;padding:0;border:0;font:24px monospace'>\
<div id=m style='display:none;position:fixed;left:0;top:0;width:400px;height:300px;background:#fff;z-index:5'>\
<input id=d style='position:absolute;left:0;top:200px;width:200px;height:40px;padding:0;border:0;font:24px monospace'></div>";

fn page() -> Page {
    let mut b = Browser::new(tree::parse(HTML), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(400.0, 300.0).unwrap();
    b.set_document_url("http://localhost/p").unwrap();
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

/// Run `src` on the page, then mark the frame stale, as the window does after a script.
fn js(p: &mut Page, src: &str) {
    let b = p.browser().unwrap();
    b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    p.touched();
}

/// The dark pixels of the window in the rows `y0..y1`.
fn dark(p: &mut Page, y0: usize, y1: usize) -> usize {
    p.paint()[y0 * 400..y1 * 400].iter().filter(|&&c| (c >> 16 & 0xff) + (c >> 8 & 0xff) + (c & 0xff) < 300).count()
}

#[test]
fn a_fixed_modal_hides_the_text_of_a_field_under_it() {
    big(|| {
        let mut p = page();
        js(&mut p, "document.getElementById('s').value = 'WWWWWWWW'");
        assert!(dark(&mut p, 10, 50) > 100, "the text shows while nothing covers the field");
        js(&mut p, "document.getElementById('m').style.display = 'block'");
        assert_eq!(dark(&mut p, 10, 50), 0, "the modal covers the text");
    });
}

#[test]
fn a_field_in_a_fixed_box_shows_its_text_where_the_box_is_when_the_page_is_scrolled() {
    big(|| {
        let mut p = page();
        js(&mut p, "document.getElementById('m').style.display = 'block'; document.getElementById('d').value = 'WWWW'; scrollTo(0, 100)");
        assert!(dark(&mut p, 200, 240) > 50, "the text stays in the field of the fixed box");
        assert_eq!(dark(&mut p, 100, 140), 0, "the text does not move with the page");
    });
}

