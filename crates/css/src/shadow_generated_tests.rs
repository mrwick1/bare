//! `::before` and `::after` rules of a shadow tree.

use crate::selector::{AFTER, BEFORE};
use crate::shadow_tests::{find, page};
use crate::values::{Length, Property, Value};

#[test]
fn a_shadow_sheet_makes_the_boxes_of_its_tree_and_of_its_host() {
    let (doc, st) = page(
        "",
        "<p id=in>i</p>",
        "p::before { content: 'doc'; width: 1px } #h::after { content: 'doc' }",
        "p::before { content: 'in'; width: 2px } :host::before { content: 'host' } :host::after { content: 'host'; width: 3px }",
    );
    let width = |id: &str, which| st.generated(find(&doc, id), which).map(|s| s.get(Property::Width));
    let px = |v| Some(Value::Length(Length::Px(v)));
    assert_eq!(width("in", BEFORE), px(2.0), "the rule of the document does not reach in");
    assert_eq!(width("out", BEFORE), px(1.0), "the rule of the shadow tree does not reach out");
    assert!(width("h", BEFORE).is_some());
    assert_eq!(width("h", AFTER), px(3.0));
    let after = st.generated(find(&doc, "h"), AFTER).unwrap();
    assert_eq!(crate::content::serialize(after.picture(Property::Content)), "\"doc\"", "the document wins over `:host`");
}

#[test]
fn a_rule_for_a_box_only_in_a_shadow_tree() {
    let (doc, st) = page("", "<p id=in class=a>i</p>", "", ".a:before { content: 'x' }");
    assert!(st.generated(find(&doc, "in"), BEFORE).is_some());
    assert!(st.generated(find(&doc, "out"), BEFORE).is_none());
}
