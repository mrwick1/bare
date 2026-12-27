//! `border-radius` of an `<svg>` cuts its shapes, as it cuts a picture (the top of a card of Bootstrap).
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

fn corner(css: &str) -> [u32; 3] {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'><svg width=40 height=40 style='display:block;{css}'><rect width=100% height=100% fill=#000 /></svg>"));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 60);
    [(0, 0), (20, 0), (0, 39)].map(|(x, y)| c.pixel(x, y) & 255)
}

#[test]
fn the_corners_cut_the_shapes() {
    assert_eq!(corner(""), [0, 0, 0]);
    assert_eq!(corner("border-top-left-radius:10px"), [255, 0, 0]);
    assert_eq!(corner("border-radius:10px"), [255, 0, 255]);
    assert_eq!(corner("border-radius:10px;overflow:visible"), [0, 0, 0]);
}
