//! The triangle of `<summary>`: the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

/// The red part of the pixels of column 11, for a `<details>` at `top`.
fn column(top: &str) -> Vec<u32> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;font:16px/24px sans-serif'><details style='position:absolute;left:10px;top:{top}px'><summary>x</summary>"));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 60);
    (0..60).map(|y| c.pixel(11, y) >> 16 & 255).filter(|&p| p != 255).collect()
}

#[test]
fn it_starts_on_a_whole_pixel_row() {
    let want = [92, 0, 0, 0, 0, 0, 0, 0, 4, 215];
    for top in ["10", "10.4", "10.6"] {
        assert_eq!(column(top), want, "{top}");
    }
}
