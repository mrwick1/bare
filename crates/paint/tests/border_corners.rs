//! Corners of borders and shadows, with the pixels of Chrome 159.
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
fn a_triangle_of_borders() {
    let html = "<a style='left:100px;top:10px;border-left:7px solid transparent;border-right:7px solid transparent;border-top:5px solid #000'></a>";
    check(html, &[
        (99, 10, "ff a7 0c 00 00 00 00 00 00 00 00 00 00 0c a7 ff"),
        (101, 12, "ff fc 7d 03 00 00 00 00 03 7d fc ff"),
        (103, 13, "ff c5 22 00 00 22 c5 ff"),
        (104, 14, "ff f3 58 58 f3 ff"),
    ]);
}

#[test]
fn sides_of_other_colors_overlap() {
    let html = "<a style='left:20px;top:10px;width:28px;height:18px;border:solid;border-width:2px 7px 5px 3px;border-color:red green blue #fa0'></a><a style='left:70px;top:10px;width:28px;height:18px;border:6px solid #888;border-bottom-color:#0008'></a>";
    check(html, &[
        (19, 24, "ff ffaa00 f8a507 1d13e2 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0011dd 00633a 008000 008000 008000 008000 ff"),
        (19, 25, "ff ffaa00 80557f 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0002fc 00417d 007e03 008000 008000 ff"),
        (19, 26, "ff e2961d 0705f8 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 001dc5 006f22 008000 ff"),
        (19, 27, "ff 5035af 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0000ff 0006f3 005458 ff"),
        (69, 24, "ff 88 88 88 7f 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 7f 88 88 88 ff"),
        (69, 25, "ff 88 88 7f 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 7f 88 88 ff"),
        (69, 26, "ff 88 7f 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 7f 88 ff"),
        (69, 27, "ff 7f 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 77 7f ff"),
    ]);
}

#[test]
fn a_small_round_clip_drops_its_faintest_pixels() {
    let html = "<a style='left:10px;top:10px;width:32px;height:32px;border-radius:50%;overflow:hidden'><i style='display:block;height:32px;background:linear-gradient(#123,#456)'></i></a><a style='left:60px;top:10px;width:20px;height:20px;border-radius:50%;overflow:hidden'><i style='display:block;height:20px;background:#123'></i></a>";
    check(html, &[
        (65, 10, "ff b8bdc2 848d96 56626e 273646 283747 57636f 858e97 b8bdc2 ff"),
    ]);
}

#[test]
fn a_shadow_goes_one_pixel_under_an_opaque_background() {
    let html = "<a style='left:20px;top:10px;width:60px;height:28px;border:1px solid #d1d9e0;background:#f6f8fa;border-radius:6px;box-shadow:0 1px #1f23280a'></a><a style='left:100px;top:10px;width:60px;height:28px;background:#1f883d;border-radius:12px;box-shadow:0 2px #1f232880'></a>";
    check(html, &[
        (20, 34, "e9ecf0 dfe4e9 f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa"),
        (20, 35, "fc e0e5e9 e2e7eb f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa"),
        (20, 36, "ff f8f8f9 e0e5e9 dfe4e9 ebeff2 f2f5f7 f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa f6f8fa"),
        (20, 37, "ff fe f6f6f7 e9ecee dbe1e6 d4dbe2 d1d9e0 d1d9e0 d1d9e0 d1d9e0 d1d9e0 d1d9e0"),
        (100, 32, "ededee 7d8f85 22883f 1f883d 1f883d 1f883d 1f883d 1f883d 1f883d 1f883d 1f883d 1f883d"),
        (101, 35, "ff d4d4d5 8f9193 6c8e78 258842 1f883d 1f883d 1f883d 1f883d 1f883d 1f883d"),
        (102, 36, "ff c7c8c9 8f9193 828f89 408a56 1f883d 1f883d 1f883d 1f883d 1f883d"),
        (103, 37, "ff dcdcdd 959798 8f9193 738e7e 578d68 3f8a55 308949 248841"),
    ]);
}
