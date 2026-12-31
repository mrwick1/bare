//! Kept flex and grid items on a page with vertical text (`keep_items.rs`, `flow.rs`).

use crate::keep::tests::random;
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

const CSS: &str = ".a{margin:5px 0 2px 7px}.b{padding:3px 6px;border:1px solid}.c{height:40px}.f{position:relative;top:3px;left:1px}.g{position:absolute;top:2px}\
    .h{overflow:auto;height:30px}.i{display:inline-block}.j,.j2{display:flex}.k{display:flex;flex-direction:column}.k2{display:flex;flex-direction:column;height:200px}\
    .l{display:grid;grid-template-columns:auto auto}.l2{display:grid;grid-template-columns:1fr minmax(50px,2fr)}.m{height:50%}.m2{height:100%}.o{flex:1}\
    .o2{flex:1 1 0;min-width:0;min-height:0}.q{align-items:center}.r{display:table}.s{display:contents}.t{width:120px}.y{overflow:auto}\
    .v,.v2{writing-mode:vertical-rl}.v3{writing-mode:vertical-lr;height:90px}.v4{writing-mode:sideways-lr}.hz,.hz2{writing-mode:horizontal-tb}";
const CLASSES: [&str; 32] = [
    "a", "b", "c", "f", "g", "h", "i", "j", "j2", "k", "k2", "l", "l2", "m", "m2", "o", "o2", "q", "r", "s", "t", "y", "v", "v2", "v3", "v4", "hz", "hz2", "j", "k", "l", "o",
];

#[test]
fn a_kept_layout_with_vertical_text_equals_a_full_layout_after_random_changes() {
    let copied = random(CSS, &CLASSES, 1..13);
    assert!(copied > 5_000, "the layouts copied only {copied} fragments");
}

/// More seeds, to run by hand: `KEEP_SEEDS` from `KEEP_FROM`.
#[test]
fn random_changes_with_vertical_text_for_many_seeds() {
    let var = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let Some(seeds) = var("KEEP_SEEDS") else { return };
    let from = var("KEEP_FROM").unwrap_or(100);
    println!("{seeds} seeds from {from}: {} fragments copied", random(CSS, &CLASSES, from..from + seeds));
}

/// A table with vertical headers is one item of the page, and the text in the other one changes: the table is not laid out again.
#[test]
fn an_item_with_vertical_text_inside_is_kept() {
    let rows = "<tr><td>a <b>cell</b><td>one more".repeat(100);
    let html = format!("<!doctype html><body><div class=o><p>text</p><div><table><tr><th>name<th>last{rows}</table></div></div>");
    for css in [".o{display:flex}th{writing-mode:vertical-rl}", ".o{display:grid}th{writing-mode:vertical-lr}", ".o{display:grid;grid-template-columns:1fr 3fr}th{writing-mode:sideways-lr}"] {
        let mut doc = bare_html::tree::parse(&html);
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        rules.add(&mut doc, css, Origin::Author);
        let st = rules.compute(&mut doc);
        let mut layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, None, None);
        let mut all = vec![doc.root()];
        let mut k = 0;
        while !matches!(doc.data(all[k]), bare_html::dom::NodeData::Text(t) if doc.text(*t) == "text") {
            all.extend(doc.children(all[k]).collect::<Vec<_>>());
            k += 1;
        }
        let node = all[k];
        for words in ["other", "more words"] {
            doc.set_text(node, words);
            let mut dirty = vec![false; doc.len()];
            std::iter::successors(Some(node), |&n| doc.flat_parent(n)).for_each(|n| dirty[n.index()] = true);
            layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, layout.kept.take(), Some(&dirty));
            assert_eq!(layout.fragments, crate::layout(&doc, &st, (800.0, 600.0)).fragments, "{css}");
        }
        let (copied, all) = (layout.kept.as_ref().unwrap().reused(), layout.fragments.len());
        assert!(copied * 10 > all * 9, "{css}: {copied} of {all}");
    }
}
