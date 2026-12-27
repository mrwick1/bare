//! The pixels of a picture under a round corner, against Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};

const PAGE: u32 = 0x3a_7bd5;

/// The first 7 pixels of the first 2 rows of a circle of 16 by 16 at (20, 20). `{img}` in `body` is a gray picture of that size.
fn draw(body: &str) -> [[u32; 7]; 2] {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0;background:#3a7bd5'>{body}"));
    // The picture is the last node of the page.
    let mut el = doc.root();
    while let Some(n) = doc.last_child(el) {
        el = n;
    }
    doc.set_image(el, Some((16, 16, vec![0xff28_2828; 256].into())));
    let mut rules = RuleSet::new((60.0, 60.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (60.0, 60.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 60, 60);
    [20, 21].map(|y| [20, 21, 22, 23, 24, 25, 26].map(|x| c.pixel(x, y) & 0xff_ffff))
}

const ROUND: &str = "position:absolute;left:20px;top:20px;width:16px;height:16px;border-radius:50%";
const WANT: [[u32; 7]; 2] = [[PAGE, PAGE, PAGE, PAGE, 0x35_68ae, 0x2f_496c, 0x2c_3b51], [PAGE, PAGE, 0x39_78ce, 0x30_4e77, 0x28_282a, 0x28_2828, 0x28_2828]];

#[test]
fn a_round_picture_mixes_with_the_page_once() {
    assert_eq!(draw(&format!("<img style='{ROUND}'>")), WANT);
}

#[test]
fn a_picture_in_a_round_box_that_clips_is_the_same() {
    assert_eq!(draw(&format!("<div style='{ROUND};overflow:hidden'><img style='display:block'></div>")), WANT);
    let green = [[PAGE, PAGE, PAGE, PAGE, 0x2b_7f89, 0x21_6839, 0x21_532a], [PAGE, PAGE, 0x37_7bc8, 0x21_6e43, 0x27_2a27, 0x28_2828, 0x28_2828]];
    assert_eq!(draw(&format!("<div style='{ROUND};overflow:hidden;background:#0f0'><img style='display:block'></div>")), green);
}
