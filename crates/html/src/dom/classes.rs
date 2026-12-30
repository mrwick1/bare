//! A lazy index of the class names, so a query for a rare or an absent class needs no walk of the tree.
//!
//! The index maps the hash of a class name to the elements that may carry it. It holds every element that had the name since the index was made, in
//! the tree or not, so it needs no hook for a node that joins, leaves or moves. A write of `class` only puts the element in a list (`dirty`); the next
//! look-up reads the names of these elements. A name that goes is not removed: the caller checks each candidate. A name of more than `MAX` elements is
//! not kept (`Bucket::Many`), and the caller walks. A page that never walks far for a class pays no memory, and one test of a `None` at a write.

use super::*;

/// Smaller arenas are walked.
const MIN_NODES: usize = 512;
/// The index is made when the queries for a class walked this many times the nodes of the document: the build costs about three walks.
const WALKS: usize = 4;
/// The most elements kept for one name.
const MAX: usize = 64;

enum Bucket {
    One(NodeId),
    Few(Vec<NodeId>),
    Many,
}

#[derive(Default)]
pub(super) struct ClassIndex {
    names: HashMap<u64, Bucket, BuildHasherDefault<NameHash>>,
    /// The elements that got a `class` since the last look-up.
    dirty: Vec<NodeId>,
}

/// Forget the elements that a reclaim found dead (`gone` says it for a slot number).
pub(super) fn retain(ix: &mut Option<Box<ClassIndex>>, gone: &mut impl FnMut(u32) -> bool) {
    if let Some(ix) = ix {
        ix.dirty.retain(|n| !gone(n.index() as u32));
        ix.names.retain(|_, b| match b {
            Bucket::One(n) => !gone(n.index() as u32),
            Bucket::Few(v) => {
                v.retain(|n| !gone(n.index() as u32));
                !v.is_empty()
            }
            Bucket::Many => true,
        });
    }
}

impl Document {
    /// `el` got a `class`, or got its attributes at once.
    #[inline(always)]
    pub(super) fn class_added(&mut self, el: NodeId) {
        if self.classes.get_mut().is_some() {
            self.class_added_slow(el);
        }
    }

    #[inline(never)]
    fn class_added_slow(&mut self, el: NodeId) {
        let slot = self.classes.get_mut();
        let Some(ix) = slot else { return };
        if ix.dirty.last() == Some(&el) {
            return;
        }
        ix.dirty.push(el);
        // Nobody looks up now: a new index costs less than this list.
        if ix.dirty.len() > self.nodes.len() {
            *slot = None;
            self.class_walks.set(0);
        }
    }

    /// A query for a class walked `steps` nodes.
    pub fn class_walked(&self, steps: usize) {
        self.class_walks.set(self.class_walks.get().saturating_add(steps));
    }

    /// The elements that can have the class `name`: all that have it, and maybe others, in no order. `None` when the caller must walk the tree: the
    /// name is on many elements, or there is no index. `work` gets the steps done.
    pub fn class_candidates(&self, name: &str, work: &mut u64) -> Option<Vec<NodeId>> {
        if self.cuts > 0 {
            return None;
        }
        let mut slot = self.classes.borrow_mut();
        if slot.is_none() {
            if self.nodes.len() < MIN_NODES || self.class_walks.get() < WALKS * self.nodes.len() {
                return None;
            }
            *work += self.nodes.len() as u64;
            let mut ix = Box::<ClassIndex>::default();
            for i in 1..self.nodes.len() {
                if matches!(self.nodes[i].data, NodeData::Element { attrs, .. } if attrs.len > 0) {
                    self.index_classes(&mut ix, NodeId::from_index(i));
                }
            }
            *slot = Some(ix);
        }
        let ix = slot.as_mut()?;
        if !ix.dirty.is_empty() {
            let mut dirty = std::mem::take(&mut ix.dirty);
            dirty.sort_unstable_by_key(|n| n.index());
            dirty.dedup();
            *work += dirty.len() as u64;
            for el in dirty.drain(..) {
                self.index_classes(ix, el);
            }
            ix.dirty = dirty;
        }
        match ix.names.get(&ClassTable::hash(name)) {
            None => Some(Vec::new()),
            Some(Bucket::One(n)) => Some(vec![*n]),
            Some(Bucket::Few(v)) => Some(v.clone()),
            Some(Bucket::Many) => None,
        }
    }

    /// `class_candidates` for the name of a selector.
    pub fn class_id_candidates(&self, class: ClassId, work: &mut u64) -> Option<Vec<NodeId>> {
        CLASSES.with(|t| self.class_candidates(t.borrow().name(class.0 as usize), work))
    }

    fn index_classes(&self, ix: &mut ClassIndex, el: NodeId) {
        use std::collections::hash_map::Entry;
        for word in self.attr(el, Atom::CLASS).unwrap_or("").split_ascii_whitespace() {
            let bucket = match ix.names.entry(ClassTable::hash(word)) {
                Entry::Vacant(v) => {
                    v.insert(Bucket::One(el));
                    continue;
                }
                Entry::Occupied(o) => o.into_mut(),
            };
            match bucket {
                Bucket::One(n) if *n == el => {}
                Bucket::One(n) => *bucket = Bucket::Few(vec![*n, el]),
                Bucket::Few(v) if v.contains(&el) => {}
                Bucket::Few(v) => {
                    // A class that goes from element to element (`selected`) leaves the old ones here.
                    if v.len() == MAX {
                        v.retain(|&n| self.attr(n, Atom::CLASS).is_some_and(|c| c.split_ascii_whitespace().any(|w| w == word)));
                    }
                    if v.len() == MAX { *bucket = Bucket::Many } else { v.push(el) }
                }
                Bucket::Many => {}
            }
        }
    }
}
