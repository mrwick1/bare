//! Line breaks next to pictures and `inline-block` boxes in text that does not wrap. The places are what Chrome 159 gives (2026-12-27).

use crate::block::tests::rect;

const CSS: &str = "p { width:80px; margin:0 } i { display:inline-block; width:36px; height:12px } .n { white-space:nowrap }";

/// The place of the element `x`, from the top left of the paragraph.
fn at(html: &str) -> (f32, bool) {
    let r = rect(&format!("<body style='margin:0'>{html}"), CSS, "x");
    (r.x, r.y > 15.0)
}

#[test]
fn no_break_next_to_a_box_in_text_that_does_not_wrap() {
    assert_eq!(at("<p class=n><i></i><i></i><i id=x></i></p>"), (72.0, false));
    assert_eq!(at("<p><i></i><i></i><i id=x></i></p>"), (0.0, true));
    let (x, down) = at("<p class=n>aaaaaaaaaaa<i id=x></i></p>");
    assert!(x > 70.0 && !down);
    let (x, down) = at("<p class=n><i></i> <i></i> <i id=x></i> </p>");
    assert!(x > 78.0 && !down);
}

#[test]
fn a_break_where_one_side_wraps() {
    assert_eq!(at("<p>aaaaaaaa<span class=n><i id=x></i><i></i></span></p>"), (0.0, true));
    assert_eq!(at("<p><span class=n><i></i><i></i></span><b id=x style='display:inline-block'>text</b></p>"), (0.0, true));
    assert_eq!(at("<p class=n>aaaa<span style='white-space:normal'>bbb bbb bbb</span><i id=x></i></p>").0, 0.0);
}

#[test]
fn the_width_for_a_line_that_does_not_break() {
    let min = "<div style='width:min-content' id=x>";
    assert_eq!(rect(&format!("{min}<span class=n><i></i><i></i></span></div>"), CSS, "x").w, 72.0);
    assert_eq!(rect(&format!("{min}<i></i><i></i></div>"), CSS, "x").w, 36.0);
}

#[test]
fn a_space_at_the_end_does_not_send_the_last_word_down() {
    let wide = rect("<div style='float:left' id=x>aaaa <span class=n>bbbb</span></div>", CSS, "x").w;
    let html = format!("<div style='width:{wide}px' id=x>aaaa <span class=n>bbbb </span></div>");
    assert!(rect(&html, CSS, "x").h < 25.0);
}
