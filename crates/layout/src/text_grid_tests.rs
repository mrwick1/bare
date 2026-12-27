//! The 1/64 px grid of Chrome: where each piece of text starts and ends. Chrome 159 gave the expected numbers, with the same fonts.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

const PAGE: &str = "\
    <p><span id=a>strings</span><b id=b>to be</b><i id=c>searched</i> <u id=d>can</u></p>\
    <p style='text-align:center'><span id=e>strings</span></p>\
    <p style='font-size:13.7px;letter-spacing:.1px'><span id=f>strings</span></p>\
    <p style='float:left' id=g>shrinks <b>to</b> fit</p>\
    <p id=h style='width:33.33%'></p><p id=i style='clear:both;width:7.77em'></p>";

#[test]
fn text_and_lengths_are_on_the_grid_of_chrome() {
    let mut doc = parse(PAGE);
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body { margin: 0; width: 600px; font: 13px sans-serif }", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = crate::layout(&doc, &styles, (800.0, 600.0));
    // The x and the width of each element, in 1/64 px.
    for (id, x, w) in [
        ("a", 0.0, 2682.0),
        ("b", 2682.0, 2120.0),
        ("c", 4802.0, 3573.0),
        // After a space, which is a text of its own.
        ("d", 8592.0, 1381.0),
        ("e", 17859.0, 2682.0),
        ("f", 0.0, 2869.0),
        // As wide as its text, which stays on one line.
        ("g", 0.0, 4945.0),
        ("h", 0.0, 12798.0),
        ("i", 0.0, 6464.0),
    ] {
        let node = crate::block::tests::find(&doc, id);
        // A plain inline box has no fragment: its text has the same place.
        let r = layout.fragments.iter().find(|f| f.node == node || doc.parent(f.node) == Some(node)).unwrap().rect;
        assert_eq!((r.x * 64.0, r.w * 64.0), (x, w), "{id}");
    }
    let node = crate::block::tests::find(&doc, "g");
    let g = layout.fragments.iter().find(|f| f.node == node).unwrap().rect;
    assert_eq!(g.h, 18.0, "one line");
}
