//! Another face changes the sizes `ex`, `ch` and `lh`: only the styles that have them are made again. And the `type` of a button.

use crate::cascade::{Change, ComputedStyle, Origin, RuleSet, Styles};
use crate::values::{Property, Value, FONT_UNITS_OF};
use bare_html::dom::{Document, NodeData, NodeId, DAMAGE_FRAME};
use bare_html::tree::parse;
use std::cell::Cell;

thread_local! {
    static ZERO: Cell<f32> = const { Cell::new(0.5) };
    static LOOKS: Cell<usize> = const { Cell::new(0) };
}

fn units(_: &ComputedStyle) -> (f32, f32, f32) {
    LOOKS.set(LOOKS.get() + 1);
    (ZERO.get() / 2.0, ZERO.get(), ZERO.get() * 3.0)
}

fn elements(doc: &Document) -> Vec<NodeId> {
    let (mut out, mut stack) = (Vec::new(), vec![doc.root()]);
    while let Some(n) = stack.pop() {
        if matches!(doc.data(n), NodeData::Element { .. }) {
            out.push(n);
        }
        stack.extend(doc.children(n));
    }
    out
}

fn same(doc: &Document, a: &Styles, b: &Styles) {
    // A grid list is a number in its own table: `change` compares the lists.
    assert!(a.change(b) == Change::Same);
    for n in elements(doc) {
        for which in [crate::selector::BEFORE, crate::selector::AFTER] {
            assert!(a.generated(n, which) == b.generated(n, which));
        }
    }
}

#[test]
fn another_face_restyles_what_reads_it() {
    FONT_UNITS_OF.set(units);
    let mut doc = parse(&format!("<main><div id=a><p>1<b>2</b></div><section><i style='width:2ch'>3</i><u>4</u></section></main>{}", "<p>x</p>".repeat(50)));
    let mut rules = RuleSet::new((800.0, 600.0));
    let css = "#a{font-size:3ch}b{width:2em}u::before{content:'x';width:4ex}section{margin:calc(1px + 1lh)}main{grid-template-columns:minmax(2ch,1fr) 3px}p{margin:0}";
    rules.add(&mut doc, css, Origin::Author);
    ZERO.set(0.5);
    let before = LOOKS.get();
    let mut styles = rules.compute_kept(&doc);
    assert!(LOOKS.get() - before <= 2 * 6, "only the styles that need the font look at it");
    for zero in [0.75, 0.25, 0.5] {
        ZERO.set(zero);
        let mut roots = Vec::new();
        assert!(rules.font_roots(&doc, &mut styles, &mut roots));
        assert!(roots.len() < 8, "{}", roots.len());
        assert!(rules.restyle(&doc, &mut styles, &roots, &mut Vec::new()));
        same(&doc, &styles, &rules.compute_kept(&doc));
    }
    let b = elements(&doc).into_iter().find(|&n| doc.element_name(n) == "b").unwrap();
    assert_eq!(styles.style(b).unwrap().px(Property::Width), 48.0);
}

#[test]
fn the_type_of_a_button_reaches_its_form_only() {
    let mut doc = parse("<form><button id=a>1</button><p><button id=b>2</button><i>x</i></p></form><button id=c>3</button><p>4");
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, "button:default{color:rgb(9,0,0)}button:default + i{color:rgb(8,0,0)}button:enabled{margin:0}[type=button]{padding:1px}", Origin::Author);
    let mut styles = rules.compute_kept(&doc);
    doc.track_damage(DAMAGE_FRAME);
    let of = |doc: &Document, id: &str| elements(doc).into_iter().find(|&n| doc.attr(n, bare_html::dom::Atom::ID) == Some(id)).unwrap();
    for (id, to) in [("c", "button"), ("a", "button"), ("b", "reset"), ("a", "submit"), ("c", "submit")] {
        doc.set_attr(of(&doc, id), "type", to);
        let marks = doc.take_damage(DAMAGE_FRAME).unwrap();
        let mut roots = Vec::new();
        assert!(marks.iter().all(|&m| rules.roots(&doc, m, &mut roots)), "{id} {to}");
        assert!(rules.restyle(&doc, &mut styles, &roots, &mut Vec::new()));
        same(&doc, &styles, &rules.compute_kept(&doc));
        let Value::Color(red) = styles.style(of(&doc, "b")).unwrap().get(Property::TextColor) else { panic!("no color") };
        assert_eq!(red.r, if (id, to) == ("a", "button") { 9 } else { 0 }, "{id} {to}");
    }
}
