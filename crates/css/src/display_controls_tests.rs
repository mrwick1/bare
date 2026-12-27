//! `display: inline` on a control. The values are what Chrome 159 gives for `getComputedStyle(el).display` (2026-12-27).

use crate::cascade::{Origin, RuleSet, UA_CSS};
use crate::values::{Keyword, Property, Value};
use bare_html::dom::Atom;

fn display(html: &str) -> Value {
    let mut doc = bare_html::tree::parse(html);
    let mut rules = RuleSet::new((1000.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, ".i { display: inline } .b { display: block }", Origin::Author);
    let styles = rules.compute(&doc);
    let mut todo = vec![doc.root()];
    while let Some(n) = todo.pop() {
        if doc.attr(n, Atom::ID) == Some("x") {
            return styles.style(n).expect("a style").get(Property::Display);
        }
        todo.extend(doc.children(n));
    }
    panic!("no x in {html}")
}

#[test]
fn an_inline_control_stays_one_unit() {
    for tag in ["input", "input type=checkbox", "button", "select", "textarea"] {
        assert_eq!(display(&format!("<{tag} id=x class=i>")), Value::Keyword(Keyword::InlineBlock), "{tag}");
        assert_eq!(display(&format!("<{tag} id=x style='display:inline'>")), Value::Keyword(Keyword::InlineBlock), "{tag}");
    }
    assert_eq!(display("<input id=x class=b>"), Value::Keyword(Keyword::Block));
    assert_eq!(display("<div id=x class=i>"), Value::Keyword(Keyword::Inline));
}
