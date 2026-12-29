//! Shapes in a clip, with the pixels of Chrome 159: Skia takes the coverage of the clip times the one of each shape, and mixes the color once.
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
fn a_clip_path_has_a_box_too() {
    let html = "<svg viewBox='0 0 267 80' style='left:32px;top:17px;width:80px;height:24px'><clipPath id=c><path d='M22.873.417a2.36 2.36 0 0 0-2.348 0L1.151 11.669C.414 12.086 0 12.873 0 13.707v22.551c0 .834.46 1.621 1.15 2.038l19.375 11.253a2.36 2.36 0 0 0 2.348 0l19.374-11.253c.737-.417 1.15-1.204 1.15-2.038V13.707c0-.834-.46-1.62-1.15-2.038z'/></clipPath><g transform='translate(53.428,28.628)'><path fill='#3f873f' clip-path='url(#c)' d='M-9-9h99v99h-99z'/></g></svg>";
    check(html, &[
        (47, 34, "ff 408740 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f ff"),
        (47, 35, "ff 408740 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f ff"),
        (47, 36, "ff 4e904e 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 3f873f 498d49 ff"),
        (52, 40, "ff f2f7f2 cfe1cf f2f7f2 ff"),
    ]);
}

#[test]
fn a_side_between_pixels_softens_all_the_rows() {
    let html = "<svg viewBox='0 0 86 86' style='left:458.0625px;top:62px;width:16px;height:16px'><clipPath id=q><rect width=396 height=86 /></clipPath><g clip-path='url(#q)'><path d='M.2.8h40.1v40.1H.2z' fill='#f05225'/><path d='M44.6.8h40.1v40.1H44.6z' fill='#7fbb42'/><path d='M.2 45.1h40.1v40.1H.2z' fill='#33a0da'/><path d='M44.6 45.1h40.1v40.1H44.6z' fill='#fdb813'/></g></svg>";
    check(html, &[
        (457, 62, "ff f48160 f47d5b f47d5b f47d5b f47d5b f47d5b f47d5b fabead bbdb9b 9fcc71 9fcc71 9fcc71 9fcc71 9fcc71 9fcc71 b6d893 ff"),
        (457, 69, "ff f8ab95 f7a891 f7a891 f7a891 f7a891 f7a891 f7a891 fcd4c9 d2e7bc bedda0 bedda0 bedda0 bedda0 bedda0 bedda0 cee5b7 ff"),
        (457, 70, "ff 9cd1ed 98cfec 98cfec 98cfec 98cfec 98cfec 98cfec cce8f6 fee6ab fedb88 fedb88 fedb88 fedb88 fedb88 fedb88 fee4a5 ff"),
        (457, 77, "ff 6bbae4 66b8e3 66b8e3 66b8e3 66b8e3 66b8e3 66b8e3 b3dcf1 feda83 fdca4e fdca4e fdca4e fdca4e fdca4e fdca4e fed678 ff"),
    ]);
}
