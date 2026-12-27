//! How a color goes over the page at a curved edge, with the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The blue of the pixels 2 to 4 of the first row of the box, whose left side is at 10.
fn corner(html: &str) -> [u32; 3] {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;background:#fefefe'>{html}"));
    let mut rules = RuleSet::new((80.0, 80.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (80.0, 80.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 80, 80);
    let top = (0..80).find(|&y| c.pixel(20, y) & 255 != 254).expect("a box");
    [2, 3, 4].map(|x| c.pixel(10 + x, top) & 255)
}

const BOX: &str = "position:absolute;left:10px;top:10px;box-sizing:border-box;width:40px;height:40px;border-radius:5px;";

#[test]
fn a_thin_curve_rounds_once_for_each_pixel_except_in_black() {
    assert_eq!(corner(&format!("<i style='{BOX}border:1px solid #808080;background:#fefefe'></i>")), [234, 174, 139]);
    assert_eq!(corner(&format!("<i style='{BOX}border:1px solid #000;background:#fefefe'></i>")), [215, 94, 24]);
}

#[test]
fn the_background_of_an_inline_box_goes_under_all_of_its_round_border() {
    let look = "border:1px solid #d5d458;background:#fffcd7";
    assert_eq!(corner(&format!("<div style='position:absolute;left:10px;top:11px;font:12px/20px sans-serif'><span style='{look};border-radius:5px;padding:0 20px'></span></div>")), [219, 137, 100]);
    assert_eq!(corner(&format!("<i style='{BOX}{look}'></i>")), [228, 145, 101]);
}
