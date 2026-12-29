//! Letters are kerned across the start and the end of an inline box with the same font, as Chrome 159 does it (`y</a>,`).

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_css::font_set::{FontSet, State};
use bare_layout::web;
use std::rc::Rc;
use std::sync::Arc;

const LATO: &[u8] = include_bytes!("fonts/Lato-Regular-subset.ttf");

/// The width of a box as wide as its content, and where the content ends in a wide box.
fn widths(html: &str) -> (f32, f32) {
    let mut doc = bare_html::tree::parse(&format!("<!doctype html><style>@font-face {{ font-family: Page; src: url(x) }} body {{ margin: 0; font: 40px Page }} #a {{ width: max-content }}</style><div id=a style=\"background:red\">{html}</div><div>{html}<img style=\"width:7px;height:1px\"></div>"));
    let viewport = (600.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(t) = source {
            rules.add(&mut doc, &t, Origin::Author);
        }
    }
    let mut set = FontSet::new(rules.font_faces());
    set.set_state(0, State::Loaded(Arc::from(LATO)));
    let registry = Rc::new(web::Registry::new());
    registry.set_faces(Rc::new(set), true);
    web::install(Some(registry));
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    web::install(None);
    let named = |tag: &str| layout.fragments.iter().filter(|f| doc.is_html(f.node, tag)).map(|f| f.rect).collect::<Vec<_>>();
    (named("div")[0].w, named("img")[0].x)
}

#[test]
fn the_start_and_the_end_of_a_box_keep_the_kerning() {
    let one = widths("relAVy,To");
    let apart = widths("relA<b style=\"font-weight:400;margin:0 1px\">Vy</b>,To");
    assert!(apart.0 > one.0 + 3.0, "the pairs have kerning: {one:?} {apart:?}");
    for html in ["relA<a>Vy</a>,To", "relA<a style=\"color:red;background:blue\">Vy</a>,To", "relA<!-- -->Vy,To", "relA<a style=\"position:relative\">Vy</a>,To", "relA<span>Vy</span>,To"] {
        let w = widths(html);
        assert!((w.0 - one.0).abs() < 0.05 && (w.1 - one.1).abs() < 0.05, "{html}: {w:?}, and as one text {one:?}");
    }
}

#[test]
fn an_edge_a_place_or_a_break_ends_it() {
    let one = widths("relAVy,To").0;
    for html in ["relA<a style=\"margin-left:1px\">Vy</a>,To", "relA<a style=\"padding-left:1px\">Vy</a>,To", "relA<a style=\"vertical-align:2px\">Vy</a>,To", "relA<wbr>Vy,To", "relA<bdi>Vy</bdi>,To", "relA<span dir=ltr>Vy</span>,To", "relA<li style=\"display:inline\">Vy</li>,To", "relA<span style=\"unicode-bidi:embed\">Vy</span>,To"] {
        assert!(widths(html).0 > one + 1.0, "{html}");
    }
}

/// All letters of `all-small-caps` are kerned together when `text-transform` gives them one case.
#[test]
fn small_capitals_of_one_case_are_one_text() {
    let caps = |more: &str, text: &str| widths(&format!("<b style=\"font-weight:400;font-variant-caps:all-small-caps;{more}\">{text}</b>")).0;
    assert_eq!(caps("text-transform:lowercase", "TaVy"), caps("", "tavy"));
    assert_eq!(caps("text-transform:uppercase", "TaVy"), caps("", "TAVY"));
    assert!(caps("", "TaVy") > caps("", "tavy") + 1.0, "a change of case ends the kerning");
}
