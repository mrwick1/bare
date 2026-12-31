//! A custom element that is defined, a `:state()` and a new shadow root style only what they reach.

use bare_html::dom::{DAMAGE_FRAME, NodeId};

use crate::cascade::Origin;
use crate::restyle_part_tests::{elements, page, restyle};

#[test]
fn a_custom_element_styles_only_what_reads_its_state() {
    for (css, most) in [("i { color: red }", 1), ("x-a:not(:defined) { opacity: 0 }", 1), (":defined > b { color: blue } :state(on) { left: 1px }", 2)] {
        let (mut doc, rules) = page(css, &format!("<x-a><b>t</b></x-a>{}", "<i>t</i>".repeat(200)));
        let el = *elements(&doc).iter().find(|&&n| doc.element_name(n) == "x-a").unwrap();
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        doc.set_custom_state(el, Some(1));
        doc.set_states(el, vec!["on".into()]);
        let n = restyle(&mut doc, &rules, &mut st);
        assert!(n.is_some_and(|n| n <= most), "{css}: {n:?}");
        assert_eq!(st.style(el), rules.compute(&doc).style(el), "{css}");
    }
}

#[test]
fn random_states_and_shadow_roots_equal_a_full_cascade() {
    const CSS: &str = "x-a:not(:defined) { color: red } x-a:defined .c { margin-left: 3px } :state(on) { top: 4px } x-a:state(on) + .b { left: 5px } :state(off) ~ b { right: 1px }\
        div:has(:state(on)) { width: 6px } .a:has(> :not(:defined)) .c { height: 7px } b:is(:state(on) b, .d) { color: blue } x-a { color: green } .b { font-size: 20px }";
    const INNER: &str = ":host(:state(on)) b { padding-left: 2px } :host(:not(:defined)) { color: pink } ::slotted(.c) { color: teal } ::slotted(:state(on)) { top: 9px }";
    const CLASSES: [&str; 6] = ["a", "b", "c", "d", "a b", ""];
    const STATES: [&[&str]; 4] = [&[], &["on"], &["off"], &["on", "off"]];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut restyled, mut roots) = (0, 0);
    for round in 0..25 {
        let (mut doc, mut rules) = page(CSS, "<div></div>");
        for _ in 0..40 {
            let e = elements(&doc);
            doc.insert_element(e[2 + rnd(e.len() - 2)], None, ["x-a", "x-a", "b", "div"][rnd(4)], &[("class", CLASSES[rnd(6)])]);
        }
        // The hosts that have a tree when the rules are made: their sheet is in the rules.
        for host in elements(&doc) {
            if doc.element_name(host) == "x-a" && rnd(4) == 0 {
                let t = doc.attach_shadow(host, true);
                rules.add_scoped(&mut doc, INNER, Origin::Author, None, t);
            }
        }
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        for step in 0..60 {
            for _ in 0..1 + rnd(3) {
                let els = elements(&doc);
                let pick = els[2 + rnd(els.len() - 2)];
                let custom = doc.element_name(pick) == "x-a";
                match rnd(8) {
                    0 | 1 if custom => doc.set_custom_state(pick, [None, Some(1), Some(2)][rnd(3)]),
                    2 | 3 if custom => doc.set_states(pick, STATES[rnd(4)].iter().map(|&s| s.into()).collect()),
                    4 if custom && doc.shadow_root(pick).is_none() => {
                        let t = doc.attach_shadow(pick, true);
                        roots += 1;
                        if rnd(2) == 0 {
                            doc.insert_element(t, None, ["slot", "b"][rnd(2)], &[("class", "b")]);
                        }
                    }
                    5 => match doc.shadow_root(pick) {
                        Some(t) => drop(doc.insert_element(t, None, ["slot", "b", "x-a"][rnd(3)], &[("class", CLASSES[rnd(6)])])),
                        None => drop(doc.insert_element(pick, None, "b", &[("class", CLASSES[rnd(6)])])),
                    },
                    6 if els.len() > 20 && doc.shadow_root(pick).is_none() && doc.children(pick).count() == 0 => doc.detach(pick),
                    _ => doc.set_attr(pick, "class", CLASSES[rnd(6)]),
                }
            }
            assert!(restyle(&mut doc, &rules, &mut st).is_some(), "round {round} step {step}: no change here needs the whole page");
            restyled += 1;
            let full = rules.compute(&doc);
            let shown = |n: NodeId| std::iter::successors(Some(n), |&n| doc.flat_parent(n)).last() == Some(doc.root());
            for e in elements(&doc) {
                assert_eq!(st.style(e), full.style(e), "round {round} step {step} {e:?} shown {}", shown(e));
            }
        }
    }
    assert!(restyled == 1500 && roots > 50, "{restyled} {roots}");
}
