//! The colors of the borders with two tones, and the system colors. The numbers are from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

/// The colors of the top and the bottom border of a box of 40 by 30 at (0, 0).
fn tones(html: &str) -> [u32; 2] {
    let mut doc = parse(&format!("<!doctype html><body style='margin:0;color:#208040'>{html}"));
    let mut rules = RuleSet::new((60.0, 40.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 40.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 40);
    [2, 27].map(|y| c.pixel(20, y) & 0xff_ffff)
}

fn div(css: &str) -> [u32; 2] {
    tones(&format!("<div style='width:28px;height:18px;{css}'></div>"))
}

#[test]
fn a_border_with_no_color_is_gray_in_a_block_and_colored_in_a_table() {
    assert_eq!(div("border:6px outset"), [0xeeeeee, 0x9a9a9a]);
    assert_eq!(div("border:6px inset currentcolor"), [0x9a9a9a, 0xeeeeee]);
    assert_eq!(div("border:6px solid"), [0x208040; 2]);
    assert_eq!(tones("<table style='height:30px;width:40px' border=6><tr><td></table>"), [0x35d46a, 0x0b2c16]);
    assert_eq!(tones("<table style='height:30px;width:40px' border=6 bordercolor=red><tr><td></table>"), [0xff0000; 2]);
}

#[test]
fn a_light_color_gets_no_lighter() {
    assert_eq!(div("border:6px outset #ebebeb"), [0xffffff, 0x979797]);
    assert_eq!(div("border:6px outset #ececec"), [0xececec, 0x989898]);
    assert_eq!(div("border:6px outset #f0f000"), [0xffff00, 0x9c9c00]);
}

#[test]
fn a_system_color_follows_the_scheme() {
    assert_eq!(div("border:6px solid GrayText"), [0x808080; 2]);
    assert_eq!(div("border:6px solid canvastext"), [0; 2]);
    assert_eq!(div("border:6px solid CanvasText;color-scheme:dark"), [0xffffff; 2]);
    assert_eq!(div("--c:Canvas;border:6px solid var(--c);color-scheme:dark"), [0x121212; 2]);
}
