//! `innerHTML` follows the mode of the page: a table stays in an open `<p>` only in quirks mode.
use crate::browser::{Browser, BrowserLimits};
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};

fn inner(doctype: &str) -> String {
    let page = bare_html::tree::parse(&format!("{doctype}<html><head></head><body></body></html>"));
    let mut b = Browser::new(page, BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    let v = b.run_script("document.body.innerHTML = '<p>x<table></table>'; document.compatMode + ' ' + document.body.innerHTML").unwrap();
    b.it.display(v)
}

#[test]
fn a_table_in_a_paragraph_follows_the_mode_of_the_page() {
    assert_eq!(inner(""), "BackCompat <p>x<table></table></p>");
    assert_eq!(inner("<!doctype html>"), "CSS1Compat <p>x</p><table></table>");
    assert_eq!(inner("<!DOCTYPE html PUBLIC '-//W3C//DTD HTML 4.01 Transitional//EN'>"), "BackCompat <p>x<table></table></p>");
    assert_eq!(inner("<!DOCTYPE html PUBLIC '-//W3C//DTD XHTML 1.0 Transitional//EN' 'x'>"), "CSS1Compat <p>x</p><table></table>");
}
