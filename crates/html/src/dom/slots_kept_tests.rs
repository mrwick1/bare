//! The slot assignment stays until one of its inputs changes. In a test build each read compares it with a new one (`Document::slots`).

use super::*;

fn find(doc: &Document, tag: &str) -> NodeId {
    let mut stack = vec![doc.root()];
    while let Some(n) = stack.pop() {
        if matches!(*doc.data(n), NodeData::Element { name, .. } if doc.atom_str(name) == tag) {
            return n;
        }
        stack.extend(doc.children(n));
    }
    panic!("no {tag}");
}

#[test]
fn a_change_that_no_slot_reads_keeps_the_assignment() {
    let mut doc = crate::tree::parse("<!doctype html><body><p>text</p><x-a><i>light</i></x-a>");
    let (p, host, light) = (find(&doc, "p"), find(&doc, "x-a"), find(&doc, "i"));
    let root = doc.attach_shadow(host, true);
    let wrap = doc.insert_element(root, None, "div", &[("class", "")]);
    let slot = doc.insert_element(wrap, None, "slot", &[("class", "")]);
    assert_eq!(doc.assigned_slot(light), Some(slot));
    let kept = |doc: &mut Document| doc.slots.get_mut().is_some();
    doc.set_attr(light, "class", "a");
    doc.set_attr(p, "name", "a");
    doc.insert_element(p, None, "b", &[("name", "z")]);
    doc.detach(p);
    doc.insert_element(wrap, None, "b", &[("class", "")]);
    assert!(kept(&mut doc));
    let edits: [fn(&mut Document, [NodeId; 4]); 5] = [
        |doc, [_, light, ..]| doc.set_attr(light, "slot", "a"),
        |doc, [_, _, slot, _]| doc.set_attr(slot, "name", "a"),
        |doc, [_, light, ..]| drop(doc.remove_attr(light, "slot")),
        |doc, [host, ..]| drop(doc.insert_element(host, None, "u", &[("class", "")])),
        |doc, [.., wrap]| doc.detach(wrap),
    ];
    for (i, edit) in edits.into_iter().enumerate() {
        doc.assigned_slot(light);
        edit(&mut doc, [host, light, slot, wrap]);
        assert!(!kept(&mut doc), "{i}");
    }
}

#[test]
fn random_changes_give_the_assignment_of_a_new_table() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut taken = 0;
    for _ in 0..8 {
        let mut doc = crate::tree::parse("<!doctype html><body><p></p>");
        let body = find(&doc, "body");
        let (mut all, mut roots) = (vec![body], vec![body]);
        for _ in 0..200 {
            let el = all[rnd(all.len())];
            let place = if rnd(2) == 0 { roots[rnd(roots.len())] } else { el };
            match rnd(8) {
                0..3 => all.push(doc.insert_element(place, None, ["slot", "slot", "b", "x-a"][rnd(4)], &[(["slot", "name", "class"][rnd(3)], ["", "a", "b"][rnd(3)])])),
                3 if el != body && doc.shadow_root(el).is_none() => roots.push(doc.attach_shadow(el, true)),
                4 => doc.set_attr(el, ["slot", "name", "class"][rnd(3)], ["", "a", "b"][rnd(3)]),
                5 => drop(doc.remove_attr(el, ["slot", "name"][rnd(2)])),
                6 if el != body => doc.detach(el),
                7 if el != body && doc.parent(el).is_none() => {
                    // Not in its own tree, also through a host.
                    let mut up = Some(place);
                    while let Some(n) = up.filter(|&n| n != el) {
                        up = doc.parent_or_host(n);
                    }
                    if up.is_none() {
                        doc.move_to(el, place, None);
                    }
                }
                _ => doc.append_text(place, "t"),
            }
            taken += all.iter().filter(|&&n| doc.assigned_slot(n).is_some()).count();
        }
    }
    assert!(taken > 2_000, "{taken}");
}
