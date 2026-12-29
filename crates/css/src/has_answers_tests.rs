//! A change that an argument of `:has()` reads restyles only what reads an answer that moved.

use crate::cascade::{Origin, RuleSet, UA_CSS};
use bare_html::dom::{DAMAGE_FRAME, Document, NodeData, NodeId};
use bare_html::tree::parse;

fn find(doc: &Document, name: &str) -> NodeId {
    let mut all = vec![doc.root()];
    while let Some(n) = all.pop() {
        if matches!(doc.data(n), NodeData::Element { .. }) && doc.element_name(n) == name {
            return n;
        }
        all.extend(doc.children(n));
    }
    panic!("no {name}")
}

/// A page of 200 paragraphs. Gives the elements that the restyle after `edit` styled.
fn styled(css: &str, edit: impl FnOnce(&mut Document)) -> u64 {
    let mut doc = parse(&format!("<!doctype html><body><nav><i class=x></i></nav><main>{}</main></body>", "<p>text</p>".repeat(200)));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, css, Origin::Author);
    let mut styles = rules.compute_kept(&doc);
    doc.track_damage(DAMAGE_FRAME);
    edit(&mut doc);
    let marks = doc.take_damage(DAMAGE_FRAME).unwrap();
    let mut roots = Vec::new();
    assert!(marks.iter().all(|&m| rules.roots(&doc, m, &mut roots)));
    rules.place_roots(&doc, &marks, &mut roots);
    assert!(rules.has_roots(&doc, &mut styles, &marks, &[], &mut roots));
    let before = rules.styled_elements();
    assert!(rules.restyle(&doc, &mut styles, &roots, &mut Vec::new()));
    let n = rules.styled_elements() - before;
    let full = rules.compute(&doc);
    let mut all = vec![doc.root()];
    while let Some(n) = all.pop() {
        assert!(styles.style(n) == full.style(n), "{css}");
        all.extend(doc.children(n));
    }
    n
}

#[test]
fn an_answer_that_stays_restyles_nothing_else() {
    let mark = |d: &mut Document| d.set_attr(find(d, "p"), "class", "x");
    // There is an `.x` before the change and after it.
    assert_eq!(styled("body:has(.x) p { color: red }", mark), 0);
    // The answer of `main` moves, and `p` reads it. The answer of `body` stays.
    assert!(styled("main:has(.x) p { color: red }", mark) >= 200);
    assert_eq!(styled("nav:has(.x) i { color: red } body:has(.x) p { color: blue }", mark), 0);
    // Only the last `.x` counts.
    assert!(styled("body:has(.x) p { color: red }", |d| d.set_attr(find(d, "i"), "class", "")) > 200);
}

#[test]
fn a_cascade_asks_each_question_once() {
    // A miss reads the whole page. One for each `p` is 5,000 times 5,000 elements.
    let mut doc = parse(&format!("<!doctype html><body>{}</body>", "<p>text</p>".repeat(5000)));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, "body:has(.x) p { color: red }", Origin::Author);
    let meter = crate::matching::HasMeter::start(u64::MAX);
    rules.compute(&doc);
    assert!(meter.work() < 20_000, "{}", meter.work());
}
