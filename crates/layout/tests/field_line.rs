//! The line of a text field. The numbers are from Chrome 159: a 30 px letter has a line of 34 px (Liberation Sans) or `normal` of the face here.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_layout::fragment::Kind;

/// The height of a field without borders and padding.
fn height(css: &str) -> f32 {
    let mut doc = bare_html::tree::parse("<!doctype html><body><input value=a>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, &format!("input{{font:30px sans-serif;padding:0;border:0;display:block;{css}}}"), Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (800.0, 600.0));
    layout.fragments.iter().find(|f| f.kind == Kind::Box && doc.element_name(f.node) == "input").expect("the input").rect.h
}

#[test]
fn a_line_height_that_is_not_taller_than_the_letters_is_normal() {
    let normal = height("");
    assert!(normal > 33.0, "{normal}");
    for css in ["line-height:0", "line-height:10px", "line-height:1", "line-height:30.9px"] {
        assert_eq!(height(css), normal, "{css}");
    }
    assert_eq!(height("line-height:31px"), 31.0);
    assert_eq!(height("line-height:2"), 60.0);
}
