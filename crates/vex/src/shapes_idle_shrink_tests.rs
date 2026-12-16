// Tests of `Shapes::shrink`, which the idle collection calls: the tables give back their spare room and the hash indexes of tree
// tables go, and every lookup gives the same entry after it.
use super::*;
use crate::atoms::{Atoms, SharedAtoms};
use crate::string::Chars;
use std::sync::Arc;

const WRITE: u8 = A_W | A_E | A_C;

#[test]
fn shrink_frees_spare_room_and_tree_indexes_and_keeps_every_lookup() {
    let mut heap = Heap::default();
    let mut atoms = Atoms::new(Arc::new(SharedAtoms::default()));
    let mut shapes = Shapes::default();
    let mut key = |name: &str| atoms.intern(&mut heap, Chars::One(name.as_bytes())).unwrap();
    let ks: Vec<Str> = (0..40).map(|i| key(&format!("k{i}"))).collect();
    let root = shapes.root(Layout::Object, None, MAX_INLINE);
    let all = ks.iter().fold(root, |s, &k| shapes.add(s, k, WRITE).unwrap());
    // A dictionary of its own, with a deleted key.
    let d = shapes.remove(all, ks[3]).unwrap().shape;
    assert!(shapes.get(d).is_dict());
    // The probes build the indexes.
    for &k in &ks {
        shapes.find(all, k).unwrap();
    }
    let before: Vec<Option<Entry>> = ks.iter().map(|&k| shapes.find(all, k)).chain(ks.iter().map(|&k| shapes.find(d, k))).collect();
    let tree = shapes.get(all).table;
    assert!(shapes.table(tree).index.get().is_some());
    let room = |s: &Shapes| s.tables.iter().flatten().map(|t| t.entries.capacity() - t.entries.len()).sum::<usize>();
    assert!(room(&shapes) > 0);
    shapes.shrink();
    assert!(shapes.table(tree).index.get().is_none(), "a tree table drops its index");
    assert_eq!(room(&shapes), 0);
    let after: Vec<Option<Entry>> = ks.iter().map(|&k| shapes.find(all, k)).chain(ks.iter().map(|&k| shapes.find(d, k))).collect();
    assert_eq!(before, after);
    // The tree grows on after it, and the dictionary takes new keys.
    let more = key("more");
    let next = shapes.add(all, more, WRITE).unwrap();
    assert_eq!(shapes.find(next, more).map(|e| e.slot()), Some(40));
    shapes.dict_add(d, more, WRITE);
    assert!(shapes.find(d, more).is_some() && shapes.find(d, ks[3]).is_none());
}
