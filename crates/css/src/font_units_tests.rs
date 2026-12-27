//! `ex` and `ch` are sizes of the font of the element, and of the parent in `font-size`.

use crate::cascade::{ComputedStyle, Origin, RuleSet};
use crate::values::{Property, Value, FONT_UNITS_OF};

/// The faces of the tests: a bold font has other sizes.
fn units(s: &ComputedStyle) -> (f32, f32, f32) {
    let lh = if let Value::Number(n) = s.get(Property::LineHeight) { n } else { s.px(Property::LineHeight) / s.px(Property::FontSize) };
    if s.get(Property::FontWeight) == Value::Number(700.0) { (0.25, 0.75, lh) } else { (0.5, 0.6, lh) }
}

fn px(css: &str, id: &str, p: Property) -> f32 {
    FONT_UNITS_OF.set(units);
    let mut doc = bare_html::tree::parse("<div id=a><p id=b>x</p></div>");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, css, Origin::Author);
    let styles = rules.compute(&doc);
    let mut todo = vec![doc.root()];
    let el = loop {
        let n = todo.pop().expect("the element");
        if doc.attr(n, bare_html::dom::Atom::ID) == Some(id) {
            break n;
        }
        todo.extend(doc.children(n));
    };
    styles.style(el).unwrap().px(p)
}

#[test]
fn the_font_of_the_element() {
    assert_eq!(px("#b { font-size: 20px; width: 3ch; height: 2ex }", "b", Property::Width), 36.0);
    assert_eq!(px("#b { font-size: 20px; width: 3ch; height: 2ex }", "b", Property::Height), 20.0);
    // The weight comes after the width in the sheet, and it counts.
    assert_eq!(px("#b { width: 2ch; font-weight: bold; font-size: 20px }", "b", Property::Width), 30.0);
    // An inherited weight counts too.
    assert_eq!(px("#a { font-weight: bold; font-size: 20px } #b { width: 2ch }", "b", Property::Width), 30.0);
}

#[test]
fn the_font_of_the_parent_in_font_size() {
    assert_eq!(px("#a { font-size: 20px } #b { font-weight: bold; font-size: 2ex }", "b", Property::FontSize), 20.0);
}

#[test]
fn in_a_calc() {
    assert_eq!(px("#b { font-size: 10px; width: calc(1em + 2ch + 4ex) }", "b", Property::Width), 42.0);
}

#[test]
fn lh_is_the_line_height_of_the_element() {
    assert_eq!(px("#a { line-height: 5 } #b { font-size: 20px; line-height: 2; margin-left: calc(1lh - 4px) }", "b", Property::MarginLeft), 36.0);
    assert_eq!(px("#a { line-height: 30px } #b { font-size: 20px; width: 2lh }", "b", Property::Width), 60.0);
}
