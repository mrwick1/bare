//! A change of the page that is not in a sheet makes no new list of the sheets. `cascade_inner` checks in each test that the list is right.

use crate::browser::*;
use crate::browser_computed::SAME_SHEETS;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(html: &str) -> Browser {
    Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser")
}

/// The answer of `src`, and how many reads in it kept the list.
fn js(b: &mut Browser, src: &str) -> (String, u32) {
    let before = SAME_SHEETS.get();
    let v = b.run_script(src).expect("script");
    (b.it.display(v), SAME_SHEETS.get() - before)
}

const PAGE: &str = "<!doctype html><head><style id=s>.a{width:10px}</style><style>.b{width:20px}</style></head><div id=d><p id=x class=a>one</p></div>";

#[test]
fn only_a_change_of_a_sheet_makes_a_new_list() {
    let mut b = page(PAGE);
    assert_eq!(js(&mut b, "var x = document.getElementById('x'), d = document.getElementById('d'), s = document.getElementById('s'); x.offsetWidth"), ("10".into(), 0));
    let (w, same) = js(&mut b, "for (var i = 0; i < 20; i++) { x.className = i % 2 ? 'a' : 'b'; d.appendChild(document.createElement('i')); x.firstChild.data = 't' + i; x.offsetWidth } x.offsetWidth");
    assert_eq!(w, "10");
    assert!(same >= 20, "{same}");
    // Each way to change a sheet.
    for (change, width) in [
        ("s.firstChild.data = '.a{width:11px}'", "11"),
        ("s.firstChild.appendData('.a{width:12px}')", "12"),
        ("s.textContent = '.a{width:13px}'", "13"),
        ("s.append('.a{width:14px}')", "14"),
        ("s.media = 'print'; x.style.maxWidth = '15px'", "15"),
        ("s.removeAttribute('media')", "14"),
        ("s.sheet.insertRule('.a{width:9px!important}', 0)", "9"),
        ("s.sheet.cssRules[0].style.setProperty('width', '8px', 'important')", "8"),
        ("s.sheet.disabled = true; x.style.maxWidth = '7px'", "7"),
        ("s.sheet.disabled = false", "7"),
        ("x.style.maxWidth = ''; s.remove(); x.className = 'b'", "20"),
        ("document.head.append(s); x.className = 'a'; var c = new CSSStyleSheet(); c.replaceSync('.a{width:6px!important}'); document.adoptedStyleSheets = [c]", "6"),
        ("c.replaceSync('.a{width:5px!important}')", "5"),
        ("document.adoptedStyleSheets = []; s.textContent = '.a{width:4px}'", "4"),
    ] {
        assert_eq!(js(&mut b, &format!("{change}; x.offsetWidth")).0, width, "{change}");
    }
}

#[test]
fn a_sheet_that_goes_to_another_shadow_tree_at_the_same_place() {
    let mut b = page("<!doctype html><div id=h></div><div id=k></div>");
    let (w, _) = js(&mut b, "var [r, q] = ['h', 'k'].map((i) => { var t = document.getElementById(i).attachShadow({ mode: 'open' }); t.innerHTML = '<div><p class=a>x</p></div>'; return t; });\
        var w = document.createElement('div'); w.innerHTML = '<style>.a{width:10px}</style>'; r.append(w);\
        function both() { return [r, q].map((t) => t.querySelector('.a').offsetWidth == 10).join(); } var out = both(); q.append(w); out + ' ' + both()");
    assert_eq!(w, "true,false false,true");
}
