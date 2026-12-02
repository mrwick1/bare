//! `-webkit-line-clamp: N`: the box stops after N lines, and the last line ends with "…".

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

const TEXT: &str = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen";

/// The height of #b and the text of the display list, for a 100px wide box with 20px lines.
fn render(style: &str) -> (f32, String) {
    let html = format!("<style>body {{ margin: 0 }} #b {{ width: 100px; font: 16px/20px sans-serif; {style} }}</style><p id=b>{TEXT}</p>");
    let mut doc = tree::parse(&html);
    let viewport = (200.0, 200.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let b = layout.fragments.iter().find(|f| doc.element_name(f.node) == "p").expect("the box");
    let mut canvas = Canvas::new(200, 200);
    let mut painter = Painter::new();
    let areas = bare_layout::scroll::areas(&doc, &styles, &layout);
    painter.build(&doc, &styles, &layout, &areas, (200, 200));
    (b.rect.h, painter.list.text.clone())
}

const CLAMP: &str = "display: -webkit-box; -webkit-box-orient: vertical; overflow: hidden; margin: 0;";

#[test]
fn a_long_paragraph_is_cut_to_two_lines_with_an_ellipsis() {
    let (full, _) = render("margin: 0");
    assert!(full > 80.0, "{full}");
    let (h, text) = render(&format!("{CLAMP} -webkit-line-clamp: 2"));
    assert_eq!(h, 40.0);
    assert!(text.contains('\u{2026}'), "{text:?}");
}

#[test]
fn a_paragraph_that_fits_has_no_ellipsis() {
    let (h, text) = render(&format!("{CLAMP} -webkit-line-clamp: 99"));
    assert!(h > 80.0, "{h}");
    assert!(!text.contains('\u{2026}'), "{text:?}");
}

#[test]
fn a_border_and_a_margin_change_nothing() {
    let (h, text) = render(&format!("{CLAMP} -webkit-line-clamp: 2; border: 1px solid #888; margin: 8px"));
    assert_eq!(h, 42.0);
    assert!(text.contains('\u{2026}'), "{text:?}");
}
