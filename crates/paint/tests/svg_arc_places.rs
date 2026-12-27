//! Arcs and clips of SVG shapes at the places on the page where Chrome 159 gives other pixels.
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
fn an_arc_is_cut_in_the_numbers_of_its_raster_tile() {
    let html = "<style>body{margin:0}svg{position:absolute;top:20px}</style><svg style='left:160px' width=90 height=48><path fill-rule=evenodd d='M0 0H90V48H0Z M24 1H66A23 23 0 0 1 66 47H24A23 23 0 0 1 24 1Z'/></svg>";
    check(html, &[
        (160, 36, "00 00 a2 ff"),
        (160, 37, "00 03 f1 ff"),
        (160, 40, "00 bf ff ff"),
        (160, 45, "00 db ff ff"),
        (160, 48, "00 7b ff ff"),
        (160, 51, "00 00 9f ff"),
    ]);
}

#[test]
fn a_circle_as_a_clip_is_convex() {
    let html = "<style>body{margin:0}svg,a{position:absolute}</style><svg style='left:10px;top:10px' width=40 height=40 viewBox='0 0 24 24'><clipPath id=c><circle cx=12 cy=12 r=10 /></clipPath><path clip-path='url(#c)' fill='#0668e1' d='M0 0L24 5L20 24L3 20Z'/></svg>";
    check(html, &[
        (13, 13, "ff ff ff ff ff ff ff ff ff ff ff ff ebf3fd c5dcf8"),
        (13, 15, "ff ff ff ff ff ff ff fbfdff 9ec4f3 247ae4 0668e1 0668e1 0668e1 0668e1"),
        (13, 18, "ff ff ff ff d5e5fa 2178e4 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1"),
        (13, 22, "ff fcfdff 3082e6 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1"),
        (13, 25, "f1f7fe 0b6be1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1"),
        (13, 26, "b0cff6 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1 0668e1"),
        (36, 18, "0668e1 0668e1 0668e1 0668e1 0668e1 2178e4 d5e5fa ff"),
    ]);
}
