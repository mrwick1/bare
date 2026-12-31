//! A page with a `::part()` rule and a shadow tree styles only what a change reaches.

use bare_html::{dom::{DAMAGE_FRAME, Document, NodeData, NodeId}, tree::parse};

use crate::cascade::{Origin, RuleSet, Styles, UA_CSS};

pub(crate) fn elements(doc: &Document) -> Vec<NodeId> {
    let (mut all, mut i) = (vec![doc.root()], 0);
    while i < all.len() {
        let kids: Vec<_> = doc.children(all[i]).chain(doc.shadow_root(all[i]).into_iter().flat_map(|r| doc.children(r))).collect();
        all.extend(kids);
        i += 1;
    }
    all.retain(|&n| matches!(doc.data(n), NodeData::Element { .. }));
    all
}

/// The number of elements that got a style, or `None` when the page needs a full cascade.
pub(crate) fn restyle(doc: &mut Document, rules: &RuleSet, st: &mut Styles) -> Option<u64> {
    let mut roots = Vec::new();
    let marks = doc.take_damage(DAMAGE_FRAME)?;
    rules.place_roots(doc, &marks, &mut roots);
    if !marks.iter().all(|&m| rules.roots(doc, m, &mut roots)) || !rules.has_roots(doc, st, &marks, &[], &mut roots) {
        return None;
    }
    let before = rules.styled_elements();
    rules.restyle(doc, st, &roots, &mut Vec::new()).then(|| rules.styled_elements() - before)
}

pub(crate) fn page(css: &str, body: &str) -> (Document, RuleSet) {
    let mut doc = parse(&format!("<!doctype html><body>{body}</body>"));
    let mut rules = RuleSet::new((800.0, 600.0));
    rules.add(&mut doc, UA_CSS, Origin::UserAgent);
    rules.add(&mut doc, css, Origin::Author);
    (doc, rules)
}

#[test]
fn a_change_with_a_part_rule_styles_few_elements() {
    let (mut doc, rules) = page("x-a::part(p) { color: red } .on { left: 1px } .on x-a::part(p) { color: blue }", &format!("<x-a id=h></x-a>{}", "<i>t</i>".repeat(200)));
    let all = elements(&doc);
    let host = *all.iter().find(|&&n| doc.attr(n, bare_html::dom::Atom::ID) == Some("h")).unwrap();
    let root = doc.attach_shadow(host, true);
    let part = doc.insert_element(root, None, "b", &[("part", "p")]);
    let mut st = rules.compute_kept(&doc);
    assert!(st.style(part).is_some());
    doc.track_damage(DAMAGE_FRAME);
    let last = *all.last().unwrap();
    doc.set_attr(last, "style", "top: 1px");
    assert_eq!(restyle(&mut doc, &rules, &mut st), Some(1));
    // Only the part has other rules when its name goes and comes back.
    for name in ["q", "p"] {
        doc.set_attr(part, "part", name);
        assert!(restyle(&mut doc, &rules, &mut st).is_some_and(|n| n <= 1));
        assert_eq!(st.style(part), rules.compute(&doc).style(part), "{name}");
    }
}

#[test]
fn random_parts_equal_a_full_cascade() {
    const CSS: &str = "x-a::part(p) { color: red } .a::part(q) { margin-left: 3px } .b x-a::part(p) { color: blue } .c + x-a::part(r) { top: 4px }\
        x-a:has(.d)::part(p) { left: 5px } x-a:first-child::part(q) { width: 6px } [data-x]::part(p q) { height: 7px } .d::part(r) { display: none } .a { color: green } .b { opacity: .5 }";
    const INNER: &str = "x-a::part(p) { padding-left: 2px } .a::part(q) { color: pink } :host(.b) x-a::part(r) { padding-top: 9px } .c { color: teal } b { right: 1px }";
    const NAMES: [&str; 7] = ["p", "q", "r", "p q", "", "p r", "z"];
    const EXPORTS: [&str; 7] = ["p", "q: p", "p: r, q", "r, p", "", "z: q, z: p", "p: z"];
    const CLASSES: [&str; 6] = ["a", "b", "c", "d", "a b", ""];
    const ROUNDS: usize = 12;
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut restyled, mut with_parts) = (0, 0);
    for round in 0..ROUNDS {
        let (mut doc, mut rules) = page(CSS, "<p></p>");
        // Hosts in the page and hosts in the trees of hosts.
        let mut trees: Vec<NodeId> = Vec::new();
        for _ in 0..30 {
            let place = if trees.is_empty() || rnd(3) == 0 { let e = elements(&doc); e[2 + rnd(e.len() - 2)] } else { trees[rnd(trees.len())] };
            let tag = ["x-a", "b", "div"][rnd(3)];
            let el = doc.insert_element(place, None, tag, &[("class", CLASSES[rnd(6)]), ("part", NAMES[rnd(7)]), ("exportparts", EXPORTS[rnd(7)])]);
            if tag == "x-a" {
                trees.push(doc.attach_shadow(el, true));
            }
        }
        for &t in trees.iter().step_by(2) {
            rules.add_scoped(&mut doc, INNER, Origin::Author, None, t);
        }
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        for step in 0..150 {
            for _ in 0..1 + rnd(3) {
                let els = elements(&doc);
                let pick = els[2 + rnd(els.len() - 2)];
                match rnd(8) {
                    0 | 1 => doc.set_attr(pick, "class", CLASSES[rnd(6)]),
                    2 => doc.set_attr(pick, "part", NAMES[rnd(7)]),
                    3 => doc.set_attr(pick, "exportparts", EXPORTS[rnd(7)]),
                    4 => drop(doc.remove_attr(pick, ["part", "exportparts", "data-x"][rnd(3)])),
                    5 => doc.set_attr(pick, "data-x", "1"),
                    6 if els.len() > 20 && doc.shadow_root(pick).is_none() && doc.children(pick).count() == 0 => doc.detach(pick),
                    6 => drop(doc.insert_element(pick, None, "b", &[("part", NAMES[rnd(7)]), ("class", CLASSES[rnd(6)])])),
                    _ => doc.set_attr(pick, "style", ["display: none", "color: red", "", "top: 1px"][rnd(4)]),
                }
            }
            if restyle(&mut doc, &rules, &mut st).is_none() {
                st = rules.compute_kept(&doc);
                continue;
            }
            restyled += 1;
            let full = rules.compute(&doc);
            for e in elements(&doc) {
                assert_eq!(st.style(e), full.style(e), "round {round} step {step} {e:?}");
                with_parts += usize::from(full.style(e).is_some() && doc.tree_root(e) != doc.root());
            }
        }
    }
    assert!(restyled > 1000 && with_parts > 10_000, "{restyled} {with_parts}");
}
