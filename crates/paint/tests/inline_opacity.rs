//! `opacity` on an inline box that has nothing else to paint.
use bare_css::cascade::{RuleSet, Source, Origin, UA_CSS};

fn darkest(html: &str) -> u32 {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><style>span{{opacity:.6}}</style>{html}"));
    let view = (200.0, 60.0);
    let mut rules = RuleSet::new(view);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, view) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, view);
    let shot = bare_paint::capture(&doc, &styles, &layout, 200, 60);
    (0..60).flat_map(|y| (0..200).map(move |x| (x, y))).map(|(x, y)| shot.pixel(x, y) & 0xff).min().unwrap()
}

#[test]
fn the_text_of_a_faded_span_is_lighter() {
    assert_eq!(darkest("<p>Ctrl"), 0);
    // Chrome 159 gives 101 for the darkest pixel.
    assert!((100..=104).contains(&darkest("<p><span>Ctrl</span>")));
}
