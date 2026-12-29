//! `Styles::changes_of` compares each pair of an old and a new style once: it gives what `change_of` gives for each node.

use crate::cascade::{Change, Origin, RuleSet};
use bare_html::dom::Atom;
use bare_html::tree::parse;

#[test]
fn changes_of_many_nodes_are_the_changes_of_each() {
    // More pairs than the table has places, in turns: 200 widths, and four ways to change (nothing, a color, a move, a size) or to go.
    let rows: String = (0..1000).map(|i| format!("<p class=k{} style='width:{}px'>x</p>", i % 5, i * 7 % 200)).collect();
    let mut doc = parse(&format!("<body>{rows}"));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, ".on .k1{color:red}.on .k2{transform:translateX(3px)}.on .k3{height:9px}.on .k4{display:none}", Origin::Author);
    let mut styles = rules.compute_kept(&doc);
    let body = doc.children(doc.children(doc.root()).next().unwrap()).find(|&n| doc.element_name(n) == "body").unwrap();
    for class in ["on", "", "on"] {
        doc.set_attr(body, "class", class);
        let mut changed = Vec::new();
        assert!(rules.restyle(&doc, &mut styles, &[(body, true)], &mut changed));
        let all: Vec<_> = styles.changes_of(&changed).collect();
        assert_eq!(all, changed.iter().map(|&(n, old)| (n, styles.change_of(old, n))).collect::<Vec<_>>());
        for (class, change) in [("k1", Change::Paint), ("k2", Change::Move), ("k3", Change::Layout), ("k4", Change::Layout)] {
            assert_eq!(all.iter().filter(|c| doc.attr(c.0, Atom::CLASS) == Some(class) && c.1 == change).count(), 200, "{class}");
        }
    }
}
