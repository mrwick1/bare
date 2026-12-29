//! A rule with more than one class in its last part goes under the rarest one, so a class that all rules share does not make each element
//! read all the rules (airbnb.com: `.dir.atm_a`, `.dir.atm_b` and thousands more).

use crate::cascade::{Origin, RuleSet};
use crate::color::Color;
use crate::values::{Property, Value};
use bare_html::dom::NodeData;
use bare_html::tree::parse;

const N: usize = 400;

/// The rules that the elements tested, and the red of each `p`. `rule` gives the selector of rule `i`.
fn run(rule: impl Fn(usize) -> String) -> (u64, Vec<u8>) {
    let html: String = (0..N).map(|i| format!("<p class='dir a{i} x'>t</p>")).collect();
    let css: String = (0..N).map(|i| format!("{} {{ color: rgb({}, 0, 0) }}", rule(i), i % 251 + 1)).collect();
    let mut doc = parse(&format!("<!doctype html><body>{html}"));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, &css, Origin::Author);
    let styles = rules.compute(&doc);
    let body = doc.children(doc.root()).last().and_then(|h| doc.children(h).last()).unwrap();
    let reds = doc
        .children(body)
        .filter(|&n| matches!(doc.data(n), NodeData::Element { .. }))
        .map(|n| match styles.style(n).unwrap().get(Property::TextColor) {
            Value::Color(Color { r, .. }) => r,
            v => panic!("{v:?}"),
        })
        .collect();
    (rules.tested_candidates(), reds)
}

#[test]
fn a_class_that_all_rules_share_is_not_the_key() {
    let want: Vec<u8> = (0..N).map(|i| (i % 251 + 1) as u8).collect();
    for rule in [|i| format!(".dir.a{i}"), |i| format!(".a{i}.dir"), |i| format!(".x.dir.a{i}"), |i| format!("p.dir.a{i}:not(.b)")] {
        let (tested, reds) = run(rule);
        assert_eq!(reds, want, "{}", rule(0));
        assert!(tested < 5 * N as u64, "{}: {tested} rules tested for {N} elements", rule(0));
    }
}
