//! Blocks after a float, or next to one, that come from the last layout (`keep.rs`).

use crate::keep::tests::random;

const CSS: &str = ".a{margin:5px 0}.b{padding:3px;border:1px solid}.c{height:40px}.e{float:left;width:50px;height:20px}.e2{float:right;width:90px;height:70px}.e3{float:left}\
    .e4{float:right;width:300px;height:30px;margin:4px;shape-outside:circle()}.p{clear:both}.p2{clear:left}.l{margin-top:-4px}.l2{margin-top:-60px}.l3{margin-bottom:-30px}\
    .l4{margin-left:-20px;position:relative;top:-9px}.t{overflow:hidden}.t2{overflow:auto;height:30px}.t3{contain:layout}.s{display:flow-root;width:60%}.w{text-wrap:balance;width:120px}\
    .j{display:flex}.i{display:inline-block;margin-top:-30px}.n{display:list-item;list-style:decimal inside}.v{display:inline;padding:9px}.g{position:absolute}.z{line-height:4px}.r{display:table}";
const CLASSES: [&str; 40] = [
    "a", "b", "c", "e", "e2", "e3", "e4", "p", "p2", "l", "l2", "l3", "l4", "t", "t2", "t3", "s", "w", "j", "i", "n", "v", "g", "z", "r", "a", "a", "a", "b", "b", "b", "w", "z", "a", "b", "a", "b", "a", "b", "l",
];

#[test]
fn a_kept_layout_with_floats_equals_a_full_layout_after_random_changes() {
    let copied = random(CSS, &CLASSES, 1..17);
    assert!(copied > 10_000, "the layouts copied only {copied} fragments");
}

/// The fragments that a layout copies when the last block of `html` changes.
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
fn blocks_below_a_float_are_kept() {
    let rows = "<p>some text</p>".repeat(100);
    let page = |float: &str, rows: &str| copied(&format!("<body>{float}<div>{rows}</div><p id=last>last"));
    let float = "<div style='float:left;width:50px;height:60px'></div>";
    let all = page("", &rows);
    assert!(all >= 200, "{all}");
    // The rows next to the float are laid out again, and the others are not.
    let some = page(float, &rows);
    assert!((180..all).contains(&some), "{some} of {all}");
    // A block with floats of its own does not see the ones outside.
    let own = page("<div style='float:left;width:50px;height:9999px'></div>", &"<div style='width:200px;overflow:hidden'>text</div>".repeat(100));
    assert_eq!(own, 0, "the width depends on the float");
    // A block that a negative margin moves up to the float.
    let up = page("<div style='float:left;width:50px;height:90px'></div>", "<div style='height:95px'></div><div><div style='height:1px'></div><p style='margin-top:-80px'>text</p></div>");
    assert!(up < 5, "{up}");
}

#[test]
fn a_block_that_reaches_up_to_a_new_float_is_laid_out_again() {
    use crate::block::tests::find;
    for (up, tall) in [("", 95), ("margin-top:-80px", 95), ("margin-top:-3px", 91), ("position:relative;top:-80px", 95), ("margin-bottom:-80px", 95)] {
        let mut doc = bare_html::tree::parse(&format!(
            "<style></style><body style='margin:0'><div id=f>f</div><div style='height:{tall}px'></div><div id=w><div style='height:1px'></div><div style='{up}'><p style='margin:0'>text</p>more</div><p>last</p></div>"
        ));
        let styles = |doc: &mut bare_html::dom::Document, css: &str| {
            let mut rules = bare_css::cascade::RuleSet::new((800.0, 600.0));
            rules.add(doc, bare_css::cascade::UA_CSS, bare_css::cascade::Origin::UserAgent);
            rules.add(doc, css, bare_css::cascade::Origin::Author);
            rules.compute(doc)
        };
        let before = styles(&mut doc, "#f { height: 0; overflow: hidden }");
        let after = styles(&mut doc, "#f { height: 92px; width: 50px; float: left; overflow: hidden }");
        let kept = crate::layout_kept(&doc, &before, (800.0, 600.0), u64::MAX, None, None).kept.take();
        let mut dirty = vec![false; doc.len()];
        let mut at = Some(find(&doc, "f"));
        while let Some(n) = at {
            dirty[n.index()] = true;
            at = doc.flat_parent(n);
        }
        let again = crate::layout_kept(&doc, &after, (800.0, 600.0), u64::MAX, kept, Some(&dirty));
        assert_eq!(again.fragments, crate::layout(&doc, &after, (800.0, 600.0)).fragments, "{up}");
    }
}
