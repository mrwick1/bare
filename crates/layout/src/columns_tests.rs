//! Columns, containment, and the content sizes as a width.

use crate::block::tests::{rect, run};
use crate::fragment::{Kind, Rect};

const BASE: &str = "body { margin: 0; font: 10px/10px monospace } ";

/// The place of each text piece.
fn lines(html: &str, css: &str) -> Vec<(f32, f32)> {
    run(html, &format!("{BASE}{css}")).1.fragments.iter().filter(|f| matches!(f.kind, Kind::Text { .. })).map(|f| (f.rect.x, (f.rect.y / 10.0).round())).collect()
}

fn at(html: &str, css: &str, id: &str) -> Rect {
    rect(html, &format!("{BASE}{css}"), id)
}

const FOUR: &str = "<div id=c><p>a</p><p>b</p><p>c</p><p>d</p></div>";

#[test]
fn columns_share_the_content_evenly() {
    let css = "p { margin: 0 } #c { width: 110px; columns: 2; column-gap: 10px }";
    assert_eq!(lines(FOUR, css), [(0.0, 0.0), (0.0, 1.0), (60.0, 0.0), (60.0, 1.0)]);
    assert_eq!(at(FOUR, css, "c").h, 20.0);
    // Three columns for four rows: two, two, and nothing.
    assert_eq!(lines(FOUR, "p { margin: 0 } #c { width: 110px; columns: 3; column-gap: 10px }").len(), 4);
}

#[test]
fn a_column_width_gives_the_count() {
    let css = |w: &str| format!("p {{ margin: 0 }} #c {{ width: 110px; column-gap: 10px; column-width: {w} }}");
    assert_eq!(lines(FOUR, &css("50px"))[2], (60.0, 0.0));
    assert_eq!(lines(FOUR, &css("51px"))[2], (0.0, 2.0));
}

#[test]
fn a_height_with_auto_fill_fills_one_column_first() {
    let css = "p { margin: 0 } #c { width: 110px; columns: 2; column-gap: 10px; height: 30px; column-fill: auto }";
    assert_eq!(lines(FOUR, css), [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (60.0, 0.0)]);
}

#[test]
fn the_lines_of_a_block_go_on_in_the_next_column() {
    let html = "<div id=c><p id=p>aa bb cc dd</p></div>";
    let css = "p { margin: 0; background: red } #c { width: 30px; columns: 2; column-gap: 6px }";
    assert_eq!(lines(html, css), [(0.0, 0.0), (0.0, 1.0), (18.0, 0.0), (18.0, 1.0)]);
    let (doc, layout) = run(html, &format!("{BASE}{css}"));
    let p = crate::block::tests::find(&doc, "p");
    let boxes: Vec<Rect> = layout.fragments.iter().filter(|f| f.node == p && f.kind == Kind::Box).map(|f| f.rect).collect();
    assert_eq!(boxes, [Rect { x: 0.0, y: 0.0, w: 12.0, h: 20.0 }, Rect { x: 18.0, y: 0.0, w: 12.0, h: 20.0 }]);
}

#[test]
fn breaks_and_boxes_that_stay_whole() {
    let css = "p { margin: 0 } #c { width: 110px; columns: 2; column-gap: 10px } ";
    let html = "<div id=c><p>a</p><p class=x>b</p><p>c</p><p>d</p></div>";
    assert_eq!(lines(html, &format!("{css} .x {{ break-before: column }}"))[1], (60.0, 0.0));
    let html = "<div id=c><div class=x><p>a</p><p>b</p><p>c</p></div><p>d</p></div>";
    assert_eq!(lines(html, &format!("{css} .x {{ break-inside: avoid }}")), [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (60.0, 0.0)]);
}

#[test]
fn a_box_can_span_all_columns() {
    let html = "<div id=c><p>a</p><p>b</p><h1 id=h>t</h1><p>c</p><p>d</p></div><i id=after>x</i>";
    let css = "p, h1 { margin: 0; font: inherit } h1 { column-span: all } #c { width: 110px; columns: 2; column-gap: 10px }";
    assert_eq!(lines(html, css), [(0.0, 0.0), (60.0, 0.0), (0.0, 1.0), (0.0, 2.0), (60.0, 2.0), (0.0, 3.0)]);
    assert_eq!(at(html, css, "h").w, 110.0);
}

#[test]
fn the_content_sizes_are_widths() {
    let w = |css: &str| at("<div id=a>aaa bbbbb</div>", &format!("#a {{ {css} }}"), "a").w.round();
    assert_eq!(w("width: min-content"), 30.0);
    assert_eq!(w("width: max-content"), 54.0);
    assert_eq!(w("width: fit-content"), 54.0);
    assert_eq!(w("width: fit-content; padding: 0 5px; box-sizing: border-box"), 64.0);
    assert_eq!(w("max-width: min-content"), 30.0);
    assert_eq!(w("width: 10px; min-width: max-content"), 54.0);
    assert_eq!(w("position: absolute; left: 0; right: 0; width: fit-content"), 54.0);
    let html = "<div style='display: flex; width: 200px'><div id=a>aaa bbbbb</div></div>";
    assert_eq!(at(html, "#a { width: min-content }", "a").w.round(), 30.0);
    let html = "<div style='width: 40px'><div id=a>aaa bbbbb</div></div>";
    assert_eq!(at(html, "#a { width: fit-content }", "a").w.round(), 40.0);
}

#[test]
fn contained_boxes_do_not_take_the_size_of_their_content() {
    let r = |css: &str| at("<div id=a><p>aaa</p></div>", &format!("p {{ margin: 5px 0 }} #a {{ {css} }}"), "a");
    assert_eq!(r("").h, 10.0);
    assert_eq!(r("contain: layout").h, 20.0);
    assert_eq!(r("contain: size").h, 0.0);
    assert_eq!(r("contain: strict; contain-intrinsic-size: 30px 40px").h, 40.0);
    assert_eq!(r("contain: size; contain-intrinsic-size: 30px 40px; float: left").w, 30.0);
    assert_eq!(r("container-type: inline-size; float: left").w, 0.0);
    assert_eq!(r("content-visibility: hidden").h, 0.0);
    assert!(lines("<div id=a><p>aaa</p></div>", "#a { content-visibility: hidden }").is_empty());
}
