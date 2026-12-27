//! A background and a border with round corners that Chrome 159 draws in one layer, or through a clip.
use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree::parse;

/// Rows of pixels, as (x, y, colors): `rrggbb`, or two digits for a gray one.
fn check(html: &str, chrome: &[(u32, u32, &str)]) {
    let mut doc = parse(&format!("<!doctype html><style>body{{margin:0}}a,svg{{position:absolute;box-sizing:border-box}}</style>{html}"));
    let view = (640.0, 300.0);
    let mut rules = RuleSet::new(view);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, view) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, view);
    let shot = bare_paint::capture(&doc, &styles, &layout, 640, 300);
    let hex = |v: u32| if v >> 8 == v & 0xffff { format!("{:02x}", v & 255) } else { format!("{v:06x}") };
    for &(x, y, want) in chrome {
        let got: Vec<String> = (0..want.split(' ').count() as u32).map(|i| hex(shot.pixel(x + i, y) & 0xff_ffff)).collect();
        assert_eq!(got.join(" "), want, "x {x}, y {y}");
    }
}

#[test]
fn a_clear_border_cuts_the_background_with_soft_edges() {
    let html = "<style>body{margin:0;background:#ebecf0}a{position:absolute;top:10px;width:40px;height:20px;box-sizing:border-box;border-radius:6px;border:1px solid #fff0}</style><a style='left:10px;background:#80808080'></a><a style='left:60px;background:#818b981f'></a><a style='left:110px;background:#818b981f;border-radius:20px'></a><a style='left:210px;background:#818b981f;border-color:transparent'></a><a style='left:310px;background:#80808080;border:0'></a>";
    check(html, &[
        (10, 10, "ebecf0 ebecf0 ebecf0 d6d7da c6c6c9 bababd b5b6b8 b5b6b8 b5b6b8"),
        (10, 11, "ebecf0 e4e5e9 c3c4c6 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8"),
        (10, 12, "ebecf0 c2c2c5 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8"),
        (60, 10, "ebecf0 ebecf0 ebecf0 e5e7eb e1e3e8 e0e2e6 dee0e4 dee0e4 dee0e4"),
        (60, 11, "ebecf0 eaebef e1e3e8 dee0e4 dee0e4 dee0e4 dee0e4 dee0e4 dee0e4"),
        (60, 12, "ebecf0 e1e3e7 dee0e4 dee0e4 dee0e4 dee0e4 dee0e4 dee0e4 dee0e4"),
        (110, 10, "ebecf0 ebecf0 ebecf0 ebecf0 ebecf0 ebecf0 e6e8ec e5e6ea e1e3e7"),
        (110, 11, "ebecf0 ebecf0 ebecf0 ebecf0 e9eaee e1e3e7 dee0e4 dee0e4 dee0e4"),
        (110, 12, "ebecf0 ebecf0 ebecf0 e5e6eb dfe1e5 dee0e4 dee0e4 dee0e4 dee0e4"),
        (310, 10, "ebecf0 ebecf0 ebecf0 d6d7da c6c6c9 bababd b5b6b8 b5b6b8 b5b6b8"),
        (310, 11, "ebecf0 e4e5e9 c4c4c7 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8"),
        (310, 12, "ebecf0 c2c2c5 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8 b5b6b8"),
    ]);
}

#[test]
fn a_background_inside_the_border_goes_through_a_clip() {
    let html = "<style>body{margin:0;background:#ebecf0}a{position:absolute;top:10px;width:40px;height:20px;box-sizing:border-box;border-radius:6px;background:#fff}</style><a style='left:10px;background-clip:padding-box;border:1px solid red'></a><a style='left:60px;background-clip:padding-box;border:1px solid transparent'></a><a style='left:160px;background-clip:content-box;padding:3px'></a><a style='left:210px;background-clip:padding-box;border:1px solid #0003'></a><a style='left:260px;background-clip:content-box;padding:3px;border:1px solid red'></a>";
    check(html, &[
        (10, 11, "ebecf0 ebecf0 f66062 f86162 fcb7b7 fee7e7 ff ff ff"),
        (10, 12, "ebecf0 f66062 f9787a ff ff ff ff ff ff"),
        (60, 11, "ebecf0 ebecf0 ebecf0 f0f1f4 fbfcfc fe ff ff ff"),
        (60, 12, "ebecf0 ebecf0 f5f6f8 ff ff ff ff ff ff"),
        (210, 11, "ebecf0 e5e6ea c9c9cd d0d0d3 f1f2f2 fb ff ff ff"),
        (210, 12, "ebecf0 c7c8cc dbdcde ff ff ff ff ff ff"),
        (163, 13, "ecedf1 f8f8fa fe ff ff ff ff ff"),
        (264, 14, "f2f2f5 fcfcfd ff ff ff ff ff ff"),
    ]);
}

#[test]
fn a_picture_and_a_color_share_a_layer() {
    let html = "<style>body{margin:0;background:#ebecf0}a{position:absolute;top:10px;width:40px;height:20px;box-sizing:border-box;border-radius:6px;background:linear-gradient(#fff,#ccc)}</style><a style='left:60px;background-color:#c40'></a><a style='left:110px;background:linear-gradient(#fff,#ccc),#c40'></a><a style='left:210px;background-color:#c40;border:1px solid #333'></a>";
    check(html, &[
        (60, 10, "ebecf0 ebecf0 ebecf0 f1f2f5 f7f7f8 fc fd fe fd"),
        (60, 11, "ebecf0 ededf1 f6f6f7 fb fb fb fb fb fb"),
        (60, 12, "ebecf0 f5f6f6 f8 f9 f8 f9 f8 f9 f8"),
        (110, 10, "ebecf0 ebecf0 ebecf0 f1f2f5 f7f7f8 fc fd fe fd"),
        (110, 11, "ebecf0 ededf1 f6f6f7 fb fb fb fb fb fb"),
        (110, 12, "ebecf0 f5f6f6 f8 f9 f8 f9 f8 f9 f8"),
        (210, 10, "ebecf0 ebecf0 ebecf0 aaabae 645e5c 423d3b 33 33 33"),
        (210, 11, "ebecf0 ebecf0 7e7571 817874 c6 ea fe fd fe"),
        (210, 12, "ebecf0 7d7470 94 fb fa fb fa fb fa"),
    ]);
}
