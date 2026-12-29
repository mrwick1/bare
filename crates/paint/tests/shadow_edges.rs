//! Shadows inside a box and shadows with a small blur, with the pixels of Chrome 159.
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
fn a_shadow_inside_on_one_side() {
    let html = "<a style='left:20px;top:20px;width:25px;height:26px;background:#000;border-radius:4px;border:1px solid transparent;box-shadow:inset 0 -1px #fff'></a><a style='left:70px;top:20px;width:25px;height:26px;background:#000;border-radius:4px;box-shadow:inset 0 -1px #fff'></a><a style='left:120px;top:20px;width:25px;height:26px;background:#000;border-radius:4px;border:1px solid transparent;box-shadow:inset 0 -2px #fff'></a><a style='left:170px;top:20px;width:25px;height:26px;background:#000;border-radius:9px;border:1px solid transparent;box-shadow:inset 1px 1px #fff'></a>";
    check(html, &[
        (20, 20, "ff b2 3a 0f 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 0f 3a b2 ff"),
        (20, 21, "ae 06 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 07 ae ff"),
        (20, 22, "37 06 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 0a 37 ff"),
        (20, 45, "ff b2 3a 0f 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 0f 3a b2 ff"),
        (120, 20, "ff b2 3a 0f 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 0f 3a b2 ff"),
        (120, 21, "ae 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 01 ae ff"),
        (120, 44, "ae 18 a2 e8 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff e8 a2 18 ae ff"),
        (120, 45, "ff b2 3a 0f 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 0f 3a b2 ff"),
        (174, 20, "ff d2 89 52 1a 00 00 00 00 00 00 00 1a 52 8a d2 ff"),
        (171, 43, "ff be 08 1b 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 02 cd ff"),
        (172, 44, "ff f9 78 15 00 00 00 00 00 00 00 00 00 00 00 00 00 02 76 f9 ff"),
        (174, 45, "ff d2 8a 52 1a 00 00 00 00 00 00 00 1a 52 89 d2 ff"),
    ]);
}

#[test]
fn a_small_blur_rounds_twice() {
    let html = "<a style='left:20px;top:20px;width:108px;height:32px;border-radius:6px;box-shadow:#000 0 1px 1px'></a><a style='left:20px;top:90px;width:108px;height:32px;border-radius:6px;box-shadow:#000 0 1px 2px'></a>";
    check(html, &[
        (18, 49, "ff f7 a5 be ff"),
        (19, 51, "ff fa c1 2f 68 b0 e5 ff"),
        (20, 52, "ff f9 e1 9c 5d 30 1b 19 19 19 19 19 19 19 19 19 19 19"),
        (21, 53, "ff fe f6 ee e8 e6 e6 e6 e6 e6 e6 e6 e6 e6 e6 e6 e6"),
        (125, 49, "ff b7 a5 f7 ff"),
        (124, 50, "ff f3 70 e8 fe ff"),
        (110, 52, "19 19 19 19 19 19 19 19 19 19 19 1b 30 5d 9c e2 fa ff"),
        (110, 53, "e6 e6 e6 e6 e6 e6 e6 e6 e6 e6 e6 e6 e8 ee f6 fe ff"),
        (21, 89, "ff fd fa f6 f4 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2"),
        (17, 119, "ff fa e0 97 c9 ff"),
        (18, 121, "ff fb e5 ab 60 7f b7 e7 ff"),
        (21, 124, "ff fd fa f6 f4 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2"),
        (110, 89, "f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f4 f6 fa fd ff"),
        (121, 121, "ff e7 b7 80 63 af e6 fb ff"),
        (110, 123, "bc bc bc bc bc bc bc bc bc bc bc be c4 cf df f0 fa fe ff"),
        (110, 124, "f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f2 f4 f6 fa fd ff"),
    ]);
}
