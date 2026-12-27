//! A round clip, with the pixels of Chrome 159: the clip is soft in each raster tile that has a row of a corner.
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
fn shapes_in_the_tile_beside_the_corner() {
    let html = "<a style='left:10px;top:10px;width:600px;height:100px;overflow:hidden;border-radius:16px'><svg viewBox='0 0 40 40' width=40 height=40 style='left:250.1px;top:4.0px;fill:#035'><path d='M20 1C31 1 39 9 39 20S31 39 20 39 1 31 1 20 9 1 20 1ZM20 8C13 8 8 13 8 20S13 32 20 32c4 0 8-2 10-5L20 20Z'/></svg><svg viewBox='0 0 40 40' width=40 height=40 style='left:297.4px;top:5.2px;fill:#035'><path d='M20 1C31 1 39 9 39 20S31 39 20 39 1 31 1 20 9 1 20 1ZM20 8C13 8 8 13 8 20S13 32 20 32c4 0 8-2 10-5L20 20Z'/></svg></a>";
    check(html, &[
        (260, 35, "ff 234f6c 003355 003355 003355 003355 003355 003355 dfe5e9 ff ff ff ff ff ff ff ff ff ff ff ff e4e9ed 3e647e 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 244f6d ff"),
        (260, 37, "ff 51738b 003355 003355 003355 003355 003355 003355 7e97a9 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff d6dee3 295370 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 54768d ff"),
        (260, 39, "ff cfd8df 003355 003355 003355 003355 003355 003355 003355 bcc9d2 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff c1cdd5 1b4867 003355 003355 003355 003355 003355 003355 003355 003355 003355 d5dde3 ff"),
        (262, 43, "ff 728ea1 003355 003355 003355 003355 003355 003355 003355 08395a 94a9b7 ff ff ff ff ff ff ff ff ff ff ff ff ff ff 7a94a6 003355 003355 003355 003355 003355 003355 003355 003355 7d97a8 ff"),
        (307, 36, "ff 234f6c 003355 003355 003355 003355 003355 003355 dfe5e9 ff ff ff ff ff ff ff ff ff ff ff ff e4e9ed 3e647e 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 244f6d ff"),
        (307, 38, "ff 51738b 003355 003355 003355 003355 003355 003355 7e97a9 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff d6dee3 295370 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 003355 54768d ff"),
        (307, 40, "ff cfd8df 003355 003355 003355 003355 003355 003355 003355 bcc9d2 ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff c1cdd5 1b4867 003355 003355 003355 003355 003355 003355 003355 003355 003355 d5dde3 ff"),
        (309, 44, "ff 728ea1 003355 003355 003355 003355 003355 003355 003355 08395a 94a9b7 ff ff ff ff ff ff ff ff ff ff ff ff ff ff 7a94a6 003355 003355 003355 003355 003355 003355 003355 003355 7d97a8 ff"),
    ]);
}
