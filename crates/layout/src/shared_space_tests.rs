//! Free space that several boxes share ends on the 1/64 px grid. The numbers are those of Chrome 159.

use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The place and the width of the items of a container at the left edge.
fn items(style: &str, items: &[&str]) -> Vec<(f32, f32)> {
    places(style, items, |r| (r.x, r.w))
}

fn places(style: &str, items: &[&str], side: impl Fn(crate::fragment::Rect) -> (f32, f32)) -> Vec<(f32, f32)> {
    let inner: String = items.iter().map(|s| format!("<i style='display:block;height:10px;{s}'></i>")).collect();
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'><div style='{style}'>{inner}</div>"));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = crate::layout(&doc, &styles, (800.0, 600.0));
    layout.fragments.iter().filter(|f| doc.element_name(f.node) == "i").map(|f| side(f.rect)).collect()
}

#[test]
fn a_flex_part_is_rounded_and_the_error_goes_to_the_next_item() {
    let grow = items("display:flex;width:777.77px", &["flex:1"; 3]);
    assert_eq!(grow, [(0.0, 259.25), (259.25, 259.265625), (518.515625, 259.25)]);
    let shrink = items("display:flex;width:300.3px", &["width:211px", "width:157px", "width:97px"]);
    assert_eq!(shrink, [(0.0, 136.265625), (136.265625, 101.390625), (237.65625, 62.640625)]);
}

#[test]
fn a_track_is_cut_and_the_rest_goes_to_the_next_track() {
    let fr = items("display:grid;width:777.77px;grid-template-columns:1fr 2fr 1fr", &[""; 3]);
    assert_eq!(fr, [(0.0, 194.4375), (194.4375, 388.875), (583.3125, 194.453125)]);
    let auto = items("display:grid;width:777.77px;grid-template-columns:auto auto auto", &[""; 3]);
    assert_eq!(auto, [(0.0, 259.25), (259.25, 259.25), (518.5, 259.265625)]);
}

#[test]
fn the_space_around_items_is_cut() {
    let w = &["width:21px", "width:57px", "width:97px"];
    let x = |how: &str| items(&format!("display:flex;width:777.77px;justify-content:{how}"), w).iter().map(|i| i.0).collect::<Vec<_>>();
    assert_eq!(x("space-around"), [100.453125, 322.375, 580.296875]);
    assert_eq!(x("space-evenly"), [150.6875, 322.375, 530.078125]);
}

#[test]
fn the_lines_of_a_flex_box_share_the_height_with_no_loss() {
    let w = &["width:60px;height:7px"; 4];
    let y = |how: &str| places(&format!("display:flex;flex-wrap:wrap;width:100.7px;height:77.77px;align-content:{how}"), w, |r| (r.y, r.h)).iter().map(|i| i.0 * 64.0).collect::<Vec<_>>();
    assert_eq!(y("space-between"), [0.0, 1510.0, 3019.0, 4529.0]);
    assert_eq!(y("space-around"), [398.0, 1642.0, 2887.0, 4131.0]);
    let grid = places("display:grid;height:77.77px;grid-auto-rows:7px;align-content:space-between", &[""; 4], |r| (r.y, r.h));
    assert_eq!(grid.iter().map(|i| i.0 * 64.0).collect::<Vec<_>>(), [0.0, 1509.0, 3018.0, 4527.0], "a grid cuts each space");
}
