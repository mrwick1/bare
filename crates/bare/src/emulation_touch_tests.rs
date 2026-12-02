//! Tests of the tap on a page with touch emulation (`browser_ui/touch.rs`, `shims/touch.js`): the order of the events, the lists of
//! `TouchEvent`, what a canceled event stops, and the page that has no touch. Written by hand from the Pointer Events and Touch Events
//! specifications; nothing was compared with Chrome.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::emulation::Emulation;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::Mods as WMods;

const NO: WMods = WMods { shift: false, ctrl: false, alt: false, meta: false };
const AT: (f64, f64) = (50.0, 30.0);

const PAGE: &str = "<!doctype html><body style='margin:0'>
<button id=b style='position:absolute;left:10px;top:10px;width:100px;height:40px'>go</button>
<input id=c type=checkbox style='position:absolute;left:10px;top:100px'>
<button id=d disabled style='position:absolute;left:10px;top:150px;width:100px;height:40px'>no</button>
<script>
window.log = [];
function note(e) {
  var s = e.type;
  if (e.pointerType) s += ':' + e.pointerType;
  if (e.touches) s += ':' + e.touches.length + e.targetTouches.length + e.changedTouches.length;
  if (e.detail && e.type != 'touchstart') s += '#' + e.detail;
  log.push(s + (e.isTrusted ? '' : '!untrusted'));
}
['pointerdown','pointerup','touchstart','touchend','mousedown','mouseup','click','dblclick','mousemove','pointermove','pointerover','mouseover'].forEach(function (t) { document.addEventListener(t, note, true); });
</script>";

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn page(touch: bool) -> Page {
    let script = PAGE.split("<script>").nth(1).and_then(|s| s.split("</script>").next()).unwrap();
    let mut b = Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_viewport(400.0, 400.0).expect("viewport");
    b.set_document_url("http://localhost/t.html").expect("url");
    b.set_emulation(touch.then(|| Emulation { has_touch: Some(true), ..Default::default() }).as_ref()).expect("emulation");
    b.run_script(script).expect("script");
    Page::new(Source::Browser(Box::new(b.into())), (400, 400))
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().expect("browser");
    b.run_scheduled_tasks(100).expect("tasks");
    let v = b.run_script(src).expect("script");
    b.it.display(v)
}

fn take(p: &mut Page) -> String {
    js(p, "var l = log.join(','); log.length = 0; l")
}

#[test]
fn a_tap_sends_the_touch_events_and_then_the_mouse_events() {
    big(|| {
        let mut p = page(true);
        p.tap(AT.0, AT.1, 1, NO);
        // touches, targetTouches and changedTouches hold 1, 1, 1 at `touchstart` and 0, 0, 1 at `touchend`.
        assert_eq!(take(&mut p), "pointerdown:touch,touchstart:111,pointerup:touch,touchend:001,mousedown#1,mouseup#1,click:touch#1");
    });
}

#[test]
fn the_touch_has_the_point_and_the_target() {
    big(|| {
        let mut p = page(true);
        js(&mut p, "document.addEventListener('touchstart', function (e) { var t = e.changedTouches[0]; window.seen = [t.identifier, t.target.id, t.clientX, t.clientY, t.pageX, t.pageY, e.touches[0] === e.targetTouches[0], e.bubbles, e.cancelable, e.touches instanceof Array, t instanceof Touch, e instanceof TouchEvent, e instanceof Event].join(); });");
        p.tap(AT.0, AT.1, 1, NO);
        assert_eq!(js(&mut p, "seen"), "0,b,50,30,50,30,true,true,true,true,true,true,true");
    });
}

#[test]
fn a_canceled_touch_event_stops_the_mouse_events_and_the_click() {
    big(|| {
        for ty in ["touchstart", "touchend"] {
            let mut p = page(true);
            js(&mut p, &format!("document.addEventListener('{ty}', function (e) {{ e.preventDefault(); }});"));
            p.tap(AT.0, AT.1, 1, NO);
            assert_eq!(take(&mut p), "pointerdown:touch,touchstart:111,pointerup:touch,touchend:001", "canceled {ty}");
        }
    });
}

#[test]
fn a_canceled_pointerdown_stops_the_mouse_events_and_not_the_click() {
    big(|| {
        let mut p = page(true);
        js(&mut p, "document.addEventListener('pointerdown', function (e) { e.preventDefault(); });");
        p.tap(AT.0, AT.1, 1, NO);
        assert_eq!(take(&mut p), "pointerdown:touch,touchstart:111,pointerup:touch,touchend:001,click:touch#1");
    });
}

#[test]
fn the_second_tap_of_a_double_tap_sends_dblclick() {
    big(|| {
        let mut p = page(true);
        p.tap(AT.0, AT.1, 1, NO);
        p.tap(AT.0, AT.1, 2, NO);
        let log = take(&mut p);
        assert!(log.ends_with("mousedown#2,mouseup#2,click:touch#2,dblclick#2"), "{log}");
    });
}

#[test]
fn a_tap_checks_a_checkbox_and_a_disabled_control_gets_no_click() {
    big(|| {
        let mut p = page(true);
        p.tap(15.0, 105.0, 1, NO);
        assert_eq!(js(&mut p, "c.checked"), "true");
        take(&mut p);
        p.tap(50.0, 170.0, 1, NO);
        assert_eq!(take(&mut p), "pointerdown:touch,touchstart:111,pointerup:touch,touchend:001");
    });
}

#[test]
fn a_tap_focuses_the_button() {
    big(|| {
        let mut p = page(true);
        p.tap(AT.0, AT.1, 1, NO);
        assert_eq!(js(&mut p, "document.activeElement.id"), "b");
    });
}

#[test]
fn a_page_with_touch_has_the_constructors_and_a_page_without_has_none() {
    big(|| {
        let mut p = page(true);
        assert_eq!(js(&mut p, "typeof Touch + ',' + typeof TouchEvent + ',' + new TouchEvent('touchstart', { touches: [new Touch({ identifier: 1, target: document.body, clientX: 5 })] }).touches[0].clientX"), "function,function,5");
        assert_eq!(js(&mut p, "try { new Touch({}); 'no throw' } catch (e) { e.name }"), "TypeError");
        assert_eq!(js(&mut p, "new TouchEvent('touchend').touches.length + ',' + Object.prototype.toString.call(new TouchEvent('x'))"), "0,[object TouchEvent]");
        let mut q = page(false);
        assert_eq!(js(&mut q, "typeof Touch + ',' + typeof TouchEvent + ',' + ('ontouchstart' in window)"), "undefined,undefined,false");
    });
}
