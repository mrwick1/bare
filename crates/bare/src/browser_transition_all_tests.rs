//! `transition: all`: only the properties that changed start a transition, also the second half of a `transform` and a value with a `calc()`.

use crate::browser::*;
use crate::eng_new::Peek;

#[test]
fn all_starts_what_changed() {
    let page = "<!doctype html><style>div { position: relative; left: 0; width: 100px; transition: all .1s } #c { transition: opacity 2s, all .1s }</style><div id=a></div><div id=b></div><div id=c></div>";
    let mut b = Browser::new(bare_html::tree::parse(page), Default::default(), Default::default(), Default::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    let mut step = |src: &str| {
        b.run_script(src).expect("no limit");
        b.advance_time(200.0, 1000).expect("no limit");
        let v = b.run_script("var s = log.sort().join(' '); log.length = 0; s").expect("no limit");
        b.it.display(v)
    };
    step("var log = [], $ = i => document.getElementById(i); for (const i of 'abc') $(i).addEventListener('transitionrun', e => log.push(i + ':' + e.propertyName)); document.body.offsetWidth");
    assert_eq!(step("$('a').style.opacity = .5; $('b').style.transform = 'translateY(9px)'"), "a:opacity b:transform");
    assert_eq!(step("$('a').style.transform = 'translate(3px, 4px)'; $('b').style.left = '7px'"), "a:transform b:left");
    assert_eq!(step("$('a').style.marginTop = '3px'; $('b').style.width = 'calc(50% + 1px)'; $('c').style.opacity = 0"), "a:margin-top b:width c:opacity");
    // Nothing that shows changed.
    assert_eq!(step("$('a').title = 'x'; $('b').style.cursor = 'pointer'; $('c').className = 'n'"), "");
    // It goes on from a running one, and a stop of it is seen.
    assert_eq!(step("$('a').style.opacity = 1; $('c').style.opacity = 1; $('c').style.left = '1px'"), "a:opacity c:left c:opacity");
}
