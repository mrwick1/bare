//! `text-overflow: ellipsis` on a box with padding that shrinks to its text: the text fits, so no "…" is painted. The right edge of the
//! content box (border box less the right padding) and the end of the text are the same point, summed in another order.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// The text of the display list of a flex row, `left` pixels from the edge, whose item is a padded `truncate` span that holds `label`.
fn shown(label: &str, left: f32) -> String {
    let html = format!(
        "<style>body {{ margin: 0 }} div {{ display: flex; width: 777px; padding-left: {left}px; font: 14px sans-serif }} span {{ overflow: hidden; text-overflow: ellipsis; white-space: nowrap; padding: 0 3px }}</style><div><span>{label}</span></div>"
    );
    let mut doc = tree::parse(&html);
    let viewport = (800.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(800, 100);
    let mut painter = Painter::new();
    painter.paint(&doc, &styles, &layout, &mut canvas);
    painter.list.text.clone()
}

#[test]
fn a_padded_box_as_wide_as_its_text_has_no_ellipsis() {
    for left in [0.0, 0.25, 0.33, 0.5, 0.66, 0.77] {
        for label in ["Amoxicillin · 1 item", "MRN-017 · 1 item", "Paracetamol · 2 items", "3 Oct 2026 · 1 item", "Visit · 1 item"] {
            assert_eq!(shown(label, left), label, "{left} px from the edge");
        }
    }
}
