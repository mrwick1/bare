//! Which observers a delivery of `MutationObserver` visits, and in which order. The orders are those of headless Chrome 155.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page() -> Browser {
    let doc = tree::parse("<!doctype html><body><div id=a></div><div id=b></div><div id=c><p><i></i></p></div></body>");
    let mut b = Browser::new(doc, BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    run(&mut b, "var [a, b, c] = ['a', 'b', 'c'].map(i => document.getElementById(i)), L = [], at = { attributes: true }, tree = { childList: true, subtree: true };
        var mk = (n, f) => new MutationObserver(r => { L.push(n + r.length); f && f() });");
    b
}

/// Run a script and the microtasks after it. Gives the calls since the last time.
fn run(b: &mut Browser, src: &str) -> String {
    b.run_script(src).unwrap_or_else(|_| panic!("the script fails: {src}"));
    b.drain().unwrap();
    let v = b.run_script("typeof L == 'undefined' ? '' : L.splice(0).join(' ')").unwrap();
    b.it.display(v)
}

#[test]
fn a_record_made_by_a_callback_waits_for_the_next_delivery() {
    let mut b = page();
    // `first` is made first. The callback of `A` changes `b` and queues a promise.
    let out = run(&mut b, "var first = mk('first'), A = mk('A', () => { Promise.resolve().then(() => L.push('p')); b.lang = 'x' }), last = mk('last');
        A.observe(a, at); last.observe(b, at); first.observe(b, at); a.lang = '1'");
    assert_eq!(out, "A1 p first1 last1");
    // `last` has a record already: it gets the second one in the same call.
    assert_eq!(run(&mut b, "b.lang = '2'; a.lang = '2'"), "first1 A1 last2 p first1");
}

#[test]
fn an_observer_that_a_callback_disconnects_is_not_called() {
    let mut b = page();
    let out = run(&mut b, "var A = mk('A', () => B.disconnect()), B = mk('B'); B.observe(a, at); A.observe(a, at); a.lang = '1'");
    assert_eq!(out, "A1");
    assert_eq!(run(&mut b, "B.observe(a, at); A.disconnect(); a.lang = '2'"), "B1");
}

#[test]
fn a_removed_subtree_is_watched_until_the_delivery() {
    let mut b = page();
    let out = run(&mut b, "var D = mk('D'); D.observe(document, tree); var p = c.firstChild; p.remove(); p.firstChild.append('t');
        Promise.resolve().then(() => { L.push('q'); p.append('u') })");
    assert_eq!(out, "D2 q");
    assert_eq!(run(&mut b, "p.append('v')"), "");
    // A second `observe` of the same node ends the watch of what was removed below it.
    assert_eq!(run(&mut b, "p = document.createElement('p'); c.append(p); p.remove(); D.observe(document, tree); p.append('w')"), "D2");
    // One that came from another registration goes on.
    assert_eq!(run(&mut b, "D.observe(c, tree); p = document.createElement('p'); c.append(p); p.remove(); D.observe(c, tree); p.append('w')"), "D3");
    assert_eq!(run(&mut b, "p = document.createElement('p'); c.append(p); p.remove(); D.disconnect(); p.append('z'); D.observe(c, { childList: true }); c.append('k')"), "D1");
}

/// Each of these steps once walked all registrations for each observer: 16,000 x 16,000 for the last line.
#[test]
fn many_observers_of_one_element_each() {
    let mut b = page();
    run(&mut b, "var k = []; for (var i = 0; i < 16000; i++) { var e = document.createElement('i'); c.append(e); var m = new MutationObserver(() => L.push('x')); m.observe(e, at); k.push(m) }
        var D = mk('D'); D.observe(document, tree)");
    for _ in 0..50 {
        assert_eq!(run(&mut b, "c.firstChild.remove(); c.append('t')"), "D2");
    }
    assert_eq!(run(&mut b, "c.lastElementChild.lang = 'x'"), "x");
    assert_eq!(run(&mut b, "for (const m of k) m.disconnect(); c.lastElementChild.lang = 'y'; c.append('t')"), "D1");
}
