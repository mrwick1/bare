//! The room in a `<select>`, and a space at the end of a box as wide as its content. The numbers are those of Chrome 159.

use crate::block::tests::rect;

#[test]
fn the_padding_of_the_page_adds_to_the_room_of_a_select() {
    let width = |style: &str| rect(&format!("<select id=a style='font-family:monospace;{style}'><option>abcdefghij</option></select>"), "", "a").w;
    assert_eq!(width("padding:0 6px"), width("") + 12.0);
    assert_eq!(width("appearance:none"), width("") - 20.0);
}

#[test]
fn a_space_at_the_end_adds_nothing() {
    for size in ["16px", "17px", "18px"] {
        let html = format!("<div id=a style='float:left;font-size:{size}'><b style='display:inline-block;width:100px'>x</b> </div>");
        assert_eq!(rect(&html, "", "a").w, 100.0, "{size}");
    }
}
