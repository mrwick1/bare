//! Absolute and fixed boxes that come from the last layout (`keep_items.rs`).

use crate::keep::tests::random;

const CSS: &str = ".a{position:absolute;top:2px;left:4px}.a2{position:absolute}.a3{position:absolute;inset:0}.a4{position:absolute;bottom:3px;right:5px;width:50%;height:40%}\
    .a5{position:absolute;inset:0;margin:auto;width:fit-content;height:fit-content}.a6{position:absolute;left:10%;max-width:70px;overflow:auto;max-height:30px}\
    .f{position:fixed;top:9px;left:9px}.f2{position:fixed}.f3{position:fixed;inset:10% 20%;overflow:auto}.r{position:relative}.r2{position:relative;top:4px;height:80px}\
    .t{transform:translateX(3px)}.j{display:flex}.g{display:grid;grid-template-columns:1fr 1fr}.o{overflow:auto;height:60px}.p{padding:3px;border:1px solid}.m{height:50%}\
    .i{display:inline}.i2{display:inline-block}.n{display:list-item;list-style:decimal inside}.e{float:left;width:50px}.w{text-wrap:balance;width:120px}.s{position:sticky;top:0}.c{columns:2}.q{aspect-ratio:2}";
const CLASSES: [&str; 36] = [
    "a", "a2", "a3", "a4", "a5", "a6", "f", "f2", "f3", "r", "r2", "t", "j", "g", "o", "p", "m", "i", "i2", "n", "e", "w", "s", "c", "q", "r", "r", "p", "p", "a", "a2", "a3", "j", "g", "r2", "f",
];

#[test]
fn a_kept_layout_with_absolute_boxes_equals_a_full_layout_after_random_changes() {
    let copied = random(CSS, &CLASSES, 1..17);
    assert!(copied > 10_000, "the layouts copied only {copied} fragments");
}

/// The fragments that a layout copies when the text of `#last` changes.
fn copied(html: &str) -> usize {
    use crate::block::tests::find;
    let mut doc = bare_html::tree::parse(html);
    let mut rules = bare_css::cascade::RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, bare_css::cascade::UA_CSS, bare_css::cascade::Origin::UserAgent);
    let styles = rules.compute(&doc);
    let kept = crate::layout_kept(&doc, &styles, (800.0, 600.0), u64::MAX, None, None).kept.take();
    let mut dirty = vec![false; doc.len()];
    let mut up = Some(find(&doc, "last"));
    while let Some(n) = up {
        dirty[n.index()] = true;
        up = doc.flat_parent(n);
    }
    let mut again = crate::layout_kept(&doc, &styles, (800.0, 600.0), u64::MAX, kept, Some(&dirty));
    assert_eq!(again.fragments, crate::layout(&doc, &styles, (800.0, 600.0)).fragments);
    again.kept.take().unwrap().reused()
}

#[test]
fn an_absolute_box_that_did_not_change_is_kept() {
    let rows = "<p>some text</p>".repeat(100);
    for at in ["position:absolute", "position:fixed;top:0", "position:absolute;inset:0"] {
        // In the window, and in a positioned block whose own text changes.
        let window = copied(&format!("<body><div style='{at}'>{rows}</div><p id=last>last"));
        assert!(window >= 200, "{at}: {window}");
        let inside = copied(&format!("<body><div style='position:relative;height:50px' id=last>last<div style='{at}'>{rows}</div></div>"));
        assert!(inside >= 200, "{at}: {inside}");
    }
    // A change in the box: the blocks inside that did not change are kept.
    let own = copied(&format!("<body><div style='position:absolute'>{rows}<p id=last>last</p></div>"));
    assert!(own >= 200, "{own}");
}
