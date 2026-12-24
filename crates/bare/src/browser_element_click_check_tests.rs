//! Tests of `click()` from a script on a checkbox or a radio (HTML "legacy-pre-activation behavior"). A component library (Base UI)
//! draws its own radio and calls `click()` on a hidden native input. Chrome checks the input, then fires `input` and `change`.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn page(body: &str) -> Browser {
    let mut b = Browser::new(tree::parse(&format!("<!doctype html><body>{body}</body>")), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => format!("{e:?}"),
    }
}

const LOG: &str = "var $ = function (id) { return document.getElementById(id) }, a = $('a'), b = $('b'), c = $('c'), r = $('r'), i = $('i'); var log = []; ['click', 'input', 'change'].forEach(function (t) { document.addEventListener(t, function (e) { log.push(t + ':' + e.target.id + ':' + e.target.checked + ':' + e.isTrusted) }) });";

#[test]
fn click_checks_a_radio_and_unchecks_its_group() {
    let mut b = page("<input id=a type=radio name=p checked><input id=b type=radio name=p>");
    js(&mut b, LOG);
    // Chrome: the radio is checked when the click event runs; `input` and `change` are trusted, the click is not.
    assert_eq!(js(&mut b, "b.click(); [a.checked, b.checked].join() + '|' + log.join()"), "false,true|click:b:true:false,input:b:true:true,change:b:true:true");
    // A second click on a checked radio changes nothing: no `input`, no `change`.
    assert_eq!(js(&mut b, "log = []; b.click(); b.checked + '|' + log.join()"), "true|click:b:true:false");
}

#[test]
fn click_toggles_a_checkbox() {
    let mut b = page("<input id=c type=checkbox>");
    js(&mut b, LOG);
    assert_eq!(js(&mut b, "c.click(); c.checked + '|' + log.join()"), "true|click:c:true:false,input:c:true:true,change:c:true:true");
    assert_eq!(js(&mut b, "log = []; c.click(); c.checked + '|' + log.join()"), "false|click:c:false:false,input:c:false:true,change:c:false:true");
}

#[test]
fn a_canceled_click_puts_the_state_back() {
    let mut b = page("<input id=a type=radio name=p checked><input id=b type=radio name=p><input id=c type=checkbox>");
    js(&mut b, LOG);
    js(&mut b, "var n = 0; document.addEventListener('click', function (e) { e.preventDefault() }); document.addEventListener('change', function () { n++ })");
    assert_eq!(js(&mut b, "b.click(); c.click(); [a.checked, b.checked, c.checked, n].join()"), "true,false,false,0");
}

#[test]
fn a_drawn_radio_that_clicks_its_hidden_input_becomes_checked() {
    // As Base UI: the visible radio is a span; its click handler clicks the native input, and the input's `change` sets `aria-checked`.
    let mut b = page(
        "<span id=r role=radio aria-checked=false>A<input id=i type=radio name=p hidden></span>");
    js(&mut b, LOG);
    js(&mut b, "i.addEventListener('change', function () { r.setAttribute('aria-checked', String(i.checked)) }); r.addEventListener('click', function (e) { if (e.target !== i) i.click() })");
    assert_eq!(js(&mut b, "r.click(); r.getAttribute('aria-checked') + ',' + i.checked"), "true,true");
}
