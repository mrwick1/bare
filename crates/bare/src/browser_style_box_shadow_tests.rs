//! `box-shadow` (OFS-118): pages test it with `CSS.supports`, read it with `getComputedStyle` and set it on `style`.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn js(b: &mut Browser, src: &str) -> String {
    let v = b.run_script(src).expect("script");
    b.it.display(v)
}

fn browser(html: &str) -> Browser {
    Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

#[test]
fn box_shadow_is_supported_and_computed() {
    let mut b = browser("<!doctype html><style>#a { box-shadow: inset 0 0 0 4px red } #c { color: blue; box-shadow: 0 1px 2px, 0 0 0 1em rgba(0, 0, 0, 0.4) }</style><div id=a></div><div id=c></div><p id=p></p>");
    let supports = "['0 0 0 4px red', 'inset 0 0 0 4px red', 'red 1px 2px', '1px 2px 3px 4px #000, inset 0 0 1px', 'none', '1px', '1px 2px -3px', 'red', '1px 2px 3px 4px 5px', 'inset inset 1px 1px'].map(v => CSS.supports('box-shadow', v)).join()";
    assert_eq!(js(&mut b, supports), "true,true,true,true,true,false,false,false,false,false");
    let computed = "['a', 'c', 'p'].map(i => getComputedStyle(document.getElementById(i)).boxShadow).join('|')";
    assert_eq!(js(&mut b, computed), "rgb(255, 0, 0) 0px 0px 0px 4px inset|rgb(0, 0, 255) 0px 1px 2px 0px, rgba(0, 0, 0, 0.4) 0px 0px 0px 16px|none");
    assert_eq!(js(&mut b, "var d = document.getElementById('p'); d.style.boxShadow = '0 0 0 4px red'; getComputedStyle(d).boxShadow"), "rgb(255, 0, 0) 0px 0px 0px 4px");
    assert_eq!(js(&mut b, "d.style.boxShadow !== ''"), "true");
}
