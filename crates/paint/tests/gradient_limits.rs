//! CSS gradients with very large values: they are drawn or left out, with no panic.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

fn render(style: &str) -> Canvas<'static> {
    let mut doc = tree::parse(&format!("<style>body {{ margin: 0 }} #b {{ position: absolute; left: 10px; top: 10px; width: 80px; height: 40px; {style} }}</style><div id=b></div>"));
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
    let mut canvas = Canvas::new(100, 60);
    Painter::new().paint(&doc, &styles, &layout, &mut canvas);
    canvas
}

/// A tile far larger than the box: the box shows the start of the gradient.
#[test]
fn a_huge_tile_is_still_drawn() {
    for size in ["3000000000px 40px", "2147483000px 2147483000px", "1e39px 1e39px"] {
        for repeat in ["repeat", "no-repeat"] {
            let c = render(&format!("background: linear-gradient(90deg, red, red); background-size: {size}; background-repeat: {repeat}"));
            assert_eq!(c.pixel(20, 20), 0xff_ff0000, "{size} {repeat}");
        }
    }
}

#[test]
fn huge_stops_and_radii_do_not_panic() {
    for image in [
        "repeating-linear-gradient(45deg, red -1e39px, blue 1e39px)",
        "linear-gradient(45deg, red, blue 1e39px, red, blue 1e39px)",
        "repeating-radial-gradient(1e39px at 1e39px 1e39px, red, 20%, blue 1px)",
        "repeating-conic-gradient(from 1e39deg at 1e39px 0, red, blue 1e39%)",
    ] {
        render(&format!("background-image: {image}"));
    }
}
