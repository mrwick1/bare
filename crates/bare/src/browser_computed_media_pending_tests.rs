//! A pending `<link>` with a `media` text: a new link loads like any other, a link that was off and turned on stops the read.

use crate::browser::*;
use crate::browser_computed::{SheetPart, StyleAvailability};
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const PAGE: &str = "<!doctype html><html><head><link rel=stylesheet href='a.css'><link id=p rel=stylesheet href='p.css' media=print></head><body><div id=a></div></body></html>";
const GATE: &str = "throw:NotSupportedError:computed style needs an external stylesheet";

fn ready() -> Browser {
    let mut b = Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_external_stylesheet("a.css", vec![SheetPart { text: std::rc::Rc::new("#a { color: blue }".into()), layer: None }]).unwrap();
    assert_eq!(b.style_availability().unwrap(), StyleAvailability::Ready);
    b.set_pending_sheets(true);
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("error:{e:?}"),
    }
}

/// A sign-in script adds `<link rel=stylesheet media=all>` and the page reads a style before the sheet is supplied.
#[test]
fn a_new_link_with_a_media_text_is_still_loading() {
    let mut b = ready();
    let r = js(&mut b, "var l = document.createElement('link'); l.media = 'all'; l.rel = 'stylesheet'; l.setAttribute('href', 'new.css'); document.head.appendChild(l); getComputedStyle(document.getElementById('a')).color");
    assert_eq!(r, "rgb(0, 0, 255)");
}

/// The print link was off at the last pass: Chrome may have its sheet, so a read after `media` turns it on is still a gate.
#[test]
fn a_link_that_was_off_and_is_turned_on_still_stops_the_read() {
    let mut b = ready();
    let r = js(&mut b, "document.getElementById('p').setAttribute('media', 'all'); getComputedStyle(document.getElementById('a')).color");
    assert!(r.starts_with(GATE), "{r}");
}
