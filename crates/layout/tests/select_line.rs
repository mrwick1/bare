//! The height of a `<select>` and `font-size: smaller`: the numbers of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_css::values::Property;

fn height(css: &str) -> f32 {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body><select style='font-size:20px;{css}'><option>Bag</select>"));
    let mut rules = RuleSet::new((400.0, 200.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (400.0, 200.0));
    layout.fragments.iter().find(|f| doc.is_html(f.node, "select")).expect("a box").rect.h
}

#[test]
fn line_height_counts_only_without_the_native_look() {
    let own = height("");
    assert_eq!(height("line-height:60px"), own);
    assert_eq!(height("line-height:60px;appearance:none"), 62.0);
}

#[test]
fn smaller_is_divided_in_64_bits() {
    let mut doc = bare_html::tree::parse("<!doctype html><body><p style='font-size:14.4px'><b style='display:inline-block;font-size:smaller'>x</b>");
    let mut rules = RuleSet::new((400.0, 200.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (400.0, 200.0));
    let b = layout.fragments.iter().find(|f| doc.is_html(f.node, "b")).expect("a box").node;
    assert_eq!(styles.style(b).expect("a style").px(Property::FontSize), 12.0);
}
