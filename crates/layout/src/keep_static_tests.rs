//! Blocks with absolute and fixed boxes inside that come from the last layout (`keep.rs`).

use crate::keep::tests::random;
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::dom::NodeId;

const CSS: &str = ".a{margin:5px 0}.b{padding:3px;border:1px solid}.c{height:40px}.d{display:none}.e{float:left;width:50px;height:20px}\
    .f{position:relative;top:3px}.g{position:absolute}.g2{position:absolute;top:2px;right:4px}.g3{position:absolute;bottom:0;width:50%}.g4{position:absolute;inset:10% 5px;height:auto}\
    .h{overflow:auto;height:30px}.h2{overflow:hidden;position:relative}.i{display:inline-block}.j{display:flex}.l{display:grid;grid-template-columns:auto auto}.m{height:50%}\
    .n{display:list-item;list-style:decimal inside}.o{position:relative}.r{display:table}.t{text-align:center;width:120px}.u{position:fixed}.u2{position:fixed;left:10px;bottom:5%}\
    .v{display:inline;position:relative}.w{margin-top:-4px}.x{position:sticky;top:0}.y{overflow:auto;height:60px;position:relative}.z{columns:2}";
const CLASSES: [&str; 34] = [
    "a", "b", "c", "d", "e", "f", "g", "g", "g2", "g2", "g3", "g4", "h", "h2", "i", "j", "l", "m", "n", "o", "o", "r", "t", "u", "u2", "v", "w", "x", "y", "z", "a", "b", "g", "o",
];

#[test]
fn a_kept_layout_with_absolute_boxes_equals_a_full_layout_after_random_changes() {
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

#[test]
fn an_edit_next_to_blocks_with_absolute_boxes_uses_them() {
    // The absolute box belongs to its row, to a box around all rows, to the page, or to the window.
    for css in [".row{position:relative}.p{position:absolute}", ".all{position:relative}.p{position:absolute;right:0}", ".p{position:absolute}", ".p{position:fixed}"] {
        let rows: String = (0..100).map(|i| format!("<div class=row><p>row {i} <b>text</b><i class=p>badge</i></p><p>more</p></div>")).collect();
        let mut doc = bare_html::tree::parse(&format!("<!doctype html><body><div class=all>{rows}</div><div id=t>end</div>"));
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        rules.add(&mut doc, css, Origin::Author);
        let st = rules.compute(&doc);
        let mut layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, None, None);
        let mut all: Vec<NodeId> = vec![doc.root()];
        let mut k = 0;
        while k < all.len() {
            all.extend(doc.children(all[k]).collect::<Vec<_>>());
            k += 1;
        }
        let find = |what: &str| *all.iter().find(|&&n| matches!(doc.data(n), bare_html::dom::NodeData::Text(t) if doc.text(*t).starts_with(what))).expect("a text");
        for text in [find("end"), find("row 50")] {
            for step in 1..4 {
                doc.set_text(text, &"word ".repeat(step * 40));
                let mut dirty = vec![false; doc.len()];
                let mut up = Some(text);
                while let Some(n) = up {
                    dirty[n.index()] = true;
                    up = doc.flat_parent(n);
                }
                let kept = layout.kept.take();
                layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, kept, Some(&dirty));
                assert_eq!(layout.fragments, crate::layout(&doc, &st, (800.0, 600.0)).fragments, "{css}");
                let (reused, len) = (layout.kept.as_ref().unwrap().reused(), layout.fragments.len());
                assert!(reused * 10 > len * 6, "{css}: {reused} of {len}");
            }
        }
    }
}

/// The place of a box in columns can be out of its positioned parent. A box that waits before the parent must not make it place the box again.
#[test]
fn a_box_that_waits_does_not_place_the_boxes_of_the_next_block_again() {
    let page = |before: &str| {
        let mut doc = bare_html::tree::parse(&format!("<!doctype html><body>{before}<div class=o><div class=z><li class=o><div class=e>a b c d e f g h<div class=g>x</div></div></li></div></div>"));
        let mut rules = RuleSet::new((800.0, 600.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        rules.add(&mut doc, ".o{position:relative}.z{columns:2}.e{float:left;width:20px;height:20px}.g{position:absolute}.u{position:fixed}", Origin::Author);
        let st = rules.compute(&doc);
        crate::dump(&doc, &crate::layout(&doc, &st, (800.0, 600.0))).matches("\"x\"").count()
    };
    assert_eq!((page(""), page("<i class=u>y</i>")), (1, 1));
}

/// A flex item in columns: its blocks are cut, so an edit in the item cannot take them from the last layout.
#[test]
fn an_edit_in_an_item_that_columns_cut() {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body><div class=z><div class=j><div><div>{}</div><p id=t>end</p></div></div></div>", "row<br>".repeat(30)));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, ".z{columns:2}.j{display:flex}", Origin::Author);
    let st = rules.compute(&doc);
    let mut layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, None, None);
    let mut text = doc.root();
    while let Some(n) = doc.last_child(text) {
        text = n;
    }
    for step in 1..4 {
        doc.set_text(text, &"word ".repeat(step * 40));
        let mut dirty = vec![false; doc.len()];
        for n in std::iter::successors(Some(text), |&n| doc.flat_parent(n)) {
            dirty[n.index()] = true;
        }
        let kept = layout.kept.take();
        layout = crate::layout_kept(&doc, &st, (800.0, 600.0), u64::MAX, kept, Some(&dirty));
        assert_eq!(crate::dump(&doc, &layout), crate::dump(&doc, &crate::layout(&doc, &st, (800.0, 600.0))), "{step}");
    }
}
