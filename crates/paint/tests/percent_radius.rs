//! `border-radius` in percent on a box whose size is not whole: the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The red part of the pixels 12 to 29 of the first row of a circle at (0, 0).
fn top(css: &str) -> Vec<u32> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'><div style='background:#246;{css}'>"));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 60);
    (12..30).map(|x| c.pixel(x, 0) >> 16 & 255).collect()
}

#[test]
fn a_percentage_is_of_the_size_before_it_is_rounded() {
    // The box is drawn 41 px wide with a radius of 20.25 px.
    let want = [255, 255, 244, 190, 140, 110, 81, 53, 34, 53, 81, 110, 140, 191, 246, 255, 255, 255];
    assert_eq!(top("width:40.5px;height:40.5px;border-radius:50%"), want);
    assert_eq!(top("width:41px;height:41px;border-radius:20.25px"), want);
}

#[test]
fn a_radius_that_is_too_large_still_fills_the_drawn_box() {
    let want = [255, 255, 255, 201, 148, 115, 87, 60, 34, 60, 88, 116, 147, 201, 255, 255, 255, 255];
    assert_eq!(top("width:40.5px;height:40.5px;border-radius:99px"), want);
}
