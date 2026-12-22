//! Quirks mode: a page with no doctype resets `text-align` on `table` (HTML standard, "Rendering", tables in quirks mode).

use crate::cascade::{Origin, RuleSet, UA_CSS};
use crate::values::{Property, Value};
use bare_html::dom::{Atom, Document, NodeId};
use bare_html::tree::parse;

fn find(doc: &Document, id: &str) -> NodeId {
    let mut stack = vec![doc.root()];
    while let Some(n) = stack.pop() {
        if doc.attr(n, Atom::ID) == Some(id) {
            return n;
        }
        stack.extend(doc.children(n));
    }
    panic!("no #{id}")
}

fn align(page: &str, id: &str) -> Value {
    let mut doc = parse(page);
    let mut rules = RuleSet::new((1000.0, 500.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let st = rules.compute(&doc);
    st.style(find(&doc, id)).unwrap().get(Property::TextAlign)
}

const TABLE: &str = "<center><table><tr><td id=c>x</td></tr></table><p id=p>y</p></center>";

#[test]
fn a_page_with_no_doctype_does_not_center_the_cells_of_a_table_in_center() {
    let plain = align("<p id=p>y</p>", "p");
    let center = align(&format!("<!DOCTYPE html>{TABLE}"), "p");
    assert_ne!(plain, center);
    assert_eq!(align(TABLE, "c"), plain, "quirks mode: the table resets text-align");
    assert_eq!(align(TABLE, "p"), center, "quirks mode: only the table resets it");
    assert_eq!(align(&format!("<!DOCTYPE html>{TABLE}"), "c"), center, "standards mode: the cell inherits it");
}

#[test]
fn a_style_of_the_page_beats_the_quirks_reset() {
    let center = align(&format!("<!DOCTYPE html>{TABLE}"), "p");
    assert_eq!(align(&TABLE.replace("<table>", "<table style=text-align:center>"), "c"), center);
}
