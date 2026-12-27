//! Rings with round corners, borders and inset shadows, at the places on the page where Chrome 159 gives other pixels.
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
fn an_inset_ring_is_a_hole_in_a_round_clip() {
    let html = "<style>body{margin:0}a{position:absolute;border-radius:9999px;box-shadow:inset 0 0 0 1px #000}</style><a style='left:20px;top:20px;width:120px;height:46px'></a><a style='left:20px;top:80px;width:120px;height:47px'></a><a style='left:20px;top:140px;width:120px;height:48px'></a><a style='left:300px;top:80px;width:120px;height:47px'></a>";
    check(html, &[
        (20, 64, "ff ff ff ff ff ff ff ff ff ff ff ff ff ff aa 61 18 1e 6f 96 b4 d2 f4 ff ff ff ff ff"),
        (20, 103, "07 ff ff ff"),
        (20, 125, "ff ff ff ff ff ff ff ff ff ff ff ff ff ff c8 76 2d 0b 51 8a a7 c4 e1 ff ff ff ff ff"),
        (20, 156, "ff 47 a3 ff"),
        (20, 161, "3f d3 ff ff"),
        (20, 171, "ff 47 a0 ff"),
        (320, 125, "a7 c4 e1 ff"),
    ]);
}

#[test]
fn a_ring_that_a_raster_tile_cuts() {
    let html = "<style>body{margin:0}a{position:absolute;box-sizing:border-box}</style><a style='left:240px;top:70px;width:80px;height:46px;border:3px solid #000;border-radius:30px'></a><a style='left:240px;top:240px;width:80px;height:46px;box-shadow:inset 0 0 0 2px #000;border-radius:16px'></a><a style='left:240px;top:300px;width:80px;height:46px;box-shadow:inset 0 2px 0 0 #000;border-radius:16px'></a><a style='left:500px;top:130px;width:80px;height:46px;border:5px solid #0008;border-radius:16px'></a>";
    check(html, &[
        (240, 72, "ff ff ff ff ff ff ff ff ff ff ff f6 94 23 00 00 00 00 00 00 00 00 00 00"),
        (240, 92, "0a 00 00 fa ff"),
        (240, 242, "ff ff ff ff ff ff f9 8d 11 00 00 40 8b c5 dc ef ff ff ff ff ff ff ff ff"),
        (240, 246, "ff ff fa 39 00 4c ff ff ff ff"),
        (300, 242, "ff ff ff ff f7 dc c5 89 3f 00 00 11 8e f9 ff ff ff ff ff ff"),
        (500, 132, "ff ff ff ff ff ff f8 a7 77 77 77 77"),
        (500, 145, "7a 77 77 77 77 fc ff ff"),
    ]);
}

#[test]
fn a_border_with_sides_of_different_width() {
    let html = "<style>body{margin:0}svg{position:absolute;top:20px}</style><div style='position:absolute;left:300px;top:100px;width:118px;height:43px;border:solid #000;border-width:1px 1px 2px;border-radius:23px'></div>";
    check(html, &[
        (300, 101, "ff ff ff ff ff ff ff ff ff ff ff ff ff ff ac 60 13 22 6f 96 b4 d2"),
        (300, 122, "06 f9 ff"),
        (300, 145, "ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ca 86 62 46 29 0d 00 00 00 00 00 00 00"),
    ]);
}
