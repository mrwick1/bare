//! `getComputedStyle().fontFamily` writes the list of names as Chrome 159 does (headless `--dump-dom`, 2026-12-26).
use crate::browser::{Browser, BrowserLimits};
use crate::eng_new::Peek;

fn run(b: &mut Browser, source: &str, expected: &str) {
    let v = b.run_script(source).expect(source);
    assert_eq!(b.it.display(v), expected, "{source}");
}

fn browser(html: &str) -> Browser {
    Browser::new(bare_html::tree::parse(html), BrowserLimits::default(), Default::default(), Default::default()).unwrap()
}

#[test]
fn computed_font_family_is_the_list() {
    let mut b = browser("<html><body><div id=a style=\"font-family: Foo, 'Bar Baz', monospace\"><b id=c>x</b></div><p id=p style='font-family: monospace'>y</p><i id=i style='font-family: Arial, inherit'>z</i></body></html>");
    run(&mut b, "var a = document.getElementById('a'); getComputedStyle(a).fontFamily", "Foo, \"Bar Baz\", monospace");
    run(&mut b, "getComputedStyle(document.getElementById('c')).fontFamily", "Foo, \"Bar Baz\", monospace");
    run(&mut b, "getComputedStyle(document.getElementById('p')).fontFamily", "monospace");
    run(&mut b, "getComputedStyle(document.getElementById('i')).fontFamily", "\"Times New Roman\"");
    run(&mut b, "a.style.cssText = 'font: italic bold 12px/2 Verdana, serif'; getComputedStyle(a).fontFamily + '|' + getComputedStyle(a).font", "Verdana, serif|italic 700 12px / 24px Verdana, serif");
}
