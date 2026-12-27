//! Shapes in a box that is turned or scaled: Chrome 159 sends their outlines through the matrix.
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
fn an_icon_that_is_turned() {
    let html = "<svg viewBox='0 0 16 16' width=16 height=16 style='left:10.17px;top:20px;transform:rotate(90deg)'><path d='M6.427 4.427l3.396 3.396a.25.25 0 0 1 0 .354l-3.396 3.396A.25.25 0 0 1 6 11.396V4.604a.25.25 0 0 1 .427-.177Z'/></svg><svg viewBox='0 0 16 16' width=16 height=16 style='left:60.5px;top:20px;transform:rotate(-90deg)'><path d='M6.427 4.427l3.396 3.396a.25.25 0 0 1 0 .354l-3.396 3.396A.25.25 0 0 1 6 11.396V4.604a.25.25 0 0 1 .427-.177Z'/></svg><svg viewBox='0 0 16 16' width=16 height=16 style='left:110px;top:20px;transform:scaleX(-1)'><path d='M6.427 4.427l3.396 3.396a.25.25 0 0 1 0 .354l-3.396 3.396A.25.25 0 0 1 6 11.396V4.604a.25.25 0 0 1 .427-.177Z'/></svg><svg viewBox='0 0 16 16' width=16 height=16 style='left:160px;top:20px;transform:scale(1.5)'><path d='M6.427 4.427l3.396 3.396a.25.25 0 0 1 0 .354l-3.396 3.396A.25.25 0 0 1 6 11.396V4.604a.25.25 0 0 1 .427-.177Z'/></svg>";
    check(html, &[
        (13, 26, "ff 8d 00 00 00 00 00 00 90 ff"),
        (14, 27, "ff 70 00 00 00 00 7a ff"),
        (15, 28, "ff 82 00 00 8f ff"),
        (16, 29, "ff 8b 91 ff"),
        (67, 26, "ff 8c 8e ff"),
        (66, 27, "ff 82 00 00 84 ff"),
        (65, 28, "ff 70 00 00 00 00 70 ff"),
        (64, 29, "ff 8e 00 00 00 00 00 00 92 ff"),
        (115, 27, "ff 74 00 00 00 ff"),
        (115, 28, "ff 76 00 00 00 ff"),
        (116, 29, "ff 7b 00 00 ff"),
        (118, 31, "ff 92 ff"),
        (164, 26, "ff 00 00 00 00 93 ff"),
        (164, 29, "ff 00 00 00 00 93 ff"),
        (164, 30, "ff 00 00 00 93 ff"),
        (164, 31, "ff 00 01 9a ff"),
    ]);
}

#[test]
fn a_box_that_is_turned() {
    let html = "<a style='left:20.3px;top:30.4px;width:20px;height:20px;background:#3a5;transform:rotate(45deg)'></a><a style='left:80.3px;top:30.4px;width:20px;height:20px;border:1px solid #035;transform:rotate(15deg)'></a><a style='left:140.3px;top:30.4px;width:10px;height:10px;border:solid #a03;border-width:0 2px 2px 0;transform:rotate(45deg)'></a>";
    check(html, &[
        (24, 50, "ff f8fcf9 6cc285 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 6cc285 fbfefc ff"),
        (25, 51, "ff f8fcf9 6cc285 33aa55 33aa55 33aa55 33aa55 6cc285 f8fcf9 ff"),
        (26, 52, "ff f8fcf9 6cc285 33aa55 33aa55 6cc285 f8fcf9 ff"),
        (27, 53, "ff f8fcf9 6cc285 6cc285 f8fcf9 ff"),
        (80, 31, "ff e9edf0 0b3b5c fe ff ff ff ff ff ff ff d9e0e5 93a8b7 4d7088 0c3c5d 2b5571 708c9f b6c4ce f6f7f9 ff"),
        (76, 47, "ff fd cbd5dc 869eae 40667f 08395a 365e79 7c96a7 c2ced6 fbfbfc ff ff ff ff ff ff ff ff ff ff ff 4e7189 a9bac5 ff"),
        (80, 48, "ff f5f7f8 b5c3cd 6f8b9f 2a5471 0d3d5d 4e7189 94a9b7 dae1e6 ff ff ff ff ff ff ff fbfbfc 0c3c5d eff2f4 ff"),
        (87, 50, "ff fe ced7de 889faf 436881 0a3b5b 385f7a 7e97a9 c4cfd7 7d97a8 7993a5 ff"),
        (137, 35, "ff ce6c89 aa0033 ab0436 e7b7c5 ff ff ff ff ff ff e3abbb ab0436 aa0033 ce6c89 ff"),
        (138, 36, "ff ce6c89 aa0033 ac0839 e7b7c5 ff ff ff ff e7b7c5 ab0436 aa0033 ce6c89 ff"),
        (139, 37, "ff ce6c89 aa0033 ac0839 e7b7c5 ff ff e7b7c5 ac0839 aa0033 ce6c89 ff"),
        (140, 38, "ff ce6c89 aa0033 ac0839 ebc3cf ebc3cf ac0839 aa0033 d37c96 ff"),
    ]);
}

#[test]
fn a_box_that_is_scaled() {
    let html = "<a style='left:20.3px;top:30.4px;width:20px;height:20px;background:#3a5;border-radius:5px;transform:scale(1.5)'></a><a style='left:80.3px;top:30.4px;width:20px;height:20px;border:2px solid #3a5;border-radius:50%;transform:scale(.8)'></a>";
    check(html, &[
        (18, 25, "ff b2dfbf 78c78f 55b871 36ab57 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 36ab57 55b871 79c78f b3dfbf ff"),
        (16, 26, "ff edf8f0 70c388 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 73c48a f1f9f3 ff"),
        (16, 53, "ff f1f9f3 73c48a 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 70c388 f2faf4 ff"),
        (18, 54, "ff b3dfbf 79c78f 55b871 36ab57 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 33aa55 36ab57 55b871 78c78f b2dfbf ff"),
        (83, 33, "ff fafdfb 93d2a5 33aa55 36ab57 5aba75 85cc99 85cc99 59ba75 36ab57 33aa55 93d2a5 fafdfb ff"),
        (82, 34, "ff fbfefc 5dbb78 33aa55 67bf80 eaf6ed ff ff ff ff e9f6ed 64be7e 33aa55 5ebc79 fbfefc ff"),
        (82, 44, "ff 9fd7af 33aa55 8bce9e fdfefd ff ff ff ff ff ff fdfefd 89ce9d 33aa55 a3d9b2 ff"),
        (82, 45, "ff fcfefd 5fbc79 33aa55 64be7e eaf6ed ff ff ff ff e9f6ed 64be7e 33aa55 60bd7b fcfefd ff"),
    ]);
}
