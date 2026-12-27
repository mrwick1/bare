//! A `var()` needs a name with `--`. Without it, the declaration is not valid, as in Chrome.
use crate::cascade::{Origin, RuleSet};
use crate::values::{Property, Value};

fn red(css: &str, style: &str) -> u8 {
    let mut doc = bare_html::tree::parse(&format!("<p style='{style}'>x</p>"));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, css, Origin::Author);
    let styles = rules.compute(&doc);
    let mut n = doc.root();
    while let Some(c) = doc.children(n).last() && styles.style(c).is_some() {
        n = c;
    }
    match styles.style(n).unwrap().value(Property::TextColor) {
        Value::Color(c) => c.r,
        v => panic!("{v:?}"),
    }
}

#[test]
fn a_custom_property_with_a_bad_var_keeps_the_earlier_one() {
    let css = |second: &str| format!("p {{ --y: rgb(9 9 9); --x: rgb(7 7 7); color: var(--x) }} p {{ --x: {second} }}");
    assert_eq!(red(&css("var(-y)"), ""), 7);
    assert_eq!(red(&css("var(y)"), ""), 7);
    assert_eq!(red(&css("var( --y )"), ""), 9);
    assert_eq!(red(&css("var(--none, var(--y))"), ""), 9);
    assert_eq!(red(&css("var(--y)"), "--x: var(-y)"), 9);
}
