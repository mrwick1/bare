//! Round borders with sides of different colors, against the pixels of Chrome 159.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_paint::canvas::Canvas;

fn draw(body: &str) -> Canvas<'static> {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><body style='margin:0'>{body}"));
    let sheet = {
        let at = body.find("<style>").map(|i| i + 7);
        at.map_or(String::new(), |i| body[i..body.find("</style>").unwrap()].to_string())
    };
    let mut rules = RuleSet::new((200.0, 100.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, "div{position:absolute;left:5px;top:5px;width:60px;height:40px;box-sizing:border-box}", Origin::Author);
    rules.add(&mut doc, &sheet, Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (200.0, 100.0));
    bare_paint::capture(&doc, &styles, &layout, 200, 100)
}

fn row(c: &Canvas<'_>, y: u32, xs: &[u32]) -> Vec<u32> {
    xs.iter().map(|&x| c.pixel(x, y) & 0xff_ffff).collect()
}

#[test]
fn two_colors_share_a_corner_along_its_diagonal() {
    let c = draw("<div style='border:1px solid;border-color:#f00 #0a0 #00f;border-radius:3px'></div>");
    assert_eq!(row(&c, 5, &[5, 6, 7, 8]), [0xf3_efe7, 0xff_5d5d, 0xff_1717, 0xff_0000]);
    assert_eq!(row(&c, 6, &[5, 6, 7, 8]), [0x58_c758, 0xaa_aa71, 0xff_d8d8, 0xff_ffff]);
    assert_eq!(row(&c, 7, &[5, 6, 7, 8]), [0x0f_af0f, 0xd8_f2d8, 0xff_ffff, 0xff_ffff]);
}

#[test]
fn an_inset_border_changes_its_tone_on_the_diagonal() {
    let c = draw("<div style='border:5px inset #888;border-radius:3px'></div>");
    assert_eq!(row(&c, 6, &[5, 6, 63, 64]), [0x4c_4c4c, 0x34_3434, 0x89_8989, 0xbb_bbbb]);
    assert_eq!(row(&c, 7, &[6, 7, 61, 62, 63]), [0x34_3434, 0x34_3434, 0x34_3434, 0x89_8989, 0xdd_dddd]);
}

#[test]
fn a_round_groove_has_the_smaller_half_outside() {
    let c = draw("<div style='border:5px groove #888;border-radius:9px'></div>");
    assert_eq!([5, 6, 7, 9].map(|y| c.pixel(30, y) & 0xff_ffff), [0x34_3434, 0x34_3434, 0xdd_dddd, 0xdd_dddd]);
    // One pixel has no room for two tones.
    let c = draw("<div style='border:1px groove #888;border-radius:9px'></div>");
    assert_eq!(c.pixel(30, 5) & 0xff_ffff, 0x88_8888);
}

#[test]
fn a_border_thicker_than_the_radius_keeps_the_background() {
    let c = draw("<div style='border:5px solid #888;border-radius:1px;background:#0f0'></div>");
    assert_eq!(row(&c, 20, &[7, 30]), [0x88_8888, 0x00_ff00]);
}

#[test]
fn a_control_with_a_border_of_the_page_loses_the_native_look() {
    let top = |css: &str| draw(&format!("<style>input{{position:absolute;left:5px;top:5px;margin:0}}{css}</style><input>")).pixel(30, 5) & 0xff_ffff;
    assert_eq!(top(""), 0x76_7676);
    // Also when the value is the one it had.
    assert_eq!(top("input{border-radius:0}"), 0x21_2121);
    assert_eq!(top("input{background:#fff}"), 0x21_2121);
}

#[test]
fn the_background_of_an_inline_box_covers_the_letter_before_it() {
    let c = draw("<p style='position:absolute;margin:0;font:40px/40px serif'>M<span style='background:#0f0;margin-left:-20px;color:transparent'>MM</span></p>");
    let (y, n) = (20, (0..200).filter(|&x| c.pixel(x, 20) & 0xff_ffff == 0x00_ff00).count());
    let first = (0..200).find(|&x| c.pixel(x, y) & 0xff_ffff == 0x00_ff00).unwrap() as usize;
    assert!(n > 40 && (first..first + n).all(|x| c.pixel(x as u32, y) & 0xff_ffff == 0x00_ff00), "from {first}, {n} green pixels");
}
