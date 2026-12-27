//! The curves of a shape that crosses the edge of a raster tile (254 px): Chrome cuts them there first, and the soft pixels change.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

#[test]
fn a_turned_circle_across_two_tiles() {
    let mut doc = bare_html::tree::parse(
        "<!doctype html><body style='margin:0'><svg style='position:absolute;top:0;left:448px' width=112 height=112 viewBox='-10.5 -10.5 21 21'><circle r=8 transform='rotate(30)' /></svg>",
    );
    let mut rules = RuleSet::new((600.0, 120.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (600.0, 120.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 600, 120);
    // From Chrome 159.
    let left = [243, 182, 152, 126, 108, 97, 87, 91, 108, 124, 141, 158, 174, 210, 253];
    let top = [231, 158, 100, 44, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 57, 120, 183, 245];
    let near = |x: i32, y: i32, want: i32| {
        let is = (c.pixel(x as u32, y as u32) & 255) as i32;
        assert!((is - want).abs() <= 2, "{x} {y}: {is}, Chrome has {want}");
    };
    left.iter().enumerate().for_each(|(i, &v)| near(461, 49 + i as i32, v));
    top.iter().enumerate().for_each(|(i, &v)| near(492 + i as i32, 14, v));
}
