//! Shapes without soft edges, with the pixels of Chrome 159.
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
fn crisp_rects() {
    let html = "<svg viewBox='0 0 29 29' style='left:10px;top:10px;width:100px;height:100px'><g shape-rendering=crispEdges><rect x=2 y=2 width=7 height=1 /><rect x=2 y=4 width=1 height=5 /><rect x=12 y=11 width=3 height=6 /><rect x=17.5 y=3.3 width=5 height=9 /></g></svg><svg viewBox='0 0 29 29' style='left:130px;top:10px;width:100px;height:100px;shape-rendering:optimizeSpeed'><rect x=3 y=5 width=8 height=11 /></svg>";
    check(html, &[
        (69, 21, "ff 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 ff"),
        (69, 47, "ff 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 ff"),
        (50, 52, "ff 00 00 00 00 00 00 00 00 00 00 00 ff"),
        (50, 68, "ff 00 00 00 00 00 00 00 00 00 00 00 ff"),
        (139, 27, "ff 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 ff"),
        (139, 62, "ff 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 ff"),
        (139, 63, "ff 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 ff"),
        (139, 64, "ff 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 ff"),
    ]);
}
