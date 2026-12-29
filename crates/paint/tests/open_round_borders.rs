//! A round solid border with a side that is not there, with the pixels of Chrome 159. The sides in one color meet without a seam.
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
fn boxes() {
    let html = "<a style='left:10px;top:10px;width:60px;height:60px;border:1px solid #000;border-left:0;border-radius:18px'></a><a style='left:80px;top:10px;width:60px;height:60px;border:1px solid #000;border-left-width:0;border-radius:0 18px 18px 0'></a><a style='left:150px;top:10px;width:60px;height:60px;border:1px solid #000;border-left:0;border-bottom:0;border-radius:18px'></a><a style='left:220px;top:10px;width:60px;height:60px;border:1px solid #000;border-width:3px;border-top:0;border-radius:12px'></a>";
    check(html, &[
        (21, 10, "ff d7 8b 47 2d 1b 09 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 09 1b 2d 47 8b d7 ff"),
        (19, 11, "ff 99 23 28 74 b8 d2 e4 f6 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff f6 e3 cf ad 60 12 23 9a ff"),
        (14, 14, "ff ec 4e ce ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff f8 55 44 ec ff"),
        (13, 15, "ff d7 53 e5 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff fe 70 20 d7 ff"),
        (15, 66, "ff fc 69 5b df ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff fd 9d 15 64 fc ff"),
        (17, 67, "ff b7 28 69 dc ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff b7 2c 2c bb ff"),
        (19, 68, "ff 9a 23 28 74 b8 d2 e4 f6 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff f6 e3 cf ad 61 11 23 99 ff"),
        (21, 69, "ff d7 8b 47 2d 1b 09 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 09 1b 2d 47 8b d7 ff"),
        (80, 10, "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 09 1b 2d 47 8b d7 ff"),
        (121, 11, "ff f6 e3 cf ad 60 12 23 9a ff"),
        (130, 14, "ff f8 55 44 ec ff"),
        (131, 15, "ff fe 70 20 d7 ff"),
        (128, 66, "ff fd 9d 15 64 fc ff"),
        (127, 67, "ff b7 2c 2c bb ff"),
        (121, 68, "ff f6 e3 cf ad 61 11 23 99 ff"),
        (80, 69, "00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 09 1b 2d 47 8b d7 ff"),
        (161, 10, "ff d7 8b 47 2d 1b 09 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 09 1b 2d 47 8b d7 ff"),
        (159, 11, "ff 99 23 28 74 b8 d2 e4 f6 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff f6 e3 cf ad 60 12 23 9a ff"),
        (155, 13, "ff f9 73 7e ec ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff bf 38 68 fc ff"),
        (154, 14, "ff ec 4e ce ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff f8 55 44 ec ff"),
        (220, 61, "8f 00 00 27 f8 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff f9 25 00 00 97"),
        (220, 63, "ff 47 00 00 07 d8 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ce 03 00 00 4f ff"),
        (221, 65, "ff 9e 00 00 00 05 86 fc ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff fc 88 05 00 00 00 a0 ff"),
        (226, 69, "ff c1 80 49 27 0c 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 0c 26 49 7f c1 ff"),
    ]);
}
