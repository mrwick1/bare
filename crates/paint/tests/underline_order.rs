//! An underline is under the letters and a line-through is over them, as in Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

/// The pixels of a black `gjg` that are green in some part, and the ones that are full green.
fn green(style: &str) -> (usize, usize) {
    let mut doc = parse(&format!("<body style='margin:0;font:32px/40px sans-serif'><span style='text-decoration-skip-ink:none;{style}'>gjg</span>"));
    let mut rules = RuleSet::new((80.0, 50.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (80.0, 50.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 80, 50);
    let all: Vec<u32> = (0..50).flat_map(|y| (0..80).map(move |x| (x, y))).map(|(x, y)| c.pixel(x, y) & 0xff_ffff).collect();
    (all.iter().filter(|&&p| p >> 8 & 255 > p & 255).count(), all.iter().filter(|&&p| p == 0xff00).count())
}

#[test]
fn the_letters_are_over_the_underline() {
    // The line has 4 rows. The tails of the letters hide a part of it.
    let ((_, under), (_, over)) = (green("text-decoration:underline 4px #0f0"), green("text-decoration:line-through 4px #0f0"));
    assert_eq!(over % 4, 0, "a line-through is whole");
    assert!(under < over && under > over / 2, "{under} of {over}");
}

#[test]
fn a_line_has_the_shadow_of_the_text() {
    let line = "text-decoration:underline 2px #0f0;color:transparent";
    let (_, one) = green(line);
    // The shadow is 2 rows more, right under the line.
    assert_eq!(green(&format!("{line};text-shadow:0 2px 0 #0f0")).1 >= one * 2, true);
}
