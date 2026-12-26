//! `light-dark()`: the color follows `color-scheme` of the element.
use crate::cascade::{Origin, RuleSet, UA_CSS};
use crate::values::{Property, Value};

fn red(css: &str, p: Property) -> u8 {
    let mut doc = bare_html::tree::parse("<p>x</p>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, css, Origin::Author);
    let styles = rules.compute(&doc);
    let mut n = doc.root();
    while let Some(c) = doc.children(n).last() && styles.style(c).is_some() {
        n = c;
    }
    match styles.style(n).unwrap().value(p) {
        Value::Color(c) => c.r,
        v => panic!("{v:?}"),
    }
}

#[test]
fn the_side_follows_the_scheme() {
    const C: &str = "color: light-dark(rgb(1 1 1), rgb(2 2 2))";
    for (css, want) in [
        (format!("p {{ {C} }}"), 1),
        (format!("p {{ {C}; color-scheme: dark }}"), 2),
        (format!("html {{ color-scheme: dark }} p {{ {C} }}"), 2),
        (format!("html {{ color-scheme: dark }} p {{ {C}; color-scheme: light }}"), 1),
        (format!("p {{ {C}; color-scheme: light dark }}"), 1),
        ("p { color-scheme: dark; --c: light-dark(rgb(1 1 1), rgb(2 2 2)); color: var(--c) }".into(), 2),
        ("p { color-scheme: dark; color: light-dark(red, light-dark(red, rgb(3 3 3))) }".into(), 3),
        // One bad side makes the declaration not good.
        ("p { color: rgb(9 9 9); color: light-dark(red, 1px) }".into(), 9),
    ] {
        assert_eq!(red(&css, Property::TextColor), want, "{css}");
    }
}

#[test]
fn it_works_in_a_shorthand_and_in_a_rare_property() {
    assert_eq!(red("p { color-scheme: dark; border: 1px solid light-dark(rgb(1 1 1), rgb(2 2 2)) }", Property::BorderTopColor), 2);
    assert_eq!(red("p { color-scheme: dark; outline-color: light-dark(rgb(1 1 1), rgb(2 2 2)) }", Property::OutlineColor), 2);
}
