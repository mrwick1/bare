//! A cell with its own `height` moves its content by the room that the content leaves, as in Chrome 159. The `height` is not part of the content.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

fn rects(html: &str, tag: &str) -> Vec<[f32; 4]> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'>{html}"));
    let mut rules = RuleSet::new((1280.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (1280.0, 600.0));
    layout.fragments.iter().filter(|f| doc.is_html(f.node, tag)).map(|f| [f.rect.x, f.rect.y, f.rect.w, f.rect.h]).collect()
}

/// The top of the content of each cell: a block of 20 px in cells with 2 px of padding.
fn tops(cells: &[&str]) -> Vec<f32> {
    let row: String = cells.iter().map(|c| format!("<td style='padding:2px;{c}'><div style='height:20px'></div>")).collect();
    rects(&format!("<table style='border-collapse:collapse'><tr>{row}</table>"), "div").iter().map(|r| r[1]).collect()
}

#[test]
fn the_height_of_a_cell_does_not_move_its_content() {
    assert_eq!(tops(&["height:30px", "height:60px", "", "height:30px;box-sizing:border-box"]), [22.0; 4]);
    assert_eq!(tops(&["height:60px", "height:40px;vertical-align:bottom", "height:40px;vertical-align:top"]), [22.0, 42.0, 2.0]);
}

#[test]
fn a_cell_over_two_rows_too() {
    let r = rects("<table style='border-collapse:collapse'><tr><td rowspan=2 style='padding:2px;height:30px'><div style='height:20px'></div><td style='height:80px'><tr><td style='height:20px'></table>", "div");
    assert_eq!(r[0][1], 42.0);
}
