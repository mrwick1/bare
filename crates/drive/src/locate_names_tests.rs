use crate::locate::{Cx, WALKS};
use bare_css::cascade::RuleSet;

/// The nodes that the walks visit that `n` labelled fields cost for all their names.
fn walks(kind: &str, n: usize) -> usize {
    let body: String = (0..n)
        .map(|i| match kind {
            "for" => format!("<label for=i{i}>F{i}</label><input id=i{i}>"),
            _ => format!("<span id=s{i}>N{i}</span><input aria-labelledby=s{i}>"),
        })
        .collect();
    let doc = bare_html::tree::parse(&format!("<!doctype html><body>{body}"));
    let styles = RuleSet::new((800.0, 600.0)).compute(&doc);
    let cx = Cx::new(&doc, &styles);
    let (mut inputs, mut stack) = (Vec::new(), vec![doc.root()]);
    while let Some(x) = stack.pop() {
        if cx.tag(x) == "input" {
            inputs.push(x);
        }
        stack.extend(doc.flat_children(x).collect::<Vec<_>>().into_iter().rev());
    }
    assert_eq!(inputs.len(), n);
    WALKS.with(|w| w.set(0));
    for (i, &x) in inputs.iter().enumerate() {
        assert_eq!(cx.name(x), format!("{}{i}", if kind == "for" { "F" } else { "N" }));
    }
    WALKS.with(|w| w.get())
}

#[test]
fn the_names_of_many_controls_walk_the_tree_a_fixed_number_of_times() {
    for kind in ["for", "lby"] {
        let (small, big) = (walks(kind, 20), walks(kind, 400));
        // 20 times the controls: one walk of the tree grows 20 times, one walk for each control grows 400 times.
        assert!(big < small * 30, "{kind}: {small} visits for 20 controls, {big} for 400");
    }
}
