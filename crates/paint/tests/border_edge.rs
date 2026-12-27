//! The round corners of a box with a background and a border: no background shows around the border. The numbers are from Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

/// The pixels of the row `y` from `x` on, of a box of 40 by 30 at (0, 0).
fn row(css: &str, x: u32, y: u32) -> [u32; 3] {
    let mut doc = parse(&format!("<body style='margin:0'><div style='box-sizing:border-box;width:40px;height:30px;{css}'></div>"));
    let mut rules = RuleSet::new((60.0, 40.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 40.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 40);
    [0, 1, 2].map(|i| c.pixel(x + i, y) & 0xff_ffff)
}

fn near(got: [u32; 3], want: [u32; 3], what: &str) {
    let ok = got.iter().zip(want).all(|(g, w)| [16, 8, 0].iter().all(|s| (g >> s & 255).abs_diff(w >> s & 255) <= 2));
    assert!(ok, "{what}: {got:06x?}, Chrome has {want:06x?}");
}

#[test]
fn a_background_ends_under_the_middle_of_an_opaque_border() {
    near(row("background:#000;border:1px solid #000;border-radius:6px", 3, 0), [0xa6a6a6, 0x3c3c3c, 0x0e0e0e], "black on black");
    let css = "background:#0f0;border:1px solid #f00;border-radius:6px";
    near(row(css, 3, 0), [0xffa6a6, 0xf4453b, 0xf6160e], "the top");
    near(row(css, 2, 1), [0xe96853, 0xab6713, 0x45b900], "the second row");
    near(row("background:#0f0;border:3px solid #f00;border-radius:12px", 4, 2), [0xffb3b3, 0xff0a0a, 0xff0000], "a wide border");
}

#[test]
fn a_border_that_shows_the_background_has_one_edge_with_it() {
    let css = "background:#000;border:1px solid rgba(0,0,0,.5);border-radius:6px";
    near(row(css, 3, 0), [0xa1a1a1, 0x515151, 0x191919], "black");
    near(row("background:#0f0;border:1px solid rgba(0,0,0,.2);border-radius:6px", 10, 0), [0x00cc00; 3], "the top");
    // The middle of the row and the outside.
    near(row(css, 20, 15), [0; 3], "inside");
    near(row(css, 40, 15), [0xffffff; 3], "outside");
}

#[test]
fn a_shadow_alone_keeps_its_corners() {
    near(row("background:#0f0;border-radius:6px", 3, 0), [0xa2ffa2, 0x52ff52, 0x1aff1a], "no border");
}
