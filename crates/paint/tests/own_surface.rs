//! Boxes that Chrome draws on a surface of their own, against the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_paint::canvas::Canvas;
use bare_paint::{Painter, Scroll, View};

/// The colors of the pixels `at` of a page of 120x100 with the elements `body`.
fn draw<const N: usize>(body: &str, at: [(u32, u32); N]) -> [u32; N] {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;background:#fff'>{body}"));
    let mut rules = RuleSet::new((120.0, 100.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (120.0, 100.0));
    let areas = bare_layout::scroll::areas(&doc, &styles, &layout);
    let mut painter = Painter::new();
    painter.build(&doc, &styles, &layout, &areas, (120, 100));
    let mut c = Canvas::new(120, 100);
    painter.draw_view(&mut c, Some(&View { scroll: &Scroll::default(), areas: &areas, bars: (false, false), fields: None }));
    at.map(|(x, y)| c.pixel(x, y) & 0xff_ffff)
}

const BOX: &str = "left:20px;top:20px;width:54px;height:42px;box-sizing:border-box;border-radius:6px;border:1px solid #333;background:#712cf9";
const EDGE: [(u32, u32); 4] = [(22, 21), (23, 21), (21, 22), (22, 22)];

#[test]
fn the_edge_of_a_surface_is_mixed_with_the_page_at_the_end() {
    let page = [0x7a_7585, 0x56_4183, 0x79_7385, 0x51_2f94];
    let own = [0x7b_7586, 0x57_4082, 0x7a_7487, 0x52_3095];
    assert_eq!(draw(&format!("<div style='position:absolute;{BOX}'></div>"), EDGE), page);
    assert_eq!(draw(&format!("<div style='position:absolute;will-change:transform;{BOX}'></div>"), EDGE), own);
    assert_eq!(draw(&format!("<div style='position:fixed;{BOX}'></div>"), EDGE), own);
}

#[test]
fn a_sticky_box_has_a_surface_only_when_the_page_can_scroll() {
    let page = |rest: u32| draw(&format!("<div style='height:20px'></div><div style='position:sticky;margin-left:20px;{}'></div><p style='height:{rest}px'>", BOX.replace("left:20px;top:20px", "top:0")), [EDGE[0]]);
    assert_eq!(page(0), [0x7a_7585]);
    assert_eq!(page(400), [0x7b_7586]);
}

#[test]
fn a_backdrop_filter_on_a_surface_still_reads_the_page() {
    let body = "<div style='position:absolute;width:120px;height:100px;background:#000'></div><div style='position:fixed;left:20px;top:20px;width:40px;height:40px;";
    assert_eq!(draw(&format!("{body}backdrop-filter:invert(1)'></div>"), [(40, 40), (5, 5)]), [0xff_ffff, 0]);
    // The filter is on a box in the surface.
    let inner = format!("{body}'><div style='width:20px;height:20px;backdrop-filter:invert(1)'></div></div>");
    assert_eq!(draw(&inner, [(25, 25), (50, 50)]), [0xff_ffff, 0]);
}

#[test]
fn a_hidden_menu_does_not_hide_the_box_that_holds_it() {
    let menu = |css: &str| format!("<div style='position:fixed;{BOX}'><div style='width:900px;height:900px;background:red;{css}'></div></div>");
    for css in ["opacity:0", "visibility:hidden"] {
        assert_eq!(draw(&menu(css), EDGE), [0x7b_7586, 0x57_4082, 0x7a_7487, 0x52_3095], "{css}");
    }
    let shown = "<div style='position:fixed;left:20px;top:20px;width:9px;height:9px;visibility:hidden'><div style='width:30px;height:30px;background:#00f;visibility:visible'></div></div>";
    assert_eq!(draw(shown, [(45, 45)]), [0x00_00ff]);
}
