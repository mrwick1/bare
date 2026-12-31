//! A radio button, an option or the type of a control: only the controls that read it get new styles.

use bare_html::dom::{DAMAGE_FRAME, NodeId, UI_CHECKED, UI_CHECKED_DIRTY};

use crate::restyle_part_tests::{elements, page, restyle};

const CSS: &str = "input:checked { color: red } input:indeterminate { color: blue } :default { left: 1px } input:checked + b { top: 2px } .g:indeterminate ~ i { top: 3px }\
    option:checked { color: teal } select:disabled option { left: 5px } :disabled { width: 6px } input:read-write { height: 7px } fieldset:has(:checked) b { right: 8px } form:has(:indeterminate) { right: 9px }";

#[test]
fn a_radio_click_styles_few_elements() {
    for css in ["input:checked + b { color: red }", "input:checked { color: red } input:indeterminate { color: blue }"] {
        let (mut doc, rules) = page(css, &format!("<form><input type=radio name=a><b></b><input type=radio name=a><b></b></form>{}", "<i>t</i>".repeat(300)));
        let el = *elements(&doc).iter().find(|&&n| doc.is_html(n, "input")).unwrap();
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        doc.set_ui(el, UI_CHECKED | UI_CHECKED_DIRTY);
        let n = restyle(&mut doc, &rules, &mut st);
        assert!(n.is_some_and(|n| n <= 8), "{css}: {n:?}");
        doc.set_attr(el, "type", "checkbox");
        let n = restyle(&mut doc, &rules, &mut st);
        assert!(n.is_some_and(|n| n <= 8), "{css}: {n:?}");
    }
}

#[test]
fn random_form_changes_equal_a_full_cascade() {
    const TYPES: [&str; 9] = ["radio", "radio", "RADIO", "checkbox", "submit", "image", "text", "button", ""];
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for round in 0..40 {
        let (mut doc, rules) = page(CSS, "<div></div>");
        for _ in 0..50 {
            let boxes: Vec<NodeId> = elements(&doc).into_iter().skip(2).filter(|&n| ["div", "form", "fieldset", "select", "optgroup"].iter().any(|t| doc.is_html(n, t))).collect();
            let to = boxes[rnd(boxes.len())];
            let name = match doc.element_name(to) {
                "select" => ["option", "option", "optgroup"][rnd(3)],
                "optgroup" => "option",
                _ => ["div", "form", "fieldset", "input", "input", "input", "input", "button", "select", "b", "i"][rnd(11)],
            };
            let class = ["", "g"][rnd(2)];
            let (kind, group) = (TYPES[rnd(9)], ["a", "b", ""][rnd(3)]);
            let to = if rnd(12) == 0 && name != "option" && name != "optgroup" { doc.shadow_root(to).unwrap_or(to) } else { to };
            let attrs = [("type", kind), ("name", group), ("class", class)];
            doc.insert_element(to, None, name, if name == "input" { &attrs } else { &[] });
            if name == "div" && rnd(5) == 0 {
                let host = *elements(&doc).last().unwrap();
                if doc.is_html(host, "div") && doc.shadow_root(host).is_none() {
                    let t = doc.attach_shadow(host, true);
                    doc.insert_element(t, None, "input", &[("type", "radio"), ("name", "a")]);
                }
            }
        }
        let mut st = rules.compute_kept(&doc);
        doc.track_damage(DAMAGE_FRAME);
        let all: Vec<NodeId> = elements(&doc).into_iter().skip(2).collect();
        let controls: Vec<NodeId> = all.iter().copied().filter(|&n| ["input", "button", "option", "optgroup", "select", "fieldset"].iter().any(|t| doc.is_html(n, t))).collect();
        for step in 0..80 {
            for _ in 0..1 + rnd(3) {
                let el = controls[rnd(controls.len())];
                match rnd(7) {
                    0 | 1 => doc.set_ui(el, [0, UI_CHECKED | UI_CHECKED_DIRTY, UI_CHECKED_DIRTY][rnd(3)]),
                    2 => doc.set_attr(el, "type", TYPES[rnd(9)]),
                    3 => doc.set_attr(el, "name", ["a", "b", ""][rnd(3)]),
                    n => {
                        let name = ["checked", "selected", "disabled"][n - 4];
                        if rnd(2) == 0 { doc.set_attr(el, name, "") } else { drop(doc.remove_attr(el, name)) }
                    }
                }
            }
            assert!(restyle(&mut doc, &rules, &mut st).is_some(), "round {round} step {step}: no change here needs the whole page");
            let full = rules.compute(&doc);
            for e in elements(&doc) {
                assert_eq!(st.style(e), full.style(e), "round {round} step {step} {} {e:?}", doc.element_name(e));
            }
        }
    }
}
