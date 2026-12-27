//! A box that turns goes to whole pixels before the turn, as in Chrome (the arrow of the banner on pypi.org).

use bare_css::cascade::{Origin, RuleSet, Source, Styles, UA_CSS};
use bare_html::dom::Document;
use bare_html::tree;
use bare_layout::fragment::Layout;
use bare_paint::canvas::Canvas;
use bare_paint::Painter;

const RED: u32 = 0xffff_0000;

struct Page {
    doc: Document,
    styles: Styles,
    layout: Layout,
}

fn page(body: &str) -> Page {
    let html = format!("<style>body {{ margin: 0 }}</style>{body}");
    let mut doc = tree::parse(&html);
    let viewport = (300.0, 300.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    Page { doc, styles, layout }
}

impl Page {
    fn paint(&self) -> Canvas<'static> {
        let mut canvas = Canvas::new(300, 300);
        let mut painter = Painter::new();
        painter.paint(&self.doc, &self.styles, &self.layout, &mut canvas);
        canvas
    }
}

/// The first and the last red row in the column `x`, and the same for the columns in the row `y`.
fn red(c: &Canvas, x: usize, y: usize) -> [usize; 4] {
    let at = |x: usize, y: usize| c.pixels[y * 300 + x] == RED;
    let ends = |f: &dyn Fn(usize) -> bool| [(0..300).find(|&i| f(i)).expect("red"), (0..300).rfind(|&i| f(i)).expect("red")];
    let ([a, b], [c, d]) = (ends(&|i| at(x, i)), ends(&|i| at(i, y)));
    [a, b, c, d]
}

#[test]
fn a_turned_box_is_where_the_box_is_without_the_turn() {
    for (top, left) in [(50.65625, 20.0), (50.34375, 20.40625), (50.25, 20.75)] {
        let of = |turn: &str| {
            let p = page(&format!("<div style='position: absolute; top: {top}px; left: {left}px; width: 16px; height: 16px; background: #f00; {turn}'></div>"));
            red(&p.paint(), 28, 58)
        };
        for turn in ["rotate(180deg)", "rotate(90deg)", "scaleX(-1)", "scaleY(-1)"] {
            assert_eq!(of(&format!("transform: {turn}")), of(""), "{turn} at {top} {left}");
        }
    }
}

#[test]
fn layout_keeps_the_part_of_a_pixel() {
    let p = page("<div style='position: absolute; top: 50.65625px; left: 20px; width: 16px; height: 16px; transform: rotate(180deg)'></div>");
    let b = bare_css::transform::bounds(p.layout.turns[0].m, [20.0, 50.65625, 36.0, 66.65625]);
    assert_eq!(b, [20.0, 50.65625, 36.0, 66.65625]);
}
