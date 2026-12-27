//! `light-dark()` in a shorthand of a `style`: the longhands have no text of their own, as with `var()`.

use crate::eng_new::Peek;

#[test]
fn a_shorthand_with_light_dark_works_from_a_script() {
    let doc = bare_html::tree::parse("<!doctype html><body style='color-scheme:dark'><div id=a></div></body>");
    let mut b = crate::browser::Browser::new(doc, Default::default(), Default::default(), Default::default()).unwrap();
    let v = b.run_script("var a = document.getElementById('a'); a.style.background = 'light-dark(rgb(1, 1, 1), rgb(2, 2, 2))'; [a.style.background, a.style.backgroundColor, getComputedStyle(a).backgroundColor].join('|')").unwrap();
    assert_eq!(b.it.display(v), "light-dark(rgb(1, 1, 1), rgb(2, 2, 2))||rgb(2, 2, 2)");
}
