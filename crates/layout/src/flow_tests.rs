//! Vertical text: a line goes down the page, and `turn` puts each box in its place.
use crate::block::tests::dump;

/// The lines of the dump that name `what`, without the spaces in front.
fn at(html: &str, css: &str, what: &str) -> Vec<String> {
    let all = dump(html, &format!("body {{ margin: 0; font: 20px/30px sans-serif }} {css}"));
    all.lines().map(str::trim).filter(|l| l.contains(what)).map(String::from).collect()
}

const PAGE: &str = "<div id=o><p id=a>Wil Wil</p><p id=b>Wil</p></div>";

fn css(mode: &str) -> String {
    format!("#o {{ writing-mode: {mode}; height: 200px; width: 300px; padding: 5px 10px 15px 20px }} p {{ margin-block: 7px; margin-inline-start: 3px }}")
}

#[test]
fn the_blocks_go_across_and_the_lines_go_down() {
    let of = |mode, what| at(PAGE, &css(mode), what);
    assert_eq!(of("vertical-rl", "p#"), ["p#a 283,8 30x197", "p#b 246,8 30x197"]);
    assert_eq!(of("vertical-lr", "p#"), ["p#a 27,8 30x197", "p#b 64,8 30x197"]);
    // The start of a line is at the bottom.
    assert_eq!(of("sideways-lr", "p#"), ["p#a 27,5 30x197", "p#b 64,5 30x197"]);
    assert_eq!(of("sideways-lr", "\"Wil\""), ["\"Wil\" 65,173.07813 27x28.921875"]);
    assert_eq!(of("vertical-rl", "#o"), ["div#o 0,0 330x220"]);
}

#[test]
fn an_auto_box_is_as_wide_as_its_lines() {
    let html = "<div id=o style='writing-mode:vertical-rl'>Wil Wil</div><div id=n>x</div>";
    assert_eq!(at(html, "", "div#"), ["div#o 0,0 30x63.046875", "div#n 0,63.046875 800x30"]);
    assert_eq!(at(html, "#o { height: 40px }", "div#o"), ["div#o 0,0 60x40"]);
    // An inline box with vertical text is an inline-block.
    assert_eq!(at("a<span id=s style='writing-mode:vertical-lr'>Wil</span>", "", "span"), ["span#s 11.234375,0 30x28.921875"]);
}

#[test]
fn a_horizontal_box_in_vertical_text_is_laid_out_as_usual() {
    let html = "<div id=o style='writing-mode:vertical-rl;height:100px'><div id=n style='writing-mode:horizontal-tb;width:50px'>Wil Wil</div></div>";
    assert_eq!(at(html, "", "div#"), ["div#o 0,0 50x100", "div#n 0,0 50x60"]);
}

#[test]
fn the_root_takes_the_mode_of_the_body_and_starts_at_the_right() {
    let css = "body { writing-mode: vertical-rl }";
    assert_eq!(at("<p id=a>Wil</p>", css, "html"), ["html 730,0 70x600"]);
}

#[test]
fn letters_that_stand_take_a_line_height_each() {
    let html = "<div id=o style='writing-mode:vertical-rl;text-orientation:upright'>Wil</div>";
    assert_eq!(at(html, "", "div#o"), ["div#o 0,0 30x81.734375"]);
    let html = "<div id=o style='writing-mode:vertical-rl'>a<b id=s style='text-combine-upright:all'>26</b></div>";
    assert_eq!(at(html, "", "b#s"), ["b#s 5.5,11.234375 20x20"]);
}

#[test]
fn positions_and_moves_are_those_of_the_page() {
    let css = "#o { writing-mode: vertical-rl; width: 200px; height: 100px; position: relative } #r { position: relative; left: 5px; top: 3px } #x { position: absolute; right: 10px; bottom: 20px; width: 30px; height: 40px }";
    let html = "<div id=o><div id=r>Wil</div><div id=x></div></div>";
    assert_eq!(at(html, css, "div#"), ["div#o 0,0 200x100", "div#r 175,3 30x100", "div#x 160,40 30x40"]);
}
