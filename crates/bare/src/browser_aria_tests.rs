//! Tests of the ARIA attributes as properties of an element (`browser_aria.rs`).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<body><button id=b aria-pressed=false>x</button><svg id=s></svg></body>"), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    match b.run_script(&format!("var b = document.getElementById('b'), s = document.getElementById('s'); {src}")) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{src}: {e:?}"),
    }
}

#[test]
fn a_property_reads_and_writes_the_attribute() {
    assert_eq!(js("[b.ariaPressed, b.ariaLabel, b.role].join('|')"), "false||");
    assert_eq!(js("b.ariaLabel === null && b.role === null && 'ariaLabel' in b"), "true");
    // A write first, before any read of the name.
    assert_eq!(js("b.ariaPressed = 'true'; b.ariaValueNow = 5; b.role = 'switch'; s.ariaHidden = true; b.outerHTML + s.getAttribute('aria-hidden')"), "<button id=\"b\" aria-pressed=\"true\" aria-valuenow=\"5\" role=\"switch\">x</button>true");
    assert_eq!(js("b.ariaPressed = null; var a = b.hasAttribute('aria-pressed'); b.ariaLabel = ''; b.ariaHidden = undefined; [a, b.getAttribute('aria-label') === '', b.hasAttribute('aria-hidden')].join()"), "false,true,false");
}

#[test]
fn a_write_reaches_the_style_and_the_observer() {
    assert_eq!(js("var st = document.createElement('style'); st.textContent = '[aria-pressed=true]{width:70px;display:block}'; document.body.append(st); getComputedStyle(b).width; b.ariaPressed = 'true'; getComputedStyle(b).width"), "70px");
}

#[test]
fn a_name_that_is_no_aria_attribute_stays_undefined() {
    assert_eq!(js("[typeof b.ariaNothing, typeof b.ariapressed, typeof ({}).ariaPressed].join()"), "undefined,undefined,undefined");
    assert_eq!(js("try { Object.getOwnPropertyDescriptor(Element.prototype, 'ariaPressed').get.call({}); 'no' } catch (e) { e.name }"), "TypeError");
}
