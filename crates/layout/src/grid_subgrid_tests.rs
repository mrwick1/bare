//! `subgrid`: a grid that takes the tracks of its parent. A letter is 9.6px wide.

use crate::block::tests::rect;

fn at(css: &str, html: &str, id: &str) -> (f32, f32, f32, f32) {
    let r = rect(html, &format!("body {{ margin: 0 }} {css}"), id);
    let round = |v: f32| (v * 10.0).round() / 10.0;
    (round(r.x), round(r.y), round(r.w), round(r.h))
}

const PAGE: &str = "<div id=g><div id=s><div id=a>aa</div><div id=b>b</div></div><div id=t><div id=c>c</div><div id=d>dddd</div></div></div>";

#[test]
fn the_items_share_the_columns_of_the_parent() {
    let css = "#g { display: grid; grid-template-columns: auto auto; width: max-content; column-gap: 10px } #s, #t { display: grid; grid-column: span 2; grid-template-columns: subgrid }";
    // Without `subgrid` the second row would start its second column at 9.6 + 10.
    assert_eq!(at(css, PAGE, "b").0, 29.2);
    assert_eq!((at(css, PAGE, "d").0, at(css, PAGE, "d").2), (29.2, 38.4));
    assert_eq!(at(css, PAGE, "g").2, 67.6);
    // The padding of one subgrid is a part of the edge columns, for both.
    let padded = format!("{css} #s {{ padding: 0 5px }}");
    assert_eq!((at(&padded, PAGE, "a").0, at(&padded, PAGE, "b").0, at(&padded, PAGE, "d").0), (5.0, 34.2, 34.2));
}

#[test]
fn the_items_share_the_rows_of_the_parent() {
    let css = "#g { display: grid; grid-template-columns: 50px 50px; row-gap: 4px } #s, #t { display: grid; grid-row: span 2; grid-template-rows: subgrid } #a { height: 30px } #d { height: 50px }";
    assert_eq!((at(css, PAGE, "b").1, at(css, PAGE, "d").1), (34.0, 34.0));
    assert_eq!((at(css, PAGE, "b").3, at(css, PAGE, "g").3), (50.0, 84.0));
}

#[test]
fn both_sides_and_a_subgrid_in_a_subgrid() {
    let html = "<div id=g><div id=s><div id=t><div id=a>aaa</div><div id=b style='height:20px'></div></div></div><div id=z></div></div>";
    let css = "#g { display: grid; grid-template: auto auto / auto 40px; width: max-content } #s, #t { display: grid; grid-area: 1 / 1 / span 2 / span 2; grid-template: subgrid / subgrid } #b { grid-area: 2 / 2 } #z { grid-area: 2 / 1 }";
    assert_eq!(at(css, html, "b").0, 28.8);
    assert_eq!(at(css, html, "z").2, 28.8);
    assert_eq!(at(css, html, "z").3, 20.0);
    assert_eq!(at(css, html, "b").1, at(css, html, "z").1);
}

#[test]
fn names_come_from_the_parent_and_from_the_list() {
    let css = "#g { display: grid; grid-template-columns: 10px [mid] 20px 30px; grid-template-areas: 'x y z' } #s { display: grid; grid-column: 1 / -1; grid-template-columns: subgrid [] [] [last] }";
    let one = |place: &str| at(css, &format!("<div id=g><div id=s><div id=a style='grid-column: {place}'></div></div></div>"), "a").0;
    assert_eq!((one("mid"), one("last"), one("z"), one("-2")), (10.0, 30.0, 30.0, 30.0));
}

#[test]
fn an_item_past_the_end_goes_in_the_last_track() {
    let css = "#g { display: grid; grid-template-columns: 10px 20px } #s { display: grid; grid-column: 1 / 3; grid-template-columns: subgrid } #a { grid-column: 5 }";
    assert_eq!(at(css, "<div id=g><div id=s><div id=a></div></div></div>", "a").0, 10.0);
    // With no grid around it, `subgrid` is `none`.
    assert_eq!(at("#s { display: grid; width: 90px; grid-template-columns: subgrid }", "<div id=s><div id=a></div></div>", "a").2, 90.0);
}
