//! `<progress>`, `<meter>`, the slider and the color input: the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The pixels (`0xRRGGBB`) of `body` on a white page of 160 by 40, by column and row. The control is at (10, 10).
fn page(body: &str) -> impl Fn(i32, i32) -> u32 {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'>{body}"));
    let mut rules = RuleSet::new((160.0, 40.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body * { position: absolute; left: 10px; top: 10px; margin: 0; font-size: 14px }", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (160.0, 40.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 160, 40);
    move |x, y| c.pixel(x as _, y as _) & 0xff_ffff
}

#[test]
fn a_progress_is_a_round_track_with_a_part_in_the_accent_color() {
    let p = page("<progress value=.4></progress>");
    // 7 px in the middle of 14: it ends in the middle of two rows.
    assert_eq!([12, 13, 14, 15].map(|y| p(130, y)), [0xffffff, 0xe6e6e6, 0xd0d0d0, 0xefefef]);
    assert_eq!((p(65, 17), p(66, 17)), (0x0075ff, 0xefefef));
    let p = page("<progress value=.4 style='accent-color:#fc0'></progress>");
    assert_eq!((p(40, 17), p(130, 17)), (0xffcc00, 0x3b3b3b), "a light accent has a dark track");
    let p = page("<progress value=.4 style='border-radius:3px'></progress>");
    assert_eq!((p(40, 11), p(130, 11)), (0x008000, 0x808080), "a style of the page takes the look away");
}

#[test]
fn a_meter_has_the_color_of_the_part_of_its_range() {
    let color = |a: &str| page(&format!("<meter {a}></meter>"))(16, 17);
    assert_eq!(color("value=.4"), 0x107c10);
    assert_eq!(color("value=.9 low=.3 high=.6"), 0xffb900);
    assert_eq!(color("value=.2 low=.3 high=.6 optimum=.9"), 0xd83b01);
    assert_eq!(color("value=0"), 0xefefef);
}

#[test]
fn a_slider_has_a_track_and_a_thumb() {
    let p = page("<input type=range value=0>");
    // The thumb is 16 px wide at the left end, and the track is 8 px tall.
    assert_eq!((p(18, 11), p(18, 18), p(60, 18), p(60, 13), p(60, 14)), (0x0075ff, 0x0075ff, 0xefefef, 0xffffff, 0xb2b2b2));
    let p = page("<input type=range value=0 dir=rtl>");
    assert_eq!((p(20, 18), p(130, 18)), (0xefefef, 0x0075ff));
    let p = page("<input type=range style='background:#0f0'>");
    assert_eq!(p(60, 11), 0xffffff, "Chrome does not draw the box of a slider");
}

#[test]
fn a_color_input_shows_its_color() {
    let color = |a: &str| page(&format!("<input type=color {a}>"))(35, 23);
    assert_eq!(color(""), 0x000000);
    assert_eq!(color("value='#ff8800'"), 0xff8800);
    assert_eq!(color("value='#ff8800' style='border-radius:8px'"), 0xff8800);
    assert_eq!(color("value=red"), 0x000000);
}
