//! `Styles::texts`: what the `content` values read is kept from the cascade, also for a style that a later change makes.

use crate::browser::Browser;
use crate::eng_new::Peek;

#[test]
fn a_content_that_a_later_change_brings_is_known() {
    let page = "<!doctype html><style>body { counter-reset: n } span { font: 16px monospace } .a::after { content: attr(data-x) } .c { counter-increment: n } .q::after { content: counter(n) }</style>
        <p><span id=s data-x=abc>.</span></p><p id=box><b id=one></b></p><p><span id=n>.</span></p>";
    let mut b = Browser::new(bare_html::tree::parse(page), Default::default(), Default::default(), Default::default()).unwrap();
    let v = b
        .run_script(
            "var s = document.getElementById('s'), n = document.getElementById('n'), one = document.getElementById('one'), w = s.offsetWidth, out = [];
            function chars(e) { return Math.round(e.offsetWidth / w); }
            out.push(chars(s), chars(n));
            s.className = 'a'; out.push(chars(s));
            s.setAttribute('data-x', 'abcdefg'); out.push(chars(s));
            n.className = 'q'; out.push(chars(n));
            one.className = 'c'; one.style.counterIncrement = 'n 1000'; out.push(chars(n));
            s.className = ''; s.setAttribute('data-x', 'ab'); out.push(chars(s));
            s.className = 'a'; out.push(chars(s));
            out.join(' ')",
        )
        .expect("no limit");
    assert_eq!(b.it.display(v), "1 1 4 8 2 5 1 3");
}
