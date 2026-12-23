//! `AnimationEvent` and `TransitionEvent` exist as constructors (CSS Animations, CSS Transitions). YouTube's app script reads
//! `AnimationEvent` and threw a `ReferenceError` without it.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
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
fn the_constructors_make_events() {
    assert_eq!(
        js("var e = new AnimationEvent('animationend', { animationName: 'spin', elapsedTime: 1.5, bubbles: true }); [e instanceof AnimationEvent, e instanceof Event, e.type, e.animationName, e.elapsedTime, e.pseudoElement, e.bubbles, String(e)].join()"),
        "true,true,animationend,spin,1.5,,true,[object AnimationEvent]"
    );
    assert_eq!(js("var t = new TransitionEvent('transitionend', { propertyName: 'opacity' }); [t instanceof TransitionEvent, t.propertyName, t.elapsedTime, t.bubbles].join()"), "true,opacity,0,false");
    assert_eq!(js("try { new AnimationEvent() } catch (e) { e.name }"), "TypeError");
    assert_eq!(js("try { AnimationEvent('x') } catch (e) { e.name }"), "TypeError");
}
