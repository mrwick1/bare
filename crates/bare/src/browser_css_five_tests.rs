//! `accent-color`, `anchor()`, `field-sizing`, `initial-letter` and `resize` on a whole page. The numbers are those of headless Chrome.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::{App, Event, Mods};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };

fn page(html: &str) -> Page {
    let html = format!("<!doctype html><style>body {{ margin: 0 }}</style>{html}");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.set_viewport(400.0, 300.0).expect("viewport");
    b.set_document_url("http://localhost/five.html").expect("url");
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn mv(p: &mut Page, x: f64, y: f64, buttons: u16) {
    p.handle(Event::PointerMove { x, y, buttons, mods: NO });
}

fn button(p: &mut Page, x: f64, y: f64, pressed: bool) {
    p.handle(Event::PointerButton { x, y, button: 0, buttons: pressed as u16, pressed, mods: NO });
}

fn drag(p: &mut Page, from: (f64, f64), by: (f64, f64)) {
    mv(p, from.0, from.1, 0);
    button(p, from.0, from.1, true);
    mv(p, from.0 + by.0 / 2.0, from.1 + by.1 / 2.0, 1);
    mv(p, from.0 + by.0, from.1 + by.1, 1);
    button(p, from.0 + by.0, from.1 + by.1, false);
}

const SIZE: &str = "var s = document.getElementById('a'); s.offsetWidth + ' ' + s.offsetHeight + ' ' + s.style.width + ' ' + s.style.height";

fn resized(style: &str, from: (f64, f64), by: (f64, f64)) -> String {
    let mut p = page(&format!("<div id=a style='{style}'></div>"));
    drag(&mut p, from, by);
    // The drag ended: this move changes nothing.
    mv(&mut p, 300.0, 200.0, 0);
    js(&mut p, SIZE)
}

#[test]
fn a_drag_of_the_grip_writes_the_size() {
    let own = "overflow: auto; width: 100px; height: 50px; padding: 5px; border: 4px solid; resize:";
    // The border box is 118 by 68, and the grip ends at the inner edge of the border.
    assert_eq!(resized(&format!("{own} both"), (111.0, 61.0), (30.0, 20.0)), "148 88 130px 70px");
    assert_eq!(resized(&format!("{own} horizontal"), (111.0, 61.0), (30.0, 20.0)), "148 68 130px 50px");
    assert_eq!(resized(&format!("{own} vertical"), (111.0, 61.0), (30.0, 20.0)), "118 88 100px 70px");
    // No grip: a press more than 15px away, no `resize`, and a box that is not a scroll container.
    assert_eq!(resized(&format!("{own} both"), (98.0, 61.0), (30.0, 20.0)), "118 68 100px 50px");
    assert_eq!(resized(&format!("{own} none"), (111.0, 61.0), (30.0, 20.0)), "118 68 100px 50px");
    assert_eq!(resized(&format!("{own} both; overflow: visible"), (111.0, 61.0), (30.0, 20.0)), "118 68 100px 50px");
}

#[test]
fn a_drag_stops_at_15px_and_leaves_the_limits_to_the_layout() {
    let own = "overflow: hidden; resize: both; box-sizing: border-box; border: 2px solid; height: 50px; min-width: 60px; max-width: 150px; width: 50%";
    assert_eq!(resized(own, (145.0, 45.0), (300.0, 30.0)), "150 80 450px 80px");
    assert_eq!(resized(own, (145.0, 45.0), (-300.0, -300.0)), "60 15 15px 15px");
}

#[test]
fn a_press_on_the_grip_of_a_textarea_does_not_move_the_focus() {
    let mut p = page("<textarea id=a style='width: 100px; height: 60px; padding: 0; border: 0'></textarea>");
    assert_eq!(js(&mut p, "getComputedStyle(document.getElementById('a')).resize"), "both");
    js(&mut p, "var log = ''; for (const e of ['mousedown', 'mouseup', 'focusin']) addEventListener(e, () => log += e + ' ')");
    drag(&mut p, (95.0, 55.0), (20.0, 10.0));
    assert_eq!(js(&mut p, SIZE), "120 70 120px 70px");
    assert_eq!(js(&mut p, "log"), "mousedown mouseup ");
    drag(&mut p, (10.0, 10.0), (20.0, 10.0));
    assert_eq!(js(&mut p, SIZE), "120 70 120px 70px");
    assert_eq!(js(&mut p, "log"), "mousedown mouseup mousedown focusin mouseup ");
}

fn pixel(p: &mut Page, x: usize, y: usize) -> u32 {
    p.paint()[y * 400 + x] & 0xff_ffff
}

#[test]
fn the_grip_shows_only_on_a_box_that_can_change() {
    let dark = |style: &str| {
        let mut p = page(&format!("<div style='width: 60px; height: 50px; background: #fff; {style}'></div>"));
        (30..60).flat_map(|x| (30..50).map(move |y| (x, y))).filter(|&(x, y)| pixel(&mut p, x, y) != 0xff_ffff).count()
    };
    assert_eq!(dark("overflow: auto; resize: both"), 10);
    assert_eq!(dark("overflow: auto; resize: none"), 0);
    assert_eq!(dark("overflow: auto"), 0);
    assert_eq!(dark("overflow: visible; resize: both"), 0);
}

#[test]
fn accent_color_fills_a_checked_box_only() {
    let box_ = |color: &str, more: &str| {
        let mut p = page(&format!("<input type=checkbox {more} style='display: block; margin: 0; width: 40px; height: 40px; accent-color: {color}'>"));
        let all: Vec<u32> = (0..40).flat_map(|y| (0..40).map(move |x| (x, y))).map(|(x, y)| pixel(&mut p, x, y)).collect();
        (all[4 * 40 + 20], all.contains(&0xff_ffff), all.contains(&0x3b_3b3b))
    };
    // A white mark on a dark color, a dark gray one on a light color.
    assert_eq!(box_("red", "checked"), (0xff_0000, true, false));
    let light = box_("yellow", "checked");
    assert_eq!((light.0, light.2), (0xff_ff00, true));
    assert_eq!(box_("auto", "checked").0, 0x00_75ff);
    assert_eq!(box_("red", "").0, 0xff_ffff);
}

#[test]
fn an_inset_follows_its_anchor() {
    let mut p = page(
        "<style>b { position: absolute; width: 10px; height: 10px }</style><div style='position: relative; width: 300px; height: 200px'>
        <i id=m style='position: absolute; left: 60px; top: 40px; width: 50px; height: 20px; anchor-name: --a, --b'></i>
        <i style='position: absolute; left: 10px; top: 100px; width: 30px; height: 20px; anchor-name: --c'></i>
        <b style='left: anchor(--a right); top: anchor(--a bottom)'></b>
        <b style='right: anchor(--b left); bottom: anchor(--a top)'></b>
        <b style='left: calc(anchor(--c right) + 8px); top: anchor(--c 50%)'></b>
        <b style='left: anchor(--none right, 77px); top: 0'></b>
        <b style='left: anchor(--a left); right: anchor(--a right); width: auto; top: 0'></b>
        <b style='position-anchor: --a; left: anchor(center); top: anchor(outside)'></b></div>",
    );
    let at = "Array.from(document.querySelectorAll('b')).map(b => [b.offsetLeft, b.offsetTop, b.offsetWidth]).join(' ')";
    assert_eq!(js(&mut p, at), "110,60,10 50,30,10 48,110,10 77,0,10 60,0,50 85,60,10");
    // The box moves with the anchor.
    js(&mut p, "document.getElementById('m').style.left = '100px'");
    assert_eq!(js(&mut p, at), "150,60,10 90,30,10 48,110,10 77,0,10 100,0,50 125,60,10");
}

#[test]
fn a_field_has_the_size_of_its_text() {
    let mut p = page(
        "<style>input, textarea, select, span { font: 16px monospace; field-sizing: content; padding: 0; border: 0 } input, textarea { min-width: 0 }</style>
        <input id=a value=ab size=30><input id=b placeholder=hello><textarea id=t rows=9 cols=40>ab\ncd ef</textarea><select id=s><option>a<option>abcdef</select><span id=x>abcdefghij</span>",
    );
    js(&mut p, "var w = i => document.getElementById(i).getBoundingClientRect().width, h = i => document.getElementById(i).offsetHeight, one = w('x') / 10, chars = i => Math.round(w(i) / one)");
    assert_eq!(js(&mut p, "[chars('a'), chars('b'), chars('t')].join()"), "2,5,5");
    assert_eq!(js(&mut p, "var two = h('t'); document.getElementById('t').value = 'x'; h('t') * 2 === two"), "true");
    assert_eq!(js(&mut p, "document.getElementById('a').value = 'abcdefgh'; chars('a')"), "8");
    assert_eq!(js(&mut p, "var n = w('s'); document.getElementById('s').selectedIndex = 1; Math.round((w('s') - n) / one)"), "5");
    // Typed text, not only the text that a script wrote.
    js(&mut p, "document.getElementById('b').focus()");
    for key in ["x", "y", "z"] {
        for pressed in [true, false] {
            p.handle(Event::Key { key: key.into(), code: "", pressed, repeat: false, text: pressed.then(|| key.into()), mods: NO });
        }
    }
    assert_eq!(js(&mut p, "document.getElementById('b').value + chars('b')"), "xyz3");
    // A long text wraps at the width of the container.
    assert_eq!(js(&mut p, "document.getElementById('t').value = 'word '.repeat(60).trim(); w('t') <= 400 && w('t') > 300 && h('t') >= two"), "true");
    // `fixed` gives the normal width again.
    assert_eq!(js(&mut p, "document.getElementById('a').style.fieldSizing = 'fixed'; chars('a') > 20"), "true");
}

#[test]
fn an_initial_letter_takes_its_lines() {
    let mut p = page("<style>p { margin: 0; width: 200px; font: 10px/20px monospace } #b::first-letter { initial-letter: 2 } #c::first-letter { initial-letter: 3 1 }</style><p id=a>Abc<br>d<br>e</p><p id=b>Abc<br>d<br>e</p><p id=c>Abc<br>d<br>e</p>");
    js(&mut p, "var line = (i, k) => { const r = document.createRange(), n = document.getElementById(i).childNodes[k]; r.setStart(n, k ? 0 : 1); r.setEnd(n, k ? 1 : 2); const b = r.getBoundingClientRect(), q = document.getElementById(i).getBoundingClientRect(); return [b.left - q.left, b.top - q.top] }");
    // Two lines go beside the letter, and the third is below it.
    assert_eq!(js(&mut p, "[0, 2, 4].map(k => line('b', k)[0] > 10).join()"), "true,true,false");
    assert_eq!(js(&mut p, "[0, 2, 4].map(k => line('b', k)[1] - line('a', k)[1]).join()"), "0,0,0");
    // It sinks one line and rises over two: the text starts two lines lower.
    assert_eq!(js(&mut p, "Math.round(line('c', 0)[1] - line('a', 0)[1])"), "40");
}
