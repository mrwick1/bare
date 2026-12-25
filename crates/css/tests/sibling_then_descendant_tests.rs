//! A rule whose selector has a sibling combinator left of a descendant one (`p ~ div span`, `input:checked + div span`) applies. The
//! compound left of the `~` is a sibling of an ancestor, not an ancestor. Before, the ancestor filter asked for it among the ancestors and
//! dropped the rule for every element.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::values::Property;
use bare_html::{dom::NodeData, dom::NodeId, tree};

fn red(css: &str, html: &str) -> bool {
    let mut doc = tree::parse(&format!("<style>{css}</style>{html}"));
    let viewport = (100.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    fn span(doc: &bare_html::dom::Document, n: NodeId) -> Option<NodeId> {
        if matches!(doc.data(n), NodeData::Element { .. }) && doc.element_name(n) == "span" {
            return Some(n);
        }
        doc.children(n).find_map(|c| span(doc, c))
    }
    let c = styles.style(span(&doc, doc.root()).unwrap()).unwrap().color(Property::TextColor);
    (c.r, c.g, c.b) == (255, 0, 0)
}

#[test]
fn a_later_sibling_of_an_ancestor_matches() {
    assert!(red("p ~ div span { color: red }", "<p>a</p><div><span>b</span></div>"));
    assert!(red("p + div > span { color: red }", "<p>a</p><div><span>b</span></div>"));
    assert!(red("input:checked ~ div .t { color: red }", "<input type=checkbox checked><div><b><span class=t>b</span></b></div>"));
}

#[test]
fn a_sibling_that_is_missing_still_fails() {
    assert!(!red("p ~ div span { color: red }", "<div><span>b</span></div><p>a</p>"));
    assert!(!red("input:checked ~ div span { color: red }", "<input type=checkbox><div><span>b</span></div>"));
}
