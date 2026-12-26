//! The underline leaves the tails of letters free (`text-decoration-skip-ink`), and its ends cover a part of a pixel. Checked against Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

/// The first row of the underline of `ngn` at 32 px: `#` is black, `.` is white, `+` is between.
fn row(style: &str) -> String {
    let mut doc = parse(&format!("<body style='margin:0;font:32px/40px sans-serif'><u style='{style}'>ngn</u>"));
    let mut rules = RuleSet::new((80.0, 40.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (80.0, 40.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 80, 40);
    (0..70).map(|x| match c.pixel(x, 34) & 255 { 0 => '#', 255 => '.', _ => '+' }).collect()
}

#[test]
fn an_underline_leaves_the_tail_of_a_letter_free() {
    assert_eq!(row(""), "####################.............+##+...###################+..........");
    assert_eq!(row("text-decoration-skip-ink:none"), format!("{}+..........", "#".repeat(59)));
}
