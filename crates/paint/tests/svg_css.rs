//! What an SVG shape takes from a style sheet and from another element: geometry properties, strokes, `clip-path`, `mask`, markers,
//! gradients and the order of painting. Before, only `fill`, `stroke` and the attributes were drawn.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::capture;

/// The colors (`0xrrggbb`) of a page of 100 by 100 pixels at `at`.
fn at(css: &str, body: &str, at: &[(usize, usize)]) -> Vec<u32> {
    let mut doc = tree::parse(&format!("<style>body{{margin:0}}svg{{display:block}}{css}</style>{body}"));
    let viewport = (100.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let c = capture(&doc, &styles, &layout, 100, 100);
    at.iter().map(|&(x, y)| c.pixel(x as _, y as _) & 0xff_ffff).collect()
}

fn svg(css: &str, inner: &str, spots: &[(usize, usize)]) -> Vec<u32> {
    at(css, &format!("<svg width=100 height=100>{inner}</svg>"), spots)
}

const WHITE: u32 = 0xff_ffff;
const RED: u32 = 0xff_0000;
const BLUE: u32 = 0x00_00ff;

#[test]
fn a_rule_gives_the_geometry_and_beats_the_attribute() {
    assert_eq!(svg("circle{cx:50px;cy:50%;r:20px;fill:red}", "<circle cx=0 cy=0 r=5 />", &[(50, 50), (2, 2)]), [RED, WHITE]);
    assert_eq!(svg("line{stroke:red;stroke-width:40px}", "<line x1=0 y1=50 x2=100 y2=50 stroke-width=2 />", &[(50, 35), (50, 20)]), [RED, WHITE]);
}

#[test]
fn a_clip_path_cuts_a_shape_and_an_html_box() {
    let clip = "<defs><clipPath id=c><rect width=50 height=100 /></clipPath></defs>";
    assert_eq!(svg("", &format!("{clip}<rect width=100 height=100 fill=red clip-path='url(#c)'/>"), &[(20, 50), (80, 50)]), [RED, WHITE]);
    let html = format!("<div style='height:100px;background:red;clip-path:url(#c)'></div><svg width=0 height=0>{clip}</svg>");
    assert_eq!(at("", &html, &[(20, 50), (80, 50)]), [RED, WHITE]);
}

#[test]
fn a_mask_shows_its_white_part_only() {
    let mask = "<defs><mask id=m><rect width=100 height=100 fill=white /><rect width=50 height=100 fill=black /></mask></defs>";
    assert_eq!(svg("", &format!("{mask}<g mask='url(#m)'><rect width=100 height=100 fill=red /></g>"), &[(20, 50), (80, 50)]), [WHITE, RED]);
    // `mask-type: alpha`: black counts too.
    assert_eq!(svg("mask{mask-type:alpha}", &format!("{mask}<g mask='url(#m)'><rect width=100 height=100 fill=red /></g>"), &[(20, 50), (80, 50)]), [RED, RED]);
}

#[test]
fn markers_sit_on_the_vertices() {
    let marker = "<defs><marker id=k refX=5 refY=5 markerWidth=10 markerHeight=10 markerUnits=userSpaceOnUse><rect width=10 height=10 fill=blue /></marker></defs>";
    let line = format!("{marker}<path d='M20 20H80V80' fill=none stroke=red stroke-width=2 />");
    assert_eq!(svg("path{marker-mid:url(#k)}", &line, &[(77, 17), (20, 17), (77, 80)]), [BLUE, WHITE, WHITE]);
    assert_eq!(svg("path{marker:url(#k)}", &line, &[(77, 17), (20, 17), (77, 80)]), [BLUE, BLUE, BLUE]);
}

#[test]
fn a_gradient_with_colors_from_a_rule_fills_a_shape() {
    let g = "<defs><linearGradient id=g><stop class=a /><stop class=b offset=1 /></linearGradient></defs><rect width=100 height=100 fill='url(#g)'/>";
    let c = svg(".a{stop-color:red}.b{stop-color:blue}", g, &[(1, 50), (98, 50)]);
    assert!(c[0] >> 16 > 0xf0 && c[0] & 0xff < 0x10 && c[1] & 0xff > 0xf0 && c[1] >> 16 < 0x10, "{c:x?}");
}

#[test]
fn paint_order_puts_the_stroke_under_the_fill() {
    let rect = "<rect x=20 y=20 width=60 height=60 fill=red stroke=blue stroke-width=20 />";
    assert_eq!(svg("", rect, &[(25, 50), (15, 50)]), [BLUE, BLUE]);
    assert_eq!(svg("rect{paint-order:stroke}", rect, &[(25, 50), (15, 50)]), [RED, BLUE]);
}

#[test]
fn a_text_has_a_stroke() {
    let count = |css: &str| {
        let spots: Vec<_> = (0..100).flat_map(|y| (0..100).map(move |x| (x, y))).collect();
        svg(css, "<text x=10 y=80 font-size=80 fill=red>H</text>", &spots).into_iter().filter(|&c| c == BLUE).count()
    };
    assert_eq!(count(""), 0);
    assert!(count("text{stroke:blue;stroke-width:4px}") > 200);
}

#[test]
fn a_percentage_places_text_in_the_viewport() {
    let text = "<text x=50% y=50% dy=.35em text-anchor=middle font-size=80 fill=red>\u{25a0}</text>";
    let same = text.replace("50%", "50");
    let spots: Vec<_> = (0..100).step_by(5).flat_map(|x| (0..100).step_by(5).map(move |y| (x, y))).collect();
    let got = svg("", text, &spots);
    assert!(got.contains(&RED));
    assert_eq!(got, svg("", &same, &spots));
}
