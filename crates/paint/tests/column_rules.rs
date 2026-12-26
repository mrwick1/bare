//! The rules between columns, and `contain: paint`.

use bare_css::cascade::{Origin, RuleSet, Source, Styles, UA_CSS};
use bare_html::dom::Document;
use bare_html::tree;
use bare_layout::fragment::Layout;
use bare_paint::canvas::Canvas;
use bare_paint::Painter;

const RED: u32 = 0xffff_0000;
const BLUE: u32 = 0xff00_00ff;
const WHITE: u32 = 0xffff_ffff;

struct Page {
    doc: Document,
    styles: Styles,
    layout: Layout,
}

fn page(body: &str) -> Page {
    let html = format!("<style>body {{ margin: 0 }} .r {{ width: 50px; height: 50px; background: #f00 }}</style>{body}");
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
    fn paint(&self) -> (Canvas<'static>, Painter) {
        let mut canvas = Canvas::new(300, 300);
        let mut painter = Painter::new();
        painter.paint(&self.doc, &self.styles, &self.layout, &mut canvas);
        (canvas, painter)
    }
}

fn at(c: &Canvas, x: usize, y: usize) -> u32 {
    c.pixels[y * 300 + x]
}

/// How many of the pixels `xs` are blue in the row `y`.
fn blue(c: &Canvas, y: usize, xs: std::ops::Range<usize>) -> usize {
    xs.filter(|&x| at(c, x, y) == BLUE).count()
}

#[test]
fn a_rule_goes_in_the_middle_of_each_gap() {
    let item = "<div style='height: 40px; break-inside: avoid; background: #f00'></div>";
    let html = format!("<div style='width: 280px; columns: 3; column-gap: 20px; column-rule: 4px solid #00f'>{}</div>", item.repeat(3));
    let (c, _) = page(&html).paint();
    // The columns are 80 wide: the gaps are 80..100 and 180..200.
    assert_eq!((blue(&c, 20, 0..300), at(&c, 88, 20), at(&c, 91, 20), at(&c, 190, 39)), (8, BLUE, BLUE, BLUE));
    assert_eq!((at(&c, 87, 20), at(&c, 92, 20), at(&c, 190, 41), at(&c, 40, 20)), (WHITE, WHITE, WHITE, RED));
    // Two items: no rule before a column that is empty.
    let html = format!("<div style='width: 280px; columns: 3; column-gap: 20px; column-rule: 4px solid #00f'>{}</div>", item.repeat(2));
    assert_eq!(blue(&page(&html).paint().0, 20, 0..300), 4);
}

#[test]
fn a_spanning_box_ends_the_rule() {
    let item = "<div style='height: 20px; break-inside: avoid'></div>";
    let html = format!("<div style='width: 220px; columns: 2; column-gap: 20px; column-rule: 4px solid #00f'>{item}{item}<h1 style='column-span: all; margin: 0; height: 30px'></h1>{item}{item}</div>");
    let (c, _) = page(&html).paint();
    assert_eq!([10, 35, 60].map(|y| blue(&c, y, 0..300)), [4, 0, 4]);
}

#[test]
fn a_box_that_contains_paint_clips() {
    let html = |css: &str| format!("<div style='width: 50px; height: 50px; {css}'><div style='width: 100px; height: 20px; background: #f00'></div></div>");
    assert_eq!(at(&page(&html("")).paint().0, 80, 10), RED);
    assert_eq!(at(&page(&html("contain: paint")).paint().0, 80, 10), WHITE);
    assert_eq!(at(&page(&html("contain: content")).paint().0, 40, 10), RED);
}
