//! Tests of the index of names with elements that take the slots of dead ones.

use super::*;

fn no_pins(_: &mut dyn FnMut(&mut Span)) {}

#[test]
fn an_element_in_the_slot_of_a_dead_one_is_in_the_index() {
    for free in [Free::Wait, Free::Now] {
        let mut doc = Document::new();
        let root = doc.root();
        let body = doc.insert_element(root, None, "body", &[] as &[(&str, &str)]);
        for _ in 0..600 {
            doc.insert_element(body, None, "p", &[] as &[(&str, &str)]);
        }
        let dead = doc.insert_element(body, None, "old", &[("was", "")]);
        doc.class_walked(1 << 20);
        let find = |doc: &Document, tag: &str, attr: &str| {
            let (mut n, tag, attr) = (0, doc.find_atom(tag).unwrap(), doc.find_atom(attr).unwrap());
            (doc.name_candidates([Named::Tag(tag)].into_iter(), &mut n).unwrap(), doc.name_candidates([Named::Attr(attr)].into_iter(), &mut n).unwrap())
        };
        assert_eq!(find(&doc, "old", "was"), (vec![dead], vec![dead]));
        doc.detach(dead);
        assert_eq!(doc.reclaim(&[body], &mut no_pins, free), 1);
        assert_eq!(find(&doc, "old", "was"), (vec![], vec![]));
        // No attribute: only the hook of the reused slot can tell the index.
        let bare = doc.insert_element(body, None, "new", &[] as &[(&str, &str)]);
        assert_eq!(bare, dead, "the new element took the slot");
        doc.set_attr(bare, "now", "1");
        assert_eq!(find(&doc, "new", "now"), (vec![bare], vec![bare]));
        assert_eq!(find(&doc, "old", "was"), (vec![], vec![]));
    }
}
