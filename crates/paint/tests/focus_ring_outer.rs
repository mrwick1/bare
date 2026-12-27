//! The outer line of `outline: auto`, and the controls that lose the look of the theme. The numbers are from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;
use bare_paint::canvas::Canvas;

/// A box at (35, 20) of 100 by 40 on a blue page.
fn draw(css: &str, tag: &str) -> Canvas<'static> {
    let mut doc = parse(&format!("<!doctype html><body><{tag} class=a></{tag}>"));
    let mut rules = RuleSet::new((160.0, 80.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "body{margin:0;background:#00f}.a{position:absolute;box-sizing:border-box;margin:0;left:35px;top:20px;width:100px;height:40px;background-color:#fff}", Origin::Author);
    rules.add(&mut doc, &format!(".a{{{css}}}"), Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (160.0, 80.0));
    bare_paint::capture(&doc, &styles, &layout, 160, 80)
}

/// The red channel of the pixels 30 to 39 of the row `y`.
fn row(c: &Canvas, y: u32) -> Vec<u32> {
    (30..40).map(|x| c.pixel(x, y) >> 16 & 255).collect()
}

#[test]
fn a_white_line_is_around_the_ring() {
    let c = draw("outline:auto black", "div");
    assert_eq!(row(&c, 40), [0, 0, 0, 255, 0, 0, 255, 255, 255, 255]);
    assert_eq!(row(&c, 18), [0, 0, 0, 0, 79, 197, 240, 255, 255, 255]);
    assert_eq!(row(&c, 19), [0, 0, 0, 76, 255, 176, 58, 15, 0, 0]);
}

#[test]
fn the_ring_is_on_the_border_of_a_box_with_borders() {
    let c = draw("outline:auto black;border:1px solid #f00", "div");
    assert_eq!(row(&c, 40), [0, 0, 0, 0, 255, 0, 0, 255, 255, 255]);
    let c = draw("outline:auto black;border-top:1px solid #f00", "div");
    assert_eq!(row(&c, 40), [0, 0, 0, 255, 0, 0, 255, 255, 255, 255]);
}

#[test]
fn the_ring_follows_the_corners_of_the_box() {
    let c = draw("outline:auto black;border-radius:12px", "div");
    assert_eq!(row(&c, 21), [0, 0, 0, 0, 0, 0, 22, 198, 255, 115]);
    assert_eq!(row(&c, 24), [0, 0, 0, 0, 84, 255, 83, 0, 20, 225]);
}

#[test]
fn the_outer_line_is_dark_in_a_dark_scheme() {
    let c = draw("outline:auto red;color-scheme:dark", "div");
    assert_eq!(row(&c, 40), [0, 0, 0, 16, 255, 255, 255, 255, 255, 255]);
}

#[test]
fn a_button_with_a_radius_has_the_css_border() {
    let native = draw("background-color:#efefef", "button");
    assert_eq!(native.pixel(85, 20), 0xff76_7676);
    assert_eq!(native.pixel(85, 21), 0xffef_efef);
    // `outset` with the color black: light at the top, dark at the bottom.
    let own = draw("background-color:#efefef;border-radius:9px", "button");
    assert_eq!((own.pixel(85, 20), own.pixel(85, 21)), (0xffa8_a8a8, 0xffa8_a8a8));
    assert_eq!(own.pixel(85, 59), 0xff54_5454);
}

#[test]
fn a_positioned_child_is_over_the_outline_of_its_box() {
    for css in ["", "overflow:auto;", "overflow:hidden;border-radius:4px;", "z-index:1;"] {
        let mut doc = parse("<!doctype html><body><div class=a><p>");
        let mut rules = RuleSet::new((160.0, 80.0));
        rules.add(&mut doc, UA_CSS, Origin::UserAgent);
        rules.add(&mut doc, &format!("body{{margin:0}}.a{{position:absolute;left:35px;top:20px;width:100px;height:40px;outline:4px solid #f00;outline-offset:-4px;{css}}}p{{position:relative;margin:0;width:50px;height:40px;background-color:#00f}}"), Origin::Author);
        let styles = rules.compute(&doc);
        let layout = bare_layout::layout(&doc, &styles, (160.0, 80.0));
        let c = bare_paint::capture(&doc, &styles, &layout, 160, 80);
        assert_eq!((c.pixel(36, 40), c.pixel(133, 40)), (0xff00_00ff, 0xffff_0000), "{css}");
    }
}
