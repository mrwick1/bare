//! The thumb of the page's scrollbar counts whole pixels of the page, as `scrollHeight` does. Chrome 159 draws the page of 1114.8 px of
//! motherfuckingwebsite.com with the thumb of a page of 1115 px.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_paint::canvas::Canvas;
use bare_paint::{Painter, Scroll, View};

fn thumb_end(height: f32) -> u32 {
    let mut doc = bare_html::tree::parse(&format!("<body style='margin:0'><div style='height:{height}px'></div>"));
    let mut rules = RuleSet::new((385.0, 300.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (385.0, 300.0));
    let areas = bare_layout::scroll::areas(&doc, &styles, &layout);
    let mut painter = Painter::new();
    painter.build(&doc, &styles, &layout, &areas, (400, 300));
    let mut canvas = Canvas::new(400, 300);
    painter.draw_view(&mut canvas, Some(&View { scroll: &Scroll::default(), areas: &areas, bars: (true, false), fields: None }));
    (30..280).find(|&y| canvas.pixel(392, y) & 255 == 0xfc).expect("the end of the thumb")
}

#[test]
fn the_thumb_counts_whole_pixels_of_the_page() {
    // The room is 264 px: 264 * 300 / 984 is 80.49, and with 983.8 it is 80.504.
    assert_eq!(thumb_end(984.0), 98);
    assert_eq!(thumb_end(983.8), 98);
}
