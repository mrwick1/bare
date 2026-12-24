//! `overflow: hidden` on a box with `border-radius` cuts what is inside to the round corners, not to the square padding box.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

fn render(inner: &str) -> bare_paint::canvas::Canvas<'static> {
    let html = format!("<style>body {{ margin: 0; background: #fff }} #b {{ position: absolute; left: 10px; top: 10px; width: 100px; height: 100px; border-radius: 40px; overflow: hidden }} #c {{ width: 100px; height: 100px; {inner} }}</style><div id=b><div id=c></div></div>");
    let mut doc = tree::parse(&html);
    let viewport = (150.0, 150.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    capture(&doc, &styles, &layout, 150, 150)
}

#[test]
fn a_solid_child_is_cut_to_the_round_corners() {
    let c = render("background: #f00");
    // The corner pixels are outside the curve: the page shows there.
    for (x, y) in [(11, 11), (108, 11), (108, 108), (11, 108)] {
        assert_eq!(c.pixel(x, y) & 0xffffff, 0xffffff, "({x}, {y})");
    }
    // The middle and the middle of each side stay red.
    for (x, y) in [(60, 60), (60, 11), (11, 60), (108, 60), (60, 108)] {
        assert_eq!(c.pixel(x, y) & 0xffffff, 0xff0000, "({x}, {y})");
    }
}

#[test]
fn a_gradient_child_is_cut_to_the_round_corners() {
    let c = render("background: linear-gradient(#f00, #0f0)");
    for (x, y) in [(11, 11), (108, 108)] {
        assert_eq!(c.pixel(x, y) & 0xffffff, 0xffffff, "({x}, {y})");
    }
    assert_ne!(c.pixel(60, 60) & 0xffffff, 0xffffff);
}

#[test]
fn a_square_box_still_clips_to_its_padding_box() {
    let html = "<style>body { margin: 0; background: #fff } #b { width: 50px; height: 50px; overflow: hidden } #c { width: 100px; height: 100px; background: #f00 }</style><div id=b><div id=c></div></div>";
    let mut doc = tree::parse(html);
    let viewport = (150.0, 150.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let c = capture(&doc, &styles, &layout, 150, 150);
    assert_eq!(c.pixel(0, 0) & 0xffffff, 0xff0000);
    assert_eq!(c.pixel(49, 49) & 0xffffff, 0xff0000);
    assert_eq!(c.pixel(60, 60) & 0xffffff, 0xffffff);
}

#[test]
fn a_fixed_box_inside_is_not_cut_by_the_round_corners() {
    use bare_paint::{Painter, Scroll, View};
    // The fixed box covers the top left corner of the rounded box that clips; the rest of the inside is still cut.
    let html = "<style>body { margin: 0; background: #fff } #b { position: absolute; left: 10px; top: 10px; width: 100px; height: 100px; border-radius: 40px; overflow: hidden } #c { width: 100px; height: 100px; background: #f00 } #f { position: fixed; left: 0; top: 0; width: 30px; height: 30px; background: #00f }</style><div id=b><div id=c></div><div id=f></div></div>";
    let mut doc = tree::parse(html);
    let viewport = (150.0, 150.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let areas = bare_layout::scroll::areas(&doc, &styles, &layout);
    let mut painter = Painter::new();
    painter.build(&doc, &styles, &layout, &areas, (150, 150));
    let mut c = bare_paint::canvas::Canvas::new(150, 150);
    painter.draw_view(&mut c, Some(&View { scroll: &Scroll::default(), areas: &areas, bars: (false, false), fields: None }));
    assert_eq!(c.pixel(12, 12) & 0xffffff, 0x0000ff, "the fixed box shows over the corner");
    assert_eq!(c.pixel(108, 108) & 0xffffff, 0xffffff, "the other corners are still cut");
    assert_eq!(c.pixel(60, 60) & 0xffffff, 0xff0000);
}
