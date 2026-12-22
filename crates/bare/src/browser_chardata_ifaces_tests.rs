//! `CDATASection` and `ProcessingInstruction` exist as interfaces (DOM Standard). YouTube's Shady DOM polyfill reads `window[name].prototype` of
//! both, with `Text` and `Comment`.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<!doctype html><html><body></body></html>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

#[test]
fn the_interfaces_exist_with_their_parents() {
    let r = js("[typeof CDATASection, typeof ProcessingInstruction, Object.getPrototypeOf(CDATASection.prototype) === Text.prototype, \
        Object.getPrototypeOf(ProcessingInstruction.prototype) === CharacterData.prototype, String(CDATASection.prototype), CDATASection.name].join()");
    assert_eq!(r, "function,function,true,true,[object CDATASection],CDATASection");
}

#[test]
fn the_shady_dom_loop_runs() {
    let r = js("['Text', 'Comment', 'CDATASection', 'ProcessingInstruction'].map(function (a) { var c = Object.create(window[a].prototype); \
        window[a].prototype.__p = c; return typeof c }).join()");
    assert_eq!(r, "object,object,object,object");
}

#[test]
fn the_constructors_are_illegal() {
    assert_eq!(js("try { new ProcessingInstruction() } catch (e) { e.name }"), "TypeError");
}
