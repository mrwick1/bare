//! Flex and grid items that come from the last layout (`keep_items.rs`).

use crate::keep::tests::random;
use bare_css::cascade::{Origin, RuleSet, Styles, UA_CSS};
use bare_html::dom::{Document, NodeId};

const CSS: &str = ".a{margin:5px 0}.b{padding:3px;border:1px solid}.c{height:40px}.d{display:none}.e{float:left;width:50px;height:20px}\
    .f{position:relative;top:3px}.g{position:absolute;top:2px}.h{overflow:auto;height:30px}.i{display:inline-block}.j,.j2,.j3{display:flex}\
    .k{display:flex;flex-direction:column}.k2{display:flex;flex-direction:column;height:200px}.l{display:grid;grid-template-columns:auto auto}\
    .l2{display:grid;grid-template-columns:1fr minmax(50px,2fr);grid-auto-rows:min-content}.m{height:50%}.m2{height:100%}.n{display:list-item;list-style:decimal inside}\
    .o{flex:1}.o2{flex:1 1 0;min-width:0;min-height:0}.p{flex-wrap:wrap}.q{align-items:center}.r{display:table}.s{display:contents}.t{width:120px}\
    .u{position:fixed;left:10px}.v{display:inline-flex}.w{aspect-ratio:2}.x{grid-column:1/-1}.y{overflow:auto}.z{width:30%;min-height:20%}\
    .sg{display:grid;grid-template-columns:subgrid;grid-column:1/-1}";
const CLASSES: [&str; 37] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "j2", "j3", "k", "k2", "l", "l2", "m", "m2", "n", "o", "o2", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z", "sg", "j", "k", "l", "o",
];

#[test]
fn a_kept_layout_of_flex_and_grid_equals_a_full_layout_after_random_changes() {
    let copied = random(CSS, &CLASSES, 1..13);
    assert!(copied > 10_000, "the layouts copied only {copied} fragments");
}

/// More seeds, to run by hand: `KEEP_SEEDS` from `KEEP_FROM`.
#[test]
fn random_changes_for_many_seeds() {
    let var = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let Some(seeds) = var("KEEP_SEEDS") else { return };
    let from = var("KEEP_FROM").unwrap_or(100);
    println!("{seeds} seeds from {from}: {} fragments copied", random(CSS, &CLASSES, from..from + seeds));
}

fn styles(doc: &mut Document, css: &str) -> Styles {
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(doc, UA_CSS, Origin::UserAgent);
    rules.add(doc, css, Origin::Author);
    rules.compute(doc)
}

/// 100 rows in an item of `css`, then five edits of a text in one row. Gives how many of the fragments the last layout copied, and all.
fn edited(css: &str, inner: (&str, &str)) -> (usize, usize) {
    let rows: String = (0..100).map(|i| format!("<div>row {i} <b>text</b></div>")).collect();
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body><div class=o>{}<div class=i>{rows}</div>{}<div>side</div></div>", inner.0, inner.1));
    let st = styles(&mut doc, css);
    let mut layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, None, None);
    let mut all: Vec<NodeId> = vec![doc.root()];
    let mut k = 0;
    while k < all.len() {
        all.extend(doc.children(all[k]).collect::<Vec<_>>());
        k += 1;
    }
    let text = *all.iter().filter(|&&n| matches!(doc.data(n), bare_html::dom::NodeData::Text(t) if doc.text(*t).starts_with("row 50"))).last().expect("row 50");
    for step in 1..6 {
        doc.set_text(text, &"word ".repeat(step * 40));
        let mut dirty = vec![false; doc.len()];
        let mut up = Some(text);
        while let Some(n) = up {
            dirty[n.index()] = true;
            up = doc.flat_parent(n);
        }
        let kept = layout.kept.take();
        layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, kept, Some(&dirty));
        assert_eq!(layout.fragments, crate::layout(&doc, &st, (800.0, 600.0)).fragments);
    }
    (layout.kept.as_ref().unwrap().reused(), layout.fragments.len())
}

#[test]
fn an_edit_inside_an_item_uses_the_rest_of_the_item() {
    for css in [
        ".o{display:flex}",
        ".o{display:flex;flex-direction:column}",
        ".o{display:grid}",
        ".o{display:grid;grid-template-columns:3fr 1fr}",
        // The rows are the items.
        ".i{display:flex;flex-direction:column}",
        ".i{display:grid}",
        ".o,.i{display:flex}.i{flex-wrap:wrap}",
    ] {
        for inner in [("", ""), ("<div><div>", "</div></div>")] {
            let (copied, all) = edited(css, inner);
            assert!(copied * 10 > all * 9, "{css} {inner:?}: {copied} of {all}");
        }
    }
}

/// An item goes back to a width that it had before, so its fragments are older than what its blocks wrote. Then it changes: its blocks must not take
/// these fragments for their last ones, as an item and as a block.
#[test]
fn an_item_that_was_put_back_gives_no_old_fragments_to_its_blocks() {
    let css = "body{margin:0}.f{display:flex}.w3{width:300px}.w5{width:500px}.x{flex:1;min-width:0}.pad{padding-bottom:9px}";
    let html = format!("<!doctype html><body><div class='f w3'><section class=x><p>{}</p><i>a</i></section></div>", "word ".repeat(60));
    for last in ["f w5", "w5"] {
        let mut doc = bare_html::tree::parse(&html);
        let class = bare_html::dom::Atom::CLASS;
        let find = |doc: &Document, c: &str| {
            let mut all = vec![doc.root()];
            let mut k = 0;
            while all.get(k).is_some_and(|&n| doc.attr(n, class) != Some(c)) {
                all.extend(doc.children(all[k]).collect::<Vec<_>>());
                k += 1;
            }
            all[k]
        };
        let (outer, item) = (find(&doc, "f w3"), find(&doc, "x"));
        let mut st = styles(&mut doc, css);
        let mut layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, None, None);
        for (o, x) in [("f w3 y", "x"), ("f w5", "x"), ("f w3", "x"), (last, "x pad")] {
            let mut dirty = vec![false; doc.len()];
            for (n, c) in [(outer, o), (item, x)] {
                if doc.attr(n, class) != Some(c) {
                    doc.set_attr(n, "class", c);
                    std::iter::successors(Some(n), |&n| doc.flat_parent(n)).for_each(|n| dirty[n.index()] = true);
                }
            }
            st = styles(&mut doc, css);
            layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, layout.kept.take(), Some(&dirty));
            assert_eq!(crate::dump(&doc, &layout), crate::dump(&doc, &crate::layout(&doc, &st, (800.0, 600.0))), "{o} {x}");
        }
    }
}
