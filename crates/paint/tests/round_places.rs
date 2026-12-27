//! The pixels of round corners, against Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The colors of the pixels `at` of a box with `style` on a page of the color `page`.
fn draw<const N: usize>(page: &str, style: &str, (w, h): (u32, u32), at: [(u32, u32); N]) -> [u32; N] {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;background:{page}'><div style='position:absolute;box-sizing:border-box;{style}'></div>"));
    let mut rules = RuleSet::new((w as f32, h as f32));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (w as f32, h as f32));
    let c = bare_paint::capture(&doc, &styles, &layout, w, h);
    at.map(|(x, y)| c.pixel(x, y) & 0xff_ffff)
}

#[test]
fn a_background_and_a_see_through_border_are_cut_once() {
    let row = |y| {
        let style = "left:20px;top:20px;width:59px;height:39px;border-radius:6px;background:#fff;border:1px solid rgba(0,0,0,.175)";
        draw("#f8f9fa", style, (100, 80), [20, 21, 22, 23, 24].map(|x| (x, y)))
    };
    assert_eq!(row(20), [0xf8_f9fa, 0xf8_f9fa, 0xf8_f9fa, 0xea_eaeb, 0xde_dede]);
    assert_eq!(row(21), [0xf8_f9fa, 0xf3_f4f5, 0xdc_dcdc, 0xe0_e0e0, 0xf6_f6f6]);
}

#[test]
fn a_thin_ring_has_the_points_of_its_raster_tile() {
    // Row 254 is the last one of the first tile.
    let style = "left:149.578125px;top:250.734375px;width:32.140625px;height:15px;border-radius:5px;background:#fffcd7;border:1px solid #d5d458";
    assert_eq!(draw("#fefefe", style, (200, 300), [(150, 254), (151, 254), (150, 255)]), [0xe4_e392, 0xf5_f1b8, 0xd9_d866]);
}
