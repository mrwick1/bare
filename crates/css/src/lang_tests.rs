//! `:lang()`: the language of an element is the nearest `lang` attribute, on it or above it.
use crate::cascade::{Origin, RuleSet};
use crate::values::{Property, Value};

/// The red of each `<p>`, in tree order.
fn reds(css: &str, body: &str) -> Vec<u8> {
    let mut doc = bare_html::tree::parse(body);
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, css, Origin::Author);
    let styles = rules.compute(&doc);
    let (mut out, mut stack) = (Vec::new(), vec![doc.root()]);
    while let Some(n) = stack.pop() {
        if matches!(doc.data(n), bare_html::dom::NodeData::Element { .. }) && doc.element_name(n) == "p" {
            out.push(match styles.style(n).unwrap().value(Property::TextColor) {
                Value::Color(c) => c.r,
                v => panic!("{v:?}"),
            });
        }
        let at = stack.len();
        stack.extend(doc.children(n));
        stack[at..].reverse();
    }
    out
}

#[test]
fn the_nearest_lang_counts() {
    let body = "<html lang=en-IN><p>a<div lang=fr><p>b<div lang=EN><p>c</div></div><p lang>d";
    assert_eq!(reds("p:lang(en) { color: rgb(9 0 0) }", body), [9, 0, 9, 0]);
    assert_eq!(reds(":lang(en) p { color: rgb(9 0 0) }", body), [9, 9, 9, 9]);
    assert_eq!(reds("p:lang(de, \"fr\") { color: rgb(9 0 0) }", body), [0, 9, 0, 0]);
    assert_eq!(reds("p:not(:lang(en)) { color: rgb(9 0 0) }", body), [0, 9, 0, 9]);
    assert_eq!(reds("p:lang(e) { color: rgb(9 0 0) }", body), [0, 0, 0, 0]);
}

#[test]
fn it_counts_as_a_class() {
    let body = "<html lang=en><p class=a>a";
    assert_eq!(reds("p:lang(en) { color: rgb(9 0 0) } p { color: rgb(5 0 0) }", body), [9]);
    assert_eq!(reds("p:lang(en) { color: rgb(9 0 0) } p.a { color: rgb(5 0 0) }", body), [5]);
}

#[test]
fn the_nearest_dir_counts() {
    let body = "<p>a<div dir=rtl><p>b<div dir=ltr><p>c";
    assert_eq!(reds("p:dir(rtl) { color: rgb(9 0 0) }", body), [0, 9, 0]);
    assert_eq!(reds("p:dir(ltr) { color: rgb(9 0 0) }", body), [9, 0, 9]);
}

#[test]
fn a_standard_state_that_is_not_built_is_valid() {
    for state in ["popover-open", "modal", "fullscreen", "autofill", "user-invalid", "in-range", "-webkit-autofill"] {
        assert_eq!(reds(&format!("p, p:{state} {{ color: rgb(9 0 0) }}"), "<p>a"), [9], "{state}");
        assert_eq!(reds(&format!("p:{state} {{ color: rgb(9 0 0) }}"), "<p>a"), [0], "{state}");
    }
    assert_eq!(reds("p, p:nonsense { color: rgb(9 0 0) }", "<p>a"), [0]);
    assert_eq!(reds(":open p { color: rgb(9 0 0) }", "<details><p>a</details><details open><p>b</details>"), [0, 9]);
}
