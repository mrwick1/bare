//! Where the text of an empty and a filled field is. In Chrome 159 the placeholder has the baseline of the value.
use bare_css::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::tree::parse;

/// The first and the last row with ink inside the borders of the control.
fn rows(html: &str, css: &str) -> (u32, u32) {
    let mut doc = parse(&format!("<!doctype html><body>{html}"));
    let mut rules = RuleSet::new((200.0, 120.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, &format!("body{{margin:0}}input,textarea{{display:block;margin:0;font:20px sans-serif;border:0;width:150px;resize:none}}::placeholder{{color:#000}}{css}"), Origin::Author);
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, (200.0, 120.0));
    let c = bare_paint::capture(&doc, &styles, &layout, 200, 120);
    let ink = |y: &u32| (0..140).any(|x| c.pixel(x, *y) & 0xff < 200);
    ((0..120).find(ink).expect("ink"), (0..120).rev().find(ink).expect("ink"))
}

#[test]
fn a_placeholder_is_where_the_value_is() {
    for css in ["", "input{height:50px;line-height:50px;padding:7px;box-sizing:border-box}", "input{line-height:3}", "input{height:20px;padding:3px}", "input{height:60px}"] {
        assert_eq!(rows("<input placeholder=TxT>", css), rows("<input value=TxT>", css), "{css}");
    }
}

#[test]
fn the_padding_shows_a_line_that_is_taller_than_the_content() {
    let (top, bottom) = rows("<input value=Tg>", "input{box-sizing:border-box;height:20px;padding:6px 0}");
    assert!(top < 6 && bottom >= 14, "{top} {bottom}");
}

#[test]
fn a_placeholder_has_its_own_font_size_on_the_same_baseline() {
    let big = rows("<input placeholder=TxT>", "");
    let small = rows("<input placeholder=TxT>", "input::placeholder{font-size:10px;line-height:4}");
    assert_eq!(small.1, big.1);
    assert!(small.0 > big.0 + 4, "{small:?} {big:?}");
}

#[test]
fn a_textarea_placeholder_wraps_with_its_line_height() {
    let one = rows("<textarea placeholder='TxT'></textarea>", "textarea{line-height:40px;height:100px;padding:0}");
    let two = rows("<textarea placeholder='TxT\nTxT'></textarea>", "textarea{line-height:40px;height:100px;padding:0}");
    assert_eq!((two.0, two.1), (one.0, one.1 + 40));
    let plain = rows("<textarea placeholder='TxT'></textarea>", "textarea{height:100px;padding:0;line-height:normal}");
    assert!(one.0 > plain.0 + 4, "half of the room is above the letters: {one:?} {plain:?}");
}
