//! The row of the text of a box with `vertical-align`, with the rows of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The first row with ink of a line that starts `top` pixels down.
fn row(top: f32, html: &str) -> Option<u32> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;font:16px/1.45 sans-serif'><div style='position:absolute;top:{top}px'>{html}</div>"));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 60);
    (0..60).find(|&y| (0..40).any(|x| c.pixel(x, y) & 255 < 120))
}

#[test]
fn a_raised_text_is_a_whole_number_of_pixels_from_its_line() {
    // The move of the box has a part of a pixel, but the row of the text changes only with the line.
    let line = |shift: &str| format!("<span style='vertical-align:{shift}'>HHH</span>");
    let base = row(0.0, &line("0")).unwrap();
    for (shift, rows) in [("-1.6px", 2), ("-1.4px", 1), ("-0.4px", 0)] {
        assert_eq!(row(0.0, &line(shift)), Some(base + rows), "{shift}");
        assert_eq!(row(0.375, &line(shift)), Some(base + rows), "{shift}, a line at .375");
        assert_eq!(row(0.5625, &line(shift)), Some(base + rows + 1), "{shift}, a line at .5625");
    }
}

#[test]
fn only_the_nearest_raised_box_is_rounded() {
    // 1.6 px of the outer box and 2 px of the inner one: 3.6 px, and not 3.2 px.
    let nested = "<b style='vertical-align:-1.6px'><span style='vertical-align:-1.6px;font-weight:400'>HHH</span></b>";
    let base = row(0.0, "<span>HHH</span>").unwrap();
    assert_eq!(row(0.0, nested), Some(base + 4));
    assert_eq!(row(0.875, nested), Some(base + 4));
    assert_eq!(row(0.9375, nested), Some(base + 5));
}

#[test]
fn a_box_that_makes_the_line_higher_starts_at_its_top() {
    let up = "<span style='vertical-align:5.4px'>HHH</span>";
    let base = row(0.0, "<span>HHH</span>");
    assert_eq!(row(0.0, up), base);
    assert_eq!(row(0.4375, up), base);
    assert_eq!(row(0.5, up), base.map(|y| y + 1));
}
