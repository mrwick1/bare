//! `nearest_with` gives the answer of a plain walk up, after each change of the tree.

use super::*;

fn plain(doc: &Document, el: NodeId, name: Atom) -> Option<NodeId> {
    std::iter::successors(Some(el), |&n| doc.parent(n).or_else(|| doc.shadow_host(n))).find(|&n| doc.attr(n, name).is_some())
}

#[test]
fn the_kept_answers_follow_the_changes() {
    let mut doc = crate::tree::parse("<div><div><p><b></b></p><div><p></p></div></div><div><i></i></div></div>");
    let (lang, dir, other) = (doc.intern("lang"), doc.intern("dir"), doc.intern("title"));
    let mut seed = 7u32;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as usize % n
    };
    let els = |doc: &Document| (0..doc.len()).map(NodeId::from_index).filter(|&n| matches!(doc.data(n), NodeData::Element { .. })).collect::<Vec<_>>();
    let mut found = 0;
    for _ in 0..400 {
        let all = els(&doc);
        let (a, b) = (all[next(all.len())], all[next(all.len())]);
        match next(6) {
            0 => doc.set_attr(a, "lang", "fr"),
            1 => doc.set_attr(a, "dir", "rtl"),
            2 => {
                doc.remove_attr(a, "lang");
            }
            3 if doc.shadow_root(a).is_none() && doc.len() < 60 => {
                let root = doc.attach_shadow(a, true);
                let el = doc.create_element("u");
                doc.move_to(el, root, None);
            }
            4 if doc.parent(a).is_some() && std::iter::successors(Some(b), |&n| doc.parent(n).or_else(|| doc.shadow_host(n))).all(|n| n != a) => {
                doc.detach(a);
                doc.move_to(a, b, None);
            }
            _ => doc.set_attr(b, "title", "x"),
        }
        for n in els(&doc) {
            for name in [lang, dir, lang, other] {
                let want = plain(&doc, n, name);
                assert_eq!(doc.nearest_with(n, name), want);
                found += want.is_some() as u32;
            }
        }
    }
    assert!(found > 1000);
}
