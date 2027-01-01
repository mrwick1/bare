//! The names of a computed declaration by index: `getComputedStyle(e)[i]`, `for...of` and the spread.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

#[test]
fn an_index_gives_the_name_as_item_does() {
    let doc = "<!doctype html><style>:root{--a:1;--b:2}</style><p id=p>x";
    let mut b = Browser::new(tree::parse(doc), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let mut js = |src: &str| {
        let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        b.it.display(v)
    };
    js("var p = document.getElementById('p'), c = getComputedStyle(p), a = [...c], n = c.length; 1");
    assert_eq!(js("[a.length === n, a.every((x, i) => x === c.item(i) && x === c[i]), a.includes('color'), a.slice(-2)].join()"), "true,true,true,--a,--b");
    assert_eq!(js("[0 in c, n in c, c.hasOwnProperty(0), c[n], c[4294967287], c['-1'], Object.keys(c)[1] === '1', Array.from(c).length === n].join()"), "true,false,true,,,,true,true");
    assert_eq!(js("let t = ''; for (const x of c) if (x === 'color') t += x + c[x]; t"), "colorrgb(0, 0, 0)");
    // The names are of now, and each object has its own.
    assert_eq!(js("p.style.setProperty('--c', 3); var h = getComputedStyle(document.documentElement); [c.length - n, [...c].slice(-3), h[n - 1], h[n]].join()"), "1,--a,--b,--c,--b,");
    assert_eq!(js("p.remove(); [c.length, c[0], 0 in c, [...c].length].join()"), "0,,false,0");
    // A declaration is read-only.
    assert_eq!(js("let e = ''; try { (() => { 'use strict'; h[0] = 'x' })() } catch (x) { e = x.name } e + (h[0] === a[0])"), "TypeErrortrue");
}

#[test]
fn a_declaration_lives_and_dies_with_the_script_that_holds_it() {
    let mut b = Browser::new(tree::parse("<!doctype html><p id=p>x"), BrowserLimits::default(), EvalLimits { max_steps: 200_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    let v = b.run_script("var k = getComputedStyle(document.createElement('i')); for (let i = 0; i < 30000; i++) { const c = getComputedStyle(document.getElementById('p')); if (c[0] !== c.item(0)) throw i } k.length").expect("runs");
    assert_eq!(b.it.display(v), "0");
}
