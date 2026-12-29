//! A rule that names the parent (`.grid > *`) is offered only to the children of such a parent, and `:lang()` on an ancestor is one walk up.

use crate::cascade::{Origin, RuleSet};
use crate::values::{Property, Value};
use bare_html::dom::{Document, NodeData, NodeId};
use bare_html::tree::parse;

/// The elements of the page with the red of each one, in tree order, and the rules that they tested.
fn reds(rules: &RuleSet, doc: &Document) -> (Vec<(NodeId, u8)>, u64) {
    let before = rules.tested_candidates();
    let styles = rules.compute(doc);
    let (mut out, mut stack) = (Vec::new(), vec![doc.root()]);
    while let Some(n) = stack.pop() {
        if matches!(doc.data(n), NodeData::Element { .. }) {
            let Value::Color(c) = styles.style(n).unwrap().get(Property::TextColor) else { panic!("no color") };
            out.push((n, c.r));
        }
        let at = stack.len();
        stack.extend(doc.children(n));
        stack[at..].reverse();
    }
    (out, rules.tested_candidates() - before)
}

fn rules(doc: &mut Document, css: &str) -> RuleSet {
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(doc, css, Origin::Author);
    rules
}

#[test]
fn only_the_children_test_a_rule_that_names_the_parent() {
    // A grid with 300 elements below its 3 children, and 100 rules for its children: only `.l7`, `.l8` and `main` are on the page.
    let deep = "<b><i><u>x</u></i></b>".repeat(33);
    let mut doc = parse(&format!("<!doctype html><main id=m><div class='grid l7'><div>{deep}</div><div>{deep}</div><p>{deep}</p></div><div class='l8 grid'></div></main>"));
    let css: String = (0..100).map(|i| format!(".grid.l{i} > * {{ color: rgb({}, 0, 0) }} .grid.l{i} > div:nth-child(2) {{ color: rgb({}, 0, 0) }}", i + 1, i + 101)).collect();
    let r = rules(&mut doc, &format!("{css} main > div {{ margin: 0 }} #m > div {{ padding: 0 }} html > * {{ color: rgb(250, 0, 0) }}"));
    let (all, tested) = reds(&r, &doc);
    let of = |name: &str, nth: usize| all.iter().filter(|(n, _)| doc.element_name(*n) == name).nth(nth).unwrap().1;
    assert_eq!((of("div", 0), of("div", 1), of("div", 2), of("p", 0), of("b", 0), of("b", 40), of("main", 0)), (250, 8, 108, 8, 8, 108, 250));
    assert!(tested < 3 * all.len() as u64, "{tested} rules tested for {} elements", all.len());
}

#[test]
fn lang_on_an_ancestor_is_the_same_with_one_walk() {
    let page = "<html lang=en-us><p>1<div lang=fr><p>2<div lang=ko><p>3<div><p>4</div></div></div><div lang><p>5</div><div class=z lang=FR-ca><p>6<div lang=de><p>7";
    for (short, long) in [
        (":lang(fr) p", ":lang(fr):not(.none) p"),
        (":lang(fr) *", ":lang(fr):not(.none) *"),
        (":is(:lang(ko), :lang(de)) p", ":is(:lang(ko), :lang(de)):not(.none) p"),
        (":lang(fr, ko) div p", ":lang(fr, ko):not(.none) div p"),
        (":lang(ko) > p", ":lang(ko):not(.none) > p"),
        (":not(:lang(fr)) p", ":not(:lang(fr)):not(.none) p"),
        (".z :lang(fr) p", ".z :lang(fr):not(.none) p"),
        ("html:lang(en) p", "html:lang(en):not(.none) p"),
    ] {
        let mut doc = parse(page);
        let of = |doc: &mut Document, s: &str| {
            let r = rules(doc, &format!("{s} {{ color: rgb(9, 0, 0) }}"));
            reds(&r, doc).0
        };
        assert_eq!(of(&mut doc, short), of(&mut doc, long), "{short}");
    }
}

#[test]
fn a_new_lang_restyles_what_is_below() {
    let mut doc = parse("<html lang=en><div id=d><p>1</div>");
    let r = rules(&mut doc, ":lang(fr) p { color: rgb(9, 0, 0) }");
    let mut styles = r.compute_kept(&doc);
    doc.track_damage(bare_html::dom::DAMAGE_FRAME);
    let find = |doc: &Document, name: &str| reds(&r, doc).0.into_iter().find(|x| doc.element_name(x.0) == name).unwrap().0;
    let (html, p) = (find(&doc, "html"), find(&doc, "p"));
    doc.set_attr(html, "lang", "fr-FR");
    let marks = doc.take_damage(bare_html::dom::DAMAGE_FRAME).unwrap();
    let mut roots = Vec::new();
    assert!(marks.iter().all(|&m| r.roots(&doc, m, &mut roots)));
    assert!(r.restyle(&doc, &mut styles, &roots, &mut Vec::new()));
    let Value::Color(c) = styles.style(p).unwrap().get(Property::TextColor) else { panic!("no color") };
    assert_eq!(c.r, 9);
}
