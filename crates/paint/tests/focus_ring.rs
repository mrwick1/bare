//! `outline: auto`, the ring of a focused element. The numbers are from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

/// The red channel of some pixels of the row `y`: a white box of 100 by 40 at (35, 20) with this outline.
fn row(outline: &str, y: u32, x: std::ops::Range<u32>) -> Vec<u32> {
    let mut doc = parse(&format!("<body style='margin:0'><div style='position:absolute;left:35px;top:20px;width:100px;height:40px;{outline}'></div>"));
    let mut rules = RuleSet::new((160.0, 80.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (160.0, 80.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 160, 80);
    x.map(|x| c.pixel(x, y) >> 16 & 255).collect()
}

#[test]
fn the_line_has_two_pixels_on_the_edge_at_any_width() {
    for css in ["outline:auto black", "outline:1px auto black", "outline:9px auto black"] {
        assert_eq!(row(css, 40, 32..39), [255, 255, 0, 0, 255, 255, 255], "{css}");
        assert_eq!(row(css, 19, 80..81), [0]);
        assert_eq!(row(css, 18, 80..81), [255]);
    }
    assert_eq!(row("outline:auto black;outline-offset:3px", 40, 29..34), [255, 255, 0, 0, 255]);
}

#[test]
fn the_ring_color_is_dark() {
    assert_eq!(row("outline:auto 1px -webkit-focus-ring-color", 40, 34..36), [16, 16]);
}

#[test]
fn a_square_box_has_a_ring_with_round_corners() {
    for (y, want) in [(19, [255, 176, 58, 15, 0]), (20, [179, 0, 0, 0, 0]), (21, [58, 0, 84, 213, 255])] {
        let got = row("outline:auto black", y, 34..39);
        assert!(got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 2), "row {y}: {got:?}");
    }
}
