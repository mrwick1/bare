//! A `position: fixed` box shows also when the positioned box that holds it in the tree clips and has nothing to show itself.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_layout::scroll::areas;
use bare_paint::canvas::Canvas;
use bare_paint::{Painter, Scroll, View};

fn pixel(owner: &str) -> u32 {
    let mut doc = tree::parse(&format!(
        "<style>body {{ margin: 0 }}</style><div style='{owner}'><div style='position: fixed; left: 0; top: 0; width: 50px; height: 50px; background: #f00'></div></div>"
    ));
    let viewport = (100.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let areas = areas(&doc, &styles, &layout);
    let mut painter = Painter::new();
    painter.build(&doc, &styles, &layout, &areas, (100, 100));
    let mut canvas = Canvas::new(100, 100);
    painter.draw_view(&mut canvas, Some(&View { scroll: &Scroll::default(), areas: &areas, bars: (false, false), fields: None }));
    canvas.pixel(10, 10)
}

#[test]
fn a_fixed_box_shows_when_its_owner_is_empty_or_off_the_page() {
    for owner in [
        "position: relative; overflow: hidden; height: 0",
        "position: absolute; overflow: hidden; width: 0; height: 0",
        "position: absolute; overflow: hidden; left: -900px; width: 100px; height: 40px",
        "overflow: hidden; height: 0",
        "position: relative; height: 0",
    ] {
        assert_eq!(pixel(owner), 0xffff_0000, "{owner}");
    }
}

#[test]
fn a_fixed_box_in_a_hidden_owner_stays_hidden() {
    assert_eq!(pixel("position: relative; opacity: 0; height: 40px"), 0xffff_ffff);
}
