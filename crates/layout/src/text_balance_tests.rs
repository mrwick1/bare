//! `text-wrap: balance` with boxes in the lines. The numbers are from Chrome 159.

use crate::block::tests::run;
use crate::fragment::Kind;
use bare_html::dom::NodeData;

/// The left edges of the `<a>` boxes.
fn places(html: &str) -> Vec<f32> {
    let (doc, layout) = run(html, "body { margin: 0; font: 10px/10px monospace } p { margin: 0; width: 200px; text-wrap: balance; text-align: center } a { display: inline-block; width: 40px; height: 12px }");
    layout.fragments.iter().filter(|f| f.kind == Kind::Box && matches!(doc.data(f.node), NodeData::Element { .. }) && doc.element_name(f.node) == "a").map(|f| f.rect.x).collect()
}

#[test]
fn boxes_are_spread_over_the_lines() {
    assert_eq!(places("<p><a></a><a></a><a></a><a></a><a></a><a></a></p>"), [40.0, 80.0, 120.0, 40.0, 80.0, 120.0]);
}
