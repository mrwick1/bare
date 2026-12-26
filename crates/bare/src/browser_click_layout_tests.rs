//! How many layouts a click makes: the layout of a read stays while no style changes (`Dom::layout_shared`), and a press takes a
//! layout for the `resize` grip only over an element that has one.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::{App, Event, Mods};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };

fn page(css: &str) -> Page {
    let html = format!("<!doctype html><style>body {{ margin: 0 }} #a {{ width: 100px; height: 50px }} {css}</style><div id=a tabindex=0>some words here</div>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.set_viewport(400.0, 300.0).expect("viewport");
    b.set_document_url("http://localhost/click.html").expect("url");
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn mv(p: &mut Page, x: f64, y: f64) {
    p.handle(Event::PointerMove { x, y, buttons: 0, mods: NO });
}

fn button(p: &mut Page, pressed: bool) {
    p.handle(Event::PointerButton { x: 20.0, y: 8.0, button: 0, buttons: pressed as u16, pressed, mods: NO });
}

fn layouts(p: &mut Page) -> u64 {
    p.browser().unwrap().geometry_stats().layouts
}

#[test]
fn one_click_makes_no_layout() {
    let mut p = page("");
    mv(&mut p, 20.0, 8.0);
    let before = layouts(&mut p);
    button(&mut p, true);
    button(&mut p, false);
    assert_eq!(layouts(&mut p) - before, 0);
}

#[test]
fn fast_clicks_share_one_layout() {
    let mut p = page("");
    mv(&mut p, 20.0, 8.0);
    let before = layouts(&mut p);
    for _ in 0..6 {
        button(&mut p, true);
        button(&mut p, false);
    }
    assert_eq!(js(&mut p, "String(getSelection())"), "some words here");
    assert!(layouts(&mut p) - before <= 1, "{}", layouts(&mut p) - before);
}

/// The styles of the reads change in place when only the user state moves: the layout that was made from them must go.
#[test]
fn a_state_rule_that_changes_a_size_makes_a_new_layout() {
    let width = "document.getElementById('a').offsetWidth";
    let height = "document.getElementById('a').offsetHeight";
    let mut p = page("#a { height: auto } #a:hover { width: 110px } #a:active { width: 120px } #a:focus::before { content: 'x'; display: block; height: 90px }");
    assert_eq!(js(&mut p, width), "100");
    let short: f64 = js(&mut p, height).parse().unwrap();
    mv(&mut p, 20.0, 8.0);
    assert_eq!(js(&mut p, width), "110");
    button(&mut p, true);
    assert_eq!(js(&mut p, width), "120");
    button(&mut p, false);
    assert_eq!(js(&mut p, width), "110");
    let tall: f64 = js(&mut p, height).parse().unwrap();
    assert_eq!(tall, short + 90.0);
    js(&mut p, "document.getElementById('a').blur()");
    assert_eq!(js(&mut p, height), short.to_string());
    mv(&mut p, 300.0, 200.0);
    assert_eq!(js(&mut p, width), "100");
}

#[test]
fn a_state_rule_that_changes_a_color_keeps_the_layout() {
    let mut p = page("#a:active { color: red }");
    let width = "document.getElementById('a').offsetWidth";
    mv(&mut p, 20.0, 8.0);
    js(&mut p, width);
    let before = layouts(&mut p);
    button(&mut p, true);
    assert_eq!(js(&mut p, "getComputedStyle(document.getElementById('a')).color + ' ' + document.getElementById('a').offsetWidth"), "rgb(255, 0, 0) 100");
    button(&mut p, false);
    js(&mut p, width);
    assert_eq!(layouts(&mut p) - before, 0);
}

/// The window frame takes the same way (`Browser::refresh`): only the `::before` box changes, not the style of its element.
#[test]
fn a_state_rule_that_changes_only_a_before_box_shows_it() {
    let mut p = page("#a::before { content: ''; display: block; height: 0; background: #000 } #a:hover::before { height: 30px }");
    let black = |p: &mut Page| p.paint()[25 * 400 + 60] & 0xff_ffff == 0;
    assert!(!black(&mut p));
    mv(&mut p, 20.0, 8.0);
    assert!(black(&mut p));
}
