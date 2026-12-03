//! `text-overflow: ellipsis` on a box that shrinks to its text: the text fits, so no "…" is painted, whatever the
//! fraction of a pixel in the width of the text.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

/// The text of the display list of a flex row whose item is a `truncate` span that holds `label`.
fn shown(label: &str) -> String {
    let html = format!(
        "<style>body {{ margin: 0 }} a {{ display: flex; width: 261px; font: 14px sans-serif }} span {{ overflow: hidden; text-overflow: ellipsis; white-space: nowrap }}</style><a><span>{label}</span></a>"
    );
    let mut doc = tree::parse(&html);
    let viewport = (400.0, 100.0);
    let mut rules = RuleSet::new(viewport);
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    for source in bare_css::cascade::sources(&doc, viewport) {
        if let Source::Inline(text) = source {
            rules.add(&mut doc, &text, Origin::Author);
        }
    }
    let styles = rules.compute(&doc);
    let layout = bare_layout::layout(&doc, &styles, viewport);
    let mut canvas = Canvas::new(400, 100);
    let mut painter = Painter::new();
    painter.paint(&doc, &styles, &layout, &mut canvas);
    painter.list.text.clone()
}

#[test]
fn a_box_as_wide_as_its_text_has_no_ellipsis() {
    for label in ["Reservations", "Appointments", "Dashboard", "Settings", "Customers", "Orders", "Invoices", "Reports"] {
        assert_eq!(shown(label), label);
    }
}
