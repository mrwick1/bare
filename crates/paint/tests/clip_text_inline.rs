//! `background-clip: text` of an inline box: the letters are not inside its fragment, they come later in the list, line by line.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// How many green pixels each row band has: the lines are 20 pixels high.
fn green(body: &str) -> [usize; 3] {
    let mut doc = tree::parse(&format!(
        "<style>body {{ margin: 0; font: 16px/20px monospace }} span {{ background: linear-gradient(#0f0, #0f0); background-clip: text; color: transparent }}</style>{body}"
    ));
    let viewport = (100.0, 60.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let shot = capture(&doc, &styles, &layout, 100, 60);
    [0, 20, 40].map(|y0| (y0..y0 + 20).flat_map(|y| (0..100).map(move |x| (x, y))).filter(|&(x, y)| shot.pixel(x, y) == 0xff00_ff00).count())
}

#[test]
fn the_letters_of_an_inline_box_show_its_background() {
    let one = green("<span>HH</span>");
    assert!(one[0] > 10 && one[0] < 200, "letters, not a box: {one:?}");
    assert_eq!(green("<div><span><b style='font-weight: 400'>HH</b></span> HH</div>")[0], one[0], "only the letters of the box");
}

#[test]
fn each_line_shows_its_own_letters() {
    let two = green("<span>HH<br>HH</span>");
    assert!(two[0] > 10 && two[0] == two[1] && two[2] == 0, "{two:?}");
}
