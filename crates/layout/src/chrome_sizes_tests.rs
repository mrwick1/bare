//! The sizes of pictures, scrollbars and bold text, in a body of 400 px. The numbers come from Chrome.

use crate::block::tests::{find, rect};
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The size of a picture of 120 by 60 with the style `own` in a `div` with the style `around`.
pub(crate) fn picture(around: &str, own: &str) -> (f32, f32) {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><div style='{around}'><img id=x style='{own}'></div>"));
    let node = find(&doc, "x");
    doc.set_image(node, Some((120, 60, vec![0; 7200].into())));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body { margin: 0; width: 400px }", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = crate::layout(&doc, &styles, (800.0, 600.0));
    let r = layout.fragments.iter().find(|f| f.node == node).unwrap().rect;
    (r.w, r.h)
}

#[test]
fn the_ratio_of_a_picture_stays() {
    for (own, size) in [
        ("", (120.0, 60.0)),
        ("height:30px", (60.0, 30.0)),
        ("max-width:60px", (60.0, 30.0)),
        ("max-height:30px", (60.0, 30.0)),
        ("min-width:240px", (240.0, 120.0)),
        ("max-width:60px;height:60px", (60.0, 60.0)),
        ("width:50%", (200.0, 100.0)),
        ("height:50%", (120.0, 60.0)),
    ] {
        assert_eq!(picture("", own), size, "{own}");
    }
}

#[test]
fn a_percent_height_counts_when_the_block_has_a_height() {
    for around in ["height:80px", "float:left;height:80px"] {
        assert_eq!(picture(around, "height:50%"), (80.0, 40.0), "{around}");
    }
    assert_eq!(picture("height:80px", "max-height:50%"), (80.0, 40.0));
    let around = "position:relative;width:200px;height:100px";
    assert_eq!(picture(around, "position:absolute;height:50%"), (100.0, 50.0));
    assert_eq!(picture(around, "position:absolute;inset:0"), (120.0, 60.0));
}

#[test]
fn a_picture_in_a_grid_or_flex_container() {
    assert_eq!(picture("display:grid;width:300px", ""), (120.0, 60.0));
    assert_eq!(picture("display:grid;width:300px", "height:30px"), (60.0, 30.0));
    assert_eq!(picture("display:flex;height:30px", ""), (60.0, 30.0));
}

const CSS: &str = "body { margin: 0; width: 400px }";

#[test]
fn scrollbar_width_takes_its_room() {
    for (own, w) in [("", 85.0), ("scrollbar-width:thin", 90.0), ("scrollbar-width:none", 100.0)] {
        let html = format!("<div style='overflow-y:scroll;width:100px;height:50px;{own}'><div id=x style='height:10px'></div></div>");
        assert_eq!(rect(&html, CSS, "x").w, w, "{own}");
    }
}

#[test]
fn spaces_are_no_item_with_white_space_pre() {
    let html = |display: &str| format!("<div style='display:{display};white-space:pre'>\n  <div style='width:10px;height:10px'></div>\n  <div id=x style='width:10px;height:10px'></div>\n</div>");
    let at = |display| { let r = rect(&html(display), CSS, "x"); (r.x, r.y) };
    assert_eq!(at("grid"), (0.0, 10.0));
    assert_eq!(at("flex"), (10.0, 0.0));
}

#[test]
fn an_aspect_ratio_beats_top_and_bottom() {
    for (own, size) in [("", (200.0, 50.0)), ("width:100px", (100.0, 25.0))] {
        let html = format!("<div style='position:relative;width:200px;height:100px'><div id=x style='position:absolute;inset:0;aspect-ratio:4;{own}'></div></div>");
        let r = rect(&html, CSS, "x");
        assert_eq!((r.w, r.h), size, "{own}");
    }
}

#[test]
fn text_is_bold_from_weight_550() {
    let w = |weight| rect(&format!("<span id=x style='font:{weight} 20px sans-serif;background:red'>Wide words</span>"), CSS, "x").w;
    assert_eq!(w(549), w(400));
    assert_eq!(w(550), w(700));
    assert!(w(700) > w(400));
}
