//! Round boxes that a clip cuts, with the pixels of Chrome 159. Skia knows only the edges inside the clip.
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
fn a_round_clip_across_two_raster_tiles() {
    let html = "<a style='left:210px;top:10px;width:63px;height:63px;border-radius:50%;overflow:hidden'><i style='display:block;height:63px;background:#808'></i></a>";
    check(html, &[
        (233, 10, "ff e6cae6 c482c4 b766b7 ae52ae a43da4 9a289a 901390 880088 901390 9a289a a43da4 ae52ae b867b8 c482c4 e7cbe7 ff"),
        (230, 11, "ff e8cde8 bf77bf 972197 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 972197 bf77bf e8cee8 ff"),
        (230, 71, "ff f2e4f2 cf98cf ab4cab 8c098c 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 880088 8c098c ab4bab ce97ce f2e4f2 ff"),
        (233, 72, "ff fbf6fb e2c0e2 d19cd1 c27dc2 b35db3 a53ea5 961f96 880088 961f96 a53ea5 b35db3 c27cc2 d09bd0 e2c0e2 fbf6fb ff"),
    ]);
}

#[test]
fn a_box_that_changes_what_is_behind_it_is_a_surface() {
    let html = "<a style='left:0px;top:0px;width:300px;height:70px;background:#101411'></a><a style='left:50px;top:16px;width:200px;height:36px;border:1px solid #353d37;border-radius:6px;backdrop-filter:blur(20px)'></a>";
    check(html, &[
        (48, 16, "101411 101411 101411 101411 101411 1b211c 2a312b 313833 353d37 353d37 353d37 353d37"),
        (48, 49, "101411 101411 101411 242a26 222823 101411 101411 101411 101411 101411 101411 101411"),
        (48, 50, "101411 101411 101411 101411 242b26 262b27 1a1f1b 121714 101411 101411 101411 101411"),
        (48, 51, "101411 101411 101411 101411 101411 1b201d 29302b 313832 353d37 353d37 353d37 353d37"),
        (240, 16, "353d37 353d37 353d37 353d37 313833 2a312b 1b211d 101411 101411 101411 101411 101411"),
        (240, 17, "101411 101411 101411 101411 121714 191f1b 252b26 242a26 101411 101411 101411 101411"),
        (240, 50, "101411 101411 101411 101411 121714 1a1f1b 272c28 242925 101411 101411 101411 101411"),
        (240, 51, "353d37 353d37 353d37 353d37 313832 29302b 1b201c 101411 101411 101411 101411 101411"),
    ]);
}
