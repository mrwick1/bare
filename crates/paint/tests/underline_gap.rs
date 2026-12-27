//! Where the underline ends beside a letter that crosses it, with a line of 1 px and a thickness of 1.8. The row is from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

#[test]
fn a_gap_counts_the_exact_thickness() {
    let mut doc = parse("<body style='margin:0;font:18px/40px sans-serif'><u>Qy,;jg</u>");
    let mut rules = RuleSet::new((60.0, 40.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 40.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 40);
    let row: String = (0..48).map(|x| match c.pixel(x, 28) & 255 { 0 => '#', 255 => '.', _ => '+' }).collect();
    assert_eq!(row, "#######.+#++.##..+++.#..++..+++...+#+........++.");
}
