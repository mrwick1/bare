//! The font size of `monospace` text. The numbers are what Chrome 159 gives for `getComputedStyle(el).fontSize` (2026-12-27).

use crate::cascade::{Origin, RuleSet, UA_CSS};
use crate::values::Property;
use bare_html::dom::Atom;

/// The font size of the element `x`.
fn size(html: &str) -> f32 {
    let mut doc = bare_html::tree::parse(html);
    let mut rules = RuleSet::new((1000.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let mut todo = vec![doc.root()];
    while let Some(n) = todo.pop() {
        if doc.attr(n, Atom::ID) == Some("x") {
            return styles.style(n).expect("a style").px(Property::FontSize);
        }
        todo.extend(doc.children(n));
    }
    panic!("no x in {html}")
}

#[test]
fn monospace_has_a_smaller_initial_size() {
    for (html, want) in [
        ("<code id=x>a", 13.0),
        ("<pre id=x>a", 13.0),
        ("<p style='font-size:20px'><code id=x>a", 20.0),
        ("<p style='font-size:20px'><kbd id=x style='font-size:1em'>a", 20.0),
        ("<p style='font-size:1.25rem'><code id=x>a", 20.0),
        ("<p style='font-size:calc(1em + 2px)'><code id=x>a", 18.0),
        ("<p style='font-size:3vw'><code id=x>a", 30.0),
        ("<p style='font-size:125%'><code id=x>a", 16.25),
        ("<p style='font-size:125%'><code id=x style='font-size:.875em'>a", 14.21875),
        ("<p style='font-size:larger'><code id=x>a", 15.6),
        ("<h1><code id=x>a", 26.0),
        ("<pre><span id=x style='font-family:Arial'>a", 16.0),
        ("<pre><span id=x style='font-size:2em'>a", 26.0),
        ("<pre><code id=x style='font-family:monospace,monospace'>a", 16.0),
        ("<p style='font-size:20px'><tt>a<b id=x style='font-size:50%;font-family:serif'>a", 10.0),
        ("<p style='font-size:initial'><code id=x>a", 13.0),
        ("<p style='font-size:large'><code id=x>a", 16.0),
        ("<code id=x style='font-size:medium'>a", 13.0),
        ("<code id=x style='font-size:small'>a", 12.0),
        ("<code id=x style='font-family:inherit'>a", 16.0),
        ("<p style='font-size:large' id=x>a", 18.0),
    ] {
        let got = size(html);
        assert!((got - want).abs() < 0.01, "{html}: {got}, Chrome {want}");
    }
}
