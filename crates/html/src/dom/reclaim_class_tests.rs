//! Tests of the class lists of an element that takes the slot of a dead one.

use super::*;

fn no_pins(_: &mut dyn FnMut(&mut Span)) {}

/// An element that a parser makes in the slot of a dead element has its own classes, not the classes of the dead element.
#[test]
fn a_reused_slot_has_the_classes_of_the_new_element() {
    for free in [Free::Wait, Free::Now] {
        let mut doc = Document::new();
        let root = doc.root();
        let body = doc.insert_element(root, None, "body", &[] as &[(&str, &str)]);
        let (old, new) = (doc.class_id("reuse-old"), doc.class_id("reuse-new"));
        let top = doc.insert_element(body, None, "div", &[] as &[(&str, &str)]);
        let dead = doc.insert_element(top, None, "div", &[("class", "reuse-old")]);
        doc.detach(top);
        assert!(doc.with_classes(dead, |list| list == [old]), "a style pass made the list of the element");
        assert_eq!(doc.reclaim(&[body], &mut no_pins, free), 1);
        let mut made = Vec::new();
        for _ in 0..4 {
            made.push(doc.insert_element(body, None, "div", &[("class", "reuse-new")]));
        }
        assert!(made.contains(&top) && made.contains(&dead), "the new elements took the slots");
        for el in made {
            assert!(doc.has_class_id(el, new) && !doc.has_class_id(el, old), "{el:?}");
            assert!(doc.with_classes(el, |list| list == [new]), "{el:?}");
        }
    }
}
