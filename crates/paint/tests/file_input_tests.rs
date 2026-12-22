//! `<input type=file>`: a button and the name of the chosen file (or "No file chosen"), as in Chrome. Before, the box was empty.

use bare_css::cascade::{Origin, RuleSet, Source, UA_CSS};
use bare_html::tree;
use bare_layout::fragment::Kind;
use bare_paint::Painter;
use bare_paint::canvas::Canvas;

const FACE: u32 = 0xffef_efef;

/// Draw `html` at 400 by 100. `files`: the text that the host gives for the first input. Gives the canvas, the text of the list and the
/// border box of the input.
fn draw(html: &str, files: Option<&str>) -> (Canvas<'static>, String, (f32, f32, f32, f32)) {
    let mut doc = tree::parse(html);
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
    let f = layout.fragments.iter().find(|f| f.kind == Kind::Box && doc.element_name(f.node) == "input").expect("the input");
    let mut canvas = Canvas::new(400, 100);
    let mut painter = Painter::new();
    if let Some(t) = files {
        painter.list.files = vec![(f.node, t.to_string())];
    }
    painter.paint(&doc, &styles, &layout, &mut canvas);
    (canvas, painter.list.text.clone(), (f.rect.x, f.rect.y, f.rect.w, f.rect.h))
}

#[test]
fn a_file_input_has_a_button_and_says_no_file_is_chosen() {
    let (c, text, (x, y, w, h)) = draw("<body style='margin:0'><input type=file>", None);
    assert!(text.contains("Choose File"), "the button label: {text:?}");
    assert!(text.contains("No file chosen"), "the text after the button: {text:?}");
    assert!(w > 150.0 && h >= 20.0, "the box holds the button and the text: {w} by {h}");
    assert_eq!(c.pixel((x + 3.0) as u32, (y + h / 2.0) as u32), FACE, "the face of the button");
}

#[test]
fn a_sized_file_input_draws_the_button_and_the_chosen_file() {
    let (c, text, (x, y, _, h)) = draw("<body style='margin:0'><input type=file style='width:300px;height:40px'>", Some("report.pdf"));
    assert!(text.contains("Choose File"), "{text:?}");
    assert!(text.contains("report.pdf"), "the name of the chosen file: {text:?}");
    assert!(!text.contains("No file chosen"), "{text:?}");
    assert_eq!(c.pixel((x + 3.0) as u32, (y + h / 2.0) as u32), FACE, "the face of the button");
}
