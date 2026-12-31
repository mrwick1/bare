//! `getComputedStyle` of many elements that are not rendered, on a page with shadow trees.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn a_read_of_each_hidden_element_makes_one_cascade() {
    let body = "<meta name=a><link rel=x><meta name=b></head><style>.m{display:none;color:rgb(1, 2, 3)}.m b{width:7px}</style><x-a id=h><i id=s class=k>s</i></x-a><div class=m><b id=b>t</b><x-b id=g></x-b></div>";
    let mut b = Browser::new(tree::parse(&format!("<!doctype html><head>{body}")), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let mut js = |src: &str| {
        let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        (b.it.display(v), b.computed_stats().computes)
    };
    js("var id=i=>document.getElementById(i);for(const h of ['h','g']){const r=id(h).attachShadow({mode:'open'});r.innerHTML='<style>:host{height:5px}::slotted(i){opacity:0.5}b{color:rgb(4, 5, 6)}</style><b>x</b><slot></slot>'}1");
    let (_, first) = js("document.body.offsetHeight");
    let read = "[...document.querySelectorAll('*')].map(e=>getComputedStyle(e).display).filter(d=>d=='none').length";
    let (hidden, now) = js(read);
    assert!(hidden.parse::<u32>().unwrap() >= 6, "{hidden}");
    assert_eq!(now, first, "a hidden read styled the whole page");
    let (values, now) = js("let c=e=>getComputedStyle(e);[c(id('b')).width,c(id('b')).color,c(id('g')).height,c(id('g').shadowRoot.querySelector('b')).color,c(id('s')).opacity].join()");
    assert_eq!(values, "7px,rgb(1, 2, 3),5px,rgb(4, 5, 6),0.5");
    assert_eq!(now, first);
}
