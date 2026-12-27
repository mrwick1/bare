//! A `position: fixed` box is always a stacking context: a box around it that clips does not cut what is in it, and the page does not move it.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_layout::scroll::areas;
use bare_paint::canvas::Canvas;
use bare_paint::{Painter, Scroll, View};

#[test]
fn the_inside_of_a_fixed_box_escapes_the_clip_around_it() {
    for clip in ["overflow-x: clip", "overflow: hidden", ""] {
        let mut doc = tree::parse(&format!(
            "<style>body {{ margin: 0 }}</style><div style='{clip}'><div style='position: fixed; top: 0; bottom: 0; width: 50px'>\
             <div style='position: absolute; inset: 0; overflow-y: auto; scrollbar-width: none'><p style='margin: 0; height: 500px; background: #00f'></p></div></div>\
             <div style='height: 40px'></div></div><div style='width: 1px; height: 300px'></div>"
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
        for y in [0.0, 30.0] {
            let mut canvas = Canvas::new(100, 100);
            painter.draw_view(&mut canvas, Some(&View { scroll: &Scroll { y, ..Scroll::default() }, areas: &areas, bars: (false, false), fields: None }));
            for row in [5, 90] {
                assert_eq!(canvas.pixel(20, row), 0xff00_00ff, "{clip:?}, scrolled by {y}, row {row}");
            }
        }
    }
}
