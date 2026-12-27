//! A gradient whose painted box is larger than one tile (a box with a border): Chrome 159 draws one tile as a picture and repeats it, so the
//! dither starts at the corner of the tile. The bytes are of a screenshot of Chrome 159 (headless, no LCD text).

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The pixels of row `y` of a box at x = `x`, `w` wide, as hex digits.
fn rows(css: &str, x: u32, w: u32, ys: [u32; 2]) -> [String; 2] {
    let mut doc = tree::parse(&format!("<style>body {{ margin: 0 }} i {{ position: absolute; left: {x}px; top: 3px; width: 24px; height: 6px; background-image: linear-gradient(135deg, #bcc1cd, #fff); {css} }}</style><i></i>"));
    let viewport = (300.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let shot = capture(&doc, &styles, &layout, 300, 100);
    ys.map(|y| (x..x + w).map(|x| format!("{:06x}", shot.pixel(x, y) & 0xff_ffff)).collect())
}

#[test]
fn a_translucent_border_shows_the_repeated_tile() {
    let got = rows("border-top: 1px solid #0001", 3, 24, [3, 5]);
    assert_eq!(got[0], "bbbfc8bdc1c9c0c4ccc2c5cdc4c7cfc5c9d0c8cbd2cacdd3cccfd4ced1d6d1d2d8d2d4d9d4d6dbd6d8dcd9dbdfdbdce0dddfe1dfe0e2e1e2e4e3e4e6e5e6e7e7e8e9eaeaebececec");
    assert_eq!(got[1], "c0c5d0c2c7d2c5c9d4c7cbd5c9cdd7cbcfd8ced2dbd0d4dcd2d6ded4d7dfd7dae1d9dce3dbdee4dde0e6e0e2e8e2e4e9e4e6ebe6e8ece9ebefebecf0edeff2eff0f3f2f3f5f4f5f7");
}

#[test]
fn an_opaque_border_hides_its_side() {
    // The box that is painted ends at the opaque side, so nothing repeats.
    let got = rows("border-top: 1px solid #abc", 43, 24, [3, 4]);
    assert_eq!(got[0], "aabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbccaabbcc");
    assert_eq!(got[1], "bfc4cfc0c5d0c3c7d2c5c9d3c8ccd6c9cdd7ccd0d9ced1dad1d4dcd2d5ddd5d8e0d7dae1d9dce3dbdde4dee0e6dfe2e7e2e5eae4e6ebe7e9ede8eaeeebedf0edeef1f0f1f4f1f2f5");
}

#[test]
fn a_translucent_tile_repeats_under_the_border() {
    let got = rows("border: 2px solid #abc8; background-image: linear-gradient(90deg, #bcc1cd40, #f009)", 83, 28, [3, 5]);
    assert_eq!(got[0], "d298a1d2959ecad2ddcbd0dacbcdd7cbcbd5cbc7d1ccc5cfccc2cccdc0caccbdc7cdbbc4cdb7c1ceb5bfceb2bccfafb9cfadb6d0abb4cfa7b1d0a5aed0a2abd1a0a9d19da6d19aa3d298a1d2959ecad2ddcbd0da");
    assert_eq!(got[1], "d298a1d2959eeeecefefe7e9f0e1e4f1dcdef1d5d7f3d1d3f3caccf4c5c7f3bec0f5babbf5b3b5f6aeaff7a8a9f8a2a4f89c9dfa9899f99192fb8b8cfa8585fd8181fc7a7afd7475fe6f6fff6a6acad2ddcbd0da");
}
