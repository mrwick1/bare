//! Old markup: `<br clear>` and `align`, which also moves the blocks in an element. The numbers come from Chrome.

use crate::block::tests::rect;

const BOX: &str = "div { width: 60px; height: 30px } .f { float: left } #x { background: red } body { margin: 0; line-height: 20px }";

#[test]
fn a_br_with_clear_puts_the_next_line_below_the_floats() {
    for br in ["<br clear=all>", "<br clear=left>", "<br style='clear:both'>"] {
        let html = format!("<div class=f></div>a{br}<span id=x>b</span>");
        let r = rect(&html, BOX, "x");
        // The text is 22 px high in a line of 20 px, so it starts 1 px above its line.
        assert_eq!((r.x, r.y), (0.0, 29.0), "{br} {r:?}");
    }
    assert_eq!(rect("<div class=f></div>a<br clear=right><span id=x>b</span>", BOX, "x").x, 60.0);
}

#[test]
fn center_moves_the_blocks_in_it() {
    let x = |html: &str| rect(html, BOX, "x").x;
    assert_eq!(x("<center><div id=x></div></center>"), 370.0);
    assert_eq!(x("<h1 align=center></h1><section style='text-align:center'><div id=x></div></section>"), 0.0);
    // An `auto` margin wins.
    assert_eq!(x("<center><div id=x style='margin-left:auto'></div></center>"), 740.0);
}
