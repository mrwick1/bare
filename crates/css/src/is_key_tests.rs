//! A rule whose last part has its classes only in an `:is()` or a `:where()`, and a `:root` rule, are not read by each element.

use crate::cascade::{Origin, RuleSet, Styles};
use crate::matching::matches;
use crate::selector::parse_selector_list;
use crate::values::{Property, Value};
use bare_html::dom::{Document, NodeData, NodeId};
use bare_html::tree::parse;

const VIEW: (f32, f32) = (800.0, 600.0);

fn elements(doc: &Document) -> Vec<NodeId> {
    let (mut all, mut k) = (vec![doc.root()], 0);
    while k < all.len() {
        let kids: Vec<_> = doc.children(all[k]).collect();
        all.extend(kids);
        k += 1;
    }
    all.retain(|&n| matches!(doc.data(n), NodeData::Element { .. }));
    all
}

fn compute(doc: &mut Document, css: &str) -> (RuleSet, Styles) {
    let mut rules = RuleSet::new(VIEW);
    rules.add(doc, css, Origin::Author);
    let styles = rules.compute(doc);
    (rules, styles)
}

/// The rules tested for 300 elements and 300 rules.
fn tested(rule: impl Fn(usize) -> String) -> u64 {
    let html: String = (0..300).map(|i| format!("<p class='a{i} x'>t</p>")).collect();
    let css: String = (0..300).map(|i| format!("{} {{ color: red }}", rule(i))).collect();
    compute(&mut parse(&html), &css).0.tested_candidates()
}

#[test]
fn an_element_reads_only_the_rules_for_its_own_names() {
    for rule in [|i| format!(":is(.a{i}:hover, .a{i}.b)"), |i| format!(":where(.a{i})"), |i| format!(":where(.b .a{i}, .c{i})"), |i| format!("p:is(.a{i})"), |i| format!(":root:not(.b{i})")] {
        let n = tested(rule);
        assert!(n < 1500, "{}: {n}", rule(0));
    }
}

/// Each selector styles just the elements that the matcher says, whatever list the rule is in.
#[test]
fn the_list_of_a_rule_never_changes_what_it_matches() {
    let html = "<!doctype html><html class=r lang=en><body class='a b' id=q><h1 class=a>t</h1><h2 id=i class='b c'>t</h2><main data-x=1 class='a b c d'><p class='d a'>t<i data-x=2 data-y>t</i></p>\
                <svg class=c><g id=j></g></svg><a href=x class=b>t</a><input disabled class=a></main></body>";
    let args = [".a", ".b", "#i", "h1", "h2", "[data-x]", "[data-x='2']", ".a.b", "p.d", "i[data-y]", ".b .a", "main > *", ":first-child", ":not(.a)", "*", ":root", ".r"];
    let mut selectors: Vec<String> = Vec::new();
    for a in args {
        for b in args {
            for f in [":is(%)", ":where(%)", "main :is(%)", "p:is(%)", ".a:is(%)", "[data-x]:is(%)", ":is(%):is(.d, i)", ":not(%)", ":is(:is(%), #j)"] {
                selectors.push(f.replace('%', &format!("{a}, {b}")));
            }
        }
    }
    selectors.extend([":root", "html:root", ":root.r", ":root:is(.r, .a)", ":root > body", ":root:not(.r)"].map(String::from));
    let mut hits = 0;
    for sel in selectors {
        let mut doc = parse(html);
        let (_, styles) = compute(&mut doc, &format!("{sel} {{ z-index: 7 }}"));
        let list = parse_selector_list(&sel, &mut doc).unwrap();
        for n in elements(&doc) {
            let Some(style) = styles.style(n) else { continue };
            let want = list.iter().any(|s| matches(&doc, n, s));
            let got = style.get(Property::ZIndex) != Value::Keyword(crate::values::Keyword::Auto);
            assert_eq!(got, want, "{sel} on {}", doc.element_name(n));
            hits += want as u32;
        }
    }
    assert!(hits > 5000, "{hits}");
}
