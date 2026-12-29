//! The width of `<input type=file>`: room for 34 digits, as in Chrome.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_layout::fragment::Kind;

#[test]
fn a_file_input_is_as_wide_as_34_digits() {
    let mut doc = bare_html::tree::parse("<!doctype html><body><input type=file><br><span>0000000000000000000000000000000000</span>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "input,span{font:16px sans-serif}span{display:inline-block}", Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (800.0, 600.0));
    let width = |name: &str| layout.fragments.iter().find(|f| f.kind == Kind::Box && doc.element_name(f.node) == name).expect(name).rect.w;
    assert!((width("input") - width("span").ceil()).abs() <= 1.0, "{} {}", width("input"), width("span"));
}
