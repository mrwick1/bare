//! The number and the place of a list marker when boxes that lay out other list items come before its line.

use crate::block::tests::run;
use crate::fragment::Kind;

/// The number and the `y` of each marker, by the order of the boxes.
fn markers(html: &str, css: &str) -> Vec<(i32, f32)> {
    let layout = run(html, css).1;
    layout.fragments.iter().filter_map(|f| if let Kind::Marker { number } = f.kind { Some((number, f.rect.y)) } else { None }).collect()
}

fn numbers(html: &str) -> Vec<i32> {
    let mut n: Vec<i32> = markers(html, "body { margin: 0 }").iter().map(|m| m.0).collect();
    n.sort();
    n
}

#[test]
fn boxes_inside_an_item_do_not_change_its_number() {
    let inner = "<ol start=50><li>x</ol>";
    for open in ["<div style='display:inline-block'>", "<div style='float:left'>", "<div style='display:inline-flex'>"] {
        assert_eq!(numbers(&format!("<ol><li>a<li>{open}{inner}</div> b</ol>")), [1, 2, 50], "{open}");
    }
    // The flex container takes no marker: it stays at the top of the item, with the number of the item.
    assert_eq!(numbers("<ol><li>a<li><div style='display:flex'><i>b</i></div></ol>"), [1, 2]);
}

#[test]
fn list_items_in_an_inline_box_count_from_one() {
    assert_eq!(numbers("<ol><li>a<li>b</ol><div><span><li>x</li><li>y</li></span></div>"), [1, 1, 2, 2]);
    assert_eq!(numbers("<div><span><li>x</li><b><li>in</li></b><li>y</li></span></div>"), [1, 1, 2]);
}

/// A container lays the item out two times. The offset of a box around the item moves the box, and the marker with it, once.
#[test]
fn an_inside_marker_moves_once_with_a_box_around_it() {
    let css = "body { margin: 0 } .r { display: flex } .p { position: relative; top: 30px } li { list-style: decimal inside }";
    let got = markers("<div class=r><div class='r p'><div><li>x</li></div></div><div style='height:90px'></div></div>", css);
    assert_eq!(got, [(1, 30.0)]);
}
