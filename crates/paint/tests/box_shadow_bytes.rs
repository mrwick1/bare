//! `box-shadow` and round clips with the bytes of a screenshot of Chrome 159 (headless, no LCD text). Each case is a box of 40 by 30 px at
//! (30, 30), and the rows are the gray of the 24 pixels from x = 16.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

fn rows(css: &str, inner: &str, ys: [u32; 3]) -> [String; 3] {
    let mut doc = tree::parse(&format!("<style>body {{ margin: 0 }} i {{ position: absolute; left: 30px; top: 30px; width: 40px; height: 30px; {css} }} b {{ display: block; height: 30px; background: #000 }}</style><i>{inner}</i>"));
    let viewport = (100.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let shot = capture(&doc, &styles, &layout, 100, 100);
    ys.map(|y| (16..40).map(|x| format!("{:02x}", shot.pixel(x, y) & 0xff)).collect())
}

#[test]
fn square() {
    assert_eq!(rows("box-shadow: 0 0 10px #000", "", [32, 45, 62]), [
        "fffffffefdfaf7f1ebe2d6cabcadffffffffffffffffffff",
        "fffffffefcf8f3ebe2d5c5b39f8affffffffffffffffffff",
        "fffffffffefdfbf9f6f2eee8e2dcd6d0cac4c0bcb9b7b5b4",
    ]);
}

#[test]
fn square_moved() {
    assert_eq!(rows("box-shadow: 1.3px 2.7px 7px #000", "", [32, 45, 62]), [
        "fffffffffffffffffdfbf7f2ebe2ffffffffffffffffffff",
        "fffffffffffffffefaf4ebddcbb5ffffffffffffffffffff",
        "fffffffffffffffffdfaf5eee5dacdc0b2a59a918a868381",
    ]);
}

#[test]
fn square_small() {
    assert_eq!(rows("box-shadow: 0 0 3px #000", "", [32, 45, 62]), [
        "fffffffffffffffffffffdf3d6a3ffffffffffffffffffff",
        "fffffffffffffffffffffdf2d49effffffffffffffffffff",
        "fffffffffffffffffffffffefdfaf7f4f3f2f2f2f2f2f2f2",
    ]);
}

#[test]
fn round_blur() {
    assert_eq!(rows("border-radius: 8px; box-shadow: 0 1.6px 4.8px #000", "", [32, 45, 62]), [
        "fffffffffffffffffffefcf7eee1cfc7f1ffffffffffffff",
        "fffffffffffffffffdf7ebd6b893ffffffffffffffffffff",
        "fffffffffffffffffffffefdfaf5ede2d6c8bbafa59d9996",
    ]);
}

#[test]
fn round_spread() {
    assert_eq!(rows("border-radius: 4px; box-shadow: 0 0 6px 5.5px #000", "", [32, 45, 62]), [
        "fefcf7efe2cfb89c7f6247301e11c9ffffffffffffffffff",
        "fefbf5ebdcc6ac8f70533923140affffffffffffffffffff",
        "fffefcf9f3eaddccb8a28b7561514338312c282625242424",
    ]);
}

#[test]
fn round_wide() {
    assert_eq!(rows("border-radius: 8px; box-shadow: 0 4px 12px #0006", "", [32, 45, 62]), [
        "fffffffffefefdfcfbfaf8f6f4f1eff0fcffffffffffffff",
        "fffefefdfbf9f7f3f0ebe5dfd9d2ffffffffffffffffffff",
        "fffffffefefdfcfaf8f6f3f0ece9e5e1ddd9d5d2ceccc9c7",
    ]);
}

#[test]
fn under_a_card() {
    assert_eq!(rows("border-radius: 8px; background: #fff; box-shadow: 0 4px 12px #0006", "", [33, 45, 62]), [
        "fffffffefefefdfcfaf8f6f4f1eeecf4ffffffffffffffff",
        "fffefefdfbf9f7f3f0ebe5dfd9d2ffffffffffffffffffff",
        "fffffffefefdfcfaf8f6f3f0ece9e5e1ddd9d5d2ceccc9c7",
    ]);
}

#[test]
fn inset_square() {
    assert_eq!(rows("box-shadow: inset 0 2px 5px #000", "", [30, 32, 45]), [
        "ffffffffffffffffffffffffffff2d363e44474949494949",
        "ffffffffffffffffffffffffffff576a7b878e9293939393",
        "ffffffffffffffffffffffffffff95b8d6ebf7fdffffffff",
    ]);
}

#[test]
fn inset_round() {
    assert_eq!(rows("border-radius: 8px; box-shadow: inset 0 2px 5px #000", "", [30, 32, 45]), [
        "ffffffffffffffffffffffffffffffffffffd1856a4f4547",
        "ffffffffffffffffffffffffffffffd85d5364737f878d90",
        "ffffffffffffffffffffffffffff95b8d6ebf7fdffffffff",
    ]);
}

#[test]
fn round_clip() {
    assert_eq!(rows("border-radius: 8px; overflow: hidden", "<b></b>", [30, 32, 45]), [
        "ffffffffffffffffffffffffffffffffffffc7663d130000",
        "ffffffffffffffffffffffffffffffd02700000000000000",
        "ffffffffffffffffffffffffffff00000000000000000000",
    ]);
}
