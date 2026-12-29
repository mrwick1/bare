//! The boxes of `<progress>`, `<meter>`, the slider and the color input. The numbers are from Chrome 159.

use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_layout::controls::slide;

/// The box `(y, w, h)` of the `name` element in a line of 14 px text, and how many text pieces the page has.
fn place(name: &str, html: &str) -> ((f32, f32, f32), usize) {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body><p>{html}<i></i></p>"));
    let viewport = (800.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body, p { margin: 0; font-size: 14px } i { display: inline-block; width: 1px; height: 40px }", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let r = layout.fragments.iter().find(|f| doc.is_html(f.node, name)).expect("the box").rect;
    ((r.y, r.w, r.h), layout.fragments.iter().filter(|f| matches!(f.kind, bare_layout::fragment::Kind::Text { .. })).count())
}

#[test]
fn the_controls_have_the_boxes_of_chrome() {
    // The baseline is 40 px down. A bar is 2.8 px (cut to 1/64) lower than it, and its text does not show.
    assert_eq!(place("progress", "<progress>text</progress>"), ((28.796875, 140.0, 14.0), 0));
    assert_eq!(place("meter", "<meter><b>x</b></meter>"), ((28.796875, 70.0, 14.0), 0));
    assert_eq!(place("progress", "<progress style='padding:3px;border:2px solid'></progress>").0, (28.796875, 140.0, 14.0));
    // The margin of 2 px does not count for the baseline of a slider.
    assert_eq!(place("input", "<input type=range>").0, (24.0, 129.0, 16.0));
    // The baseline of a color input is the bottom of its color.
    assert_eq!(place("input", "<input type=color>").0, (19.0, 50.0, 27.0));
    assert_eq!(place("input", "<input type=color style='width:10px;height:10px'>").0, (33.0, 10.0, 10.0));
}

#[test]
fn a_slider_value_is_in_its_range_and_on_a_step() {
    let at = |raw: &str, attrs: &[(&str, &'static str)]| {
        let (.., v, decimals) = slide(raw, |n| attrs.iter().find(|a| a.0 == n).map(|a| a.1));
        (v, decimals)
    };
    assert_eq!(at("", &[]), (50.0, Some(0)));
    assert_eq!(at("33", &[]), (33.0, Some(0)));
    assert_eq!(at("300", &[]), (100.0, Some(0)));
    assert_eq!(at("", &[("min", "10"), ("max", "5")]).0, 10.0);
    // 10 is not on a step of 3 from 0: the last step before it.
    assert_eq!(at("10", &[("max", "10"), ("step", "3")]).0, 9.0);
    assert_eq!(at(".33", &[("max", "1"), ("step", ".1")]).1, Some(1));
    assert_eq!(at(".33", &[("max", "1"), ("step", "any")]), (0.33, None));
}
