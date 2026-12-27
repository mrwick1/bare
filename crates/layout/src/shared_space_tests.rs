//! Free space that several boxes share ends on the 1/64 px grid. The numbers are those of Chrome 159.

use crate::block::tests::rect;

/// The place and the width of the items of a container.
fn items(style: &str, items: &[&str]) -> Vec<(f32, f32)> {
    let inner: String = items.iter().enumerate().map(|(i, s)| format!("<i id=i{i} style='display:block;height:10px;{s}'></i>")).collect();
    let html = format!("<div id=a style='{style}'>{inner}</div>");
    let left = rect(&html, "", "a").x;
    (0..items.len()).map(|i| rect(&html, "", &format!("i{i}"))).map(|r| (r.x - left, r.w)).collect()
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
