//! `RuleSet::style_hidden` on a page with shadow trees gives what the whole cascade (`compute_for`) gives.

use bare_html::dom::{DAMAGE_FRAME, NodeId};

use crate::cascade::Origin;
use crate::restyle_part_tests::{elements, page, restyle};

#[test]
fn a_hidden_read_equals_the_whole_cascade() {
    const CSS: &str = ".h { display: none } x-a::part(p) { color: red } .a::part(q) { margin-left: 3px } .a { color: green } .b .c { opacity: .5 } .a > b { left: 2px }\
        x-a { top: 7px } b { width: 3em } .b { font-size: 20px } slot { color: blue }";
    const INNER: &str = ":host { color: teal } :host(.b) { padding-top: 9px } :host-context(.c) b { right: 4px } ::slotted(b) { left: 5px } ::slotted(.a) { color: pink !important }\
        .h { display: none } .a { opacity: .25 } b { right: 1px } slot { font-size: 11px } x-a::part(p) { padding-left: 2px } .c b { height: 8px }";
    const CLASSES: [&str; 8] = ["a", "b", "c", "h", "a b", "h a", "", "b c"];
    const NAMES: [&str; 4] = ["p", "q", "p q", ""];
    let mut seed = 0x51_7C_C1_B7_27_22_0A_95u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    // The hidden elements of the document, in a shadow tree and in a slot, and the ones that no slot takes.
    let mut seen = [0; 4];
    for round in 0..40 {
        let (mut doc, mut rules) = page(CSS, "<p></p>");
        let mut trees: Vec<NodeId> = Vec::new();
        for _ in 0..40 {
            let all = elements(&doc);
            let place = if trees.is_empty() || rnd(3) != 0 { all[2 + rnd(all.len() - 2)] } else { trees[rnd(trees.len())] };
            let tag = ["x-a", "b", "div", "slot", "slot"][rnd(5)];
            let el = doc.insert_element(place, None, tag, &[("class", CLASSES[rnd(8)]), ("part", NAMES[rnd(4)]), ("exportparts", NAMES[rnd(4)])]);
            if tag == "x-a" {
                let root = doc.attach_shadow(el, true);
                trees.push(root);
                if rnd(4) != 0 {
                    doc.insert_element(root, None, "slot", &[("class", CLASSES[rnd(8)])]);
                }
            }
        }
        for &t in trees.iter().step_by(1 + round % 2) {
            rules.add_scoped(&mut doc, INNER, Origin::Author, None, t);
        }
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        for step in 0..6 {
            let page = rules.compute(&doc);
            for e in elements(&doc) {
                if page.style(e).is_some() {
                    continue;
                }
                let full = rules.compute_for(&doc, Some(e));
                let got = rules.style_hidden(&doc, &mut st, e);
                assert_eq!(got.as_ref(), full.style(e), "round {round} step {step} {e:?}");
                seen[if got.is_none() { 3 } else if doc.assigned_slot(e).is_some() { 2 } else { usize::from(doc.tree_root(e) != doc.root()) }] += 1;
            }
            for e in elements(&doc) {
                assert_eq!(st.style(e), page.style(e), "a hidden read changed the page");
            }
            let all = elements(&doc);
            let pick = all[2 + rnd(all.len() - 2)];
            doc.set_attr(pick, "class", CLASSES[rnd(8)]);
            if restyle(&mut doc, &rules, &mut st).is_none() {
                st = rules.compute_kept(&doc);
            }
        }
    }
    assert!(seen.iter().all(|&n| n > 100), "{seen:?}");
}
