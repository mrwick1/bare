//! A lazy index of the class names, the attribute names and the tag names, so a query for a rare or an absent name needs no walk of the tree.
//!
//! The index maps the key of a name (`Named`) to the elements that may carry it. It holds every element that had the name since the index was made, in
//! the tree or not, so it needs no hook for a node that joins, leaves or moves. A write of `class`, or of an attribute that the element did not have,
//! only puts the element in a list (`dirty`); the next look-up reads the names of these elements, and of the nodes that came at the end of the arena
//! since the last one (`seen`). A name that goes is not removed: the caller checks each candidate. A name of more than `MAX` elements is not kept
//! (`Bucket::Many`), and the caller walks. A page that never walks far for a name pays no memory, and one test of a `None` at a write.

use super::*;

/// Smaller arenas are walked.
const MIN_NODES: usize = 512;
/// The index is made when the queries for a name walked this many times the nodes of the document: the build costs about three walks.
const WALKS: usize = 4;
/// The most elements kept for one name.
const MAX: usize = 4096;
/// The length at which a list first drops the elements that lost the name.
const CLEAN: usize = 64;
/// A name with more than one element for this many nodes of the arena is walked: to order that many hits costs as much.
const RARE: usize = 16;

/// A name that the index knows. An `[attr]` test of any kind needs an element with the attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Class(ClassId),
    Attr(Atom),
    Tag(Atom),
}

/// The key of a tag name (`kind` 1) or an attribute name (2). The key of a class is the hash of its name. A key that is equal for two names only gives
/// more candidates.
fn atom_key(kind: u64, name: Atom) -> u64 {
    kind << 32 | u64::from(name.0)
}

enum Bucket {
    One(NodeId),
    /// The elements in the order of the slot numbers, and the length at which those that lost the name go: twice the number that were left the last time.
    Few(Vec<NodeId>, usize),
    Many,
}

#[derive(Default)]
pub(super) struct ClassIndex {
    names: HashMap<u64, Bucket, BuildHasherDefault<NameHash>>,
    /// The elements that got a `class` or a new attribute since the last look-up.
    dirty: Vec<NodeId>,
    /// The nodes of the arena before this place were read.
    seen: usize,
}

/// Forget the elements that a reclaim found dead (`gone` says it for a slot number).
pub(super) fn retain(ix: &mut Option<Box<ClassIndex>>, gone: &mut impl FnMut(u32) -> bool) {
    if let Some(ix) = ix {
        ix.dirty.retain(|n| !gone(n.index() as u32));
        ix.names.retain(|_, b| match b {
            Bucket::One(n) => !gone(n.index() as u32),
            Bucket::Few(v, _) => {
                v.retain(|n| !gone(n.index() as u32));
                !v.is_empty()
            }
            Bucket::Many => true,
        });
    }
}

impl Document {
    /// `el` got a `class` or an attribute that it did not have, or got its attributes at once, or took the slot of a dead node.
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
        if el.index() >= ix.seen || ix.dirty.last() == Some(&el) {
            return;
        }
        ix.dirty.push(el);
        // Nobody looks up now: a new index costs less than this list.
        if ix.dirty.len() > self.nodes.len() {
            *slot = None;
            self.class_walks.set(0);
        }
    }

    /// A query for a name walked `steps` nodes.
    pub fn class_walked(&self, steps: usize) {
        self.class_walks.set(self.class_walks.get().saturating_add(steps));
    }

    /// The index, with every change read. `None`: there is none (yet), and the caller must walk the tree. `work` gets the steps done.
    fn name_index(&self, work: &mut u64) -> Option<std::cell::RefMut<'_, Box<ClassIndex>>> {
        if self.cuts > 0 {
            return None;
        }
        let mut slot = self.classes.borrow_mut();
        if slot.is_none() {
            if self.nodes.len() < MIN_NODES || self.class_walks.get() < WALKS * self.nodes.len() {
                return None;
            }
            *slot = Some(Box::default());
        }
        let ix = slot.as_mut()?;
        if ix.seen < self.nodes.len() {
            *work += (self.nodes.len() - ix.seen) as u64;
            for i in std::mem::replace(&mut ix.seen, self.nodes.len())..self.nodes.len() {
                self.index_names(ix, NodeId::from_index(i), true);
            }
        }
        if !ix.dirty.is_empty() {
            let mut dirty = std::mem::take(&mut ix.dirty);
            dirty.sort_unstable_by_key(|n| n.index());
            dirty.dedup();
            *work += dirty.len() as u64;
            for el in dirty.drain(..) {
                self.index_names(ix, el, false);
            }
            ix.dirty = dirty;
        }
        std::cell::RefMut::filter_map(slot, |s| s.as_mut()).ok()
    }

    /// The elements that can have the class `name`: all that have it, and maybe others, in no order. `None` when the caller must walk the tree: the
    /// name is on many elements, or there is no index. `work` gets the steps done.
    pub fn class_candidates(&self, name: &str, work: &mut u64) -> Option<Vec<NodeId>> {
        self.name_index(work)?.list(ClassTable::hash(name)).filter(|l| self.rare(l)).map(<[_]>::to_vec)
    }

    /// `class_candidates` for an element that must have all of `names`: the elements of the rarest one.
    pub fn name_candidates(&self, names: impl Iterator<Item = Named>, work: &mut u64) -> Option<Vec<NodeId>> {
        let ix = self.name_index(work)?;
        names.filter_map(|n| ix.list(self.name_key(n))).min_by_key(|l| l.len()).filter(|l| self.rare(l)).map(<[_]>::to_vec)
    }

    /// Does the index say that no element has one of `names`? `false` is maybe.
    pub fn name_absent(&self, mut names: impl Iterator<Item = Named>, work: &mut u64) -> bool {
        self.name_index(work).is_some_and(|ix| names.any(|n| !ix.names.contains_key(&self.name_key(n))))
    }

    fn rare(&self, list: &[NodeId]) -> bool {
        list.len() * RARE <= self.nodes.len()
    }

    fn name_key(&self, name: Named) -> u64 {
        match name {
            Named::Class(c) => CLASSES.with(|t| ClassTable::hash(t.borrow().name(c.0 as usize))),
            Named::Tag(a) => atom_key(1, a),
            Named::Attr(a) => atom_key(2, a),
        }
    }

    fn index_names(&self, ix: &mut ClassIndex, el: NodeId, new: bool) {
        let NodeData::Element { name, attrs } = self.nodes[el.index()].data else { return };
        // The name of an element never changes.
        ix.add(atom_key(1, name), el, new, |_| true);
        for a in self.attrs(attrs) {
            ix.add(atom_key(2, a.name), el, new, |n| self.attr_span(n, a.name).is_some());
            if a.name == Atom::CLASS {
                for word in self.text(a.value).split_ascii_whitespace() {
                    ix.add(ClassTable::hash(word), el, new, |n| self.attr(n, Atom::CLASS).is_some_and(|c| c.split_ascii_whitespace().any(|w| w == word)));
                }
            }
        }
    }
}

impl ClassIndex {
    /// The elements of a key. `None`: too many to keep.
    fn list(&self, key: u64) -> Option<&[NodeId]> {
        match self.names.get(&key) {
            None => Some(&[]),
            Some(Bucket::One(n)) => Some(std::slice::from_ref(n)),
            Some(Bucket::Few(v, _)) => Some(v),
            Some(Bucket::Many) => None,
        }
    }

    /// `el` has the name of `key`. `new`: this is the first read of `el`. `has` says if an element still has the name.
    fn add(&mut self, key: u64, el: NodeId, new: bool, has: impl Fn(NodeId) -> bool) {
        use std::collections::hash_map::Entry;
        let bucket = match self.names.entry(key) {
            Entry::Vacant(v) => {
                v.insert(Bucket::One(el));
                return;
            }
            Entry::Occupied(o) => o.into_mut(),
        };
        match bucket {
            Bucket::One(n) if *n == el => {}
            Bucket::One(n) => *bucket = Bucket::Few(if n.index() < el.index() { vec![*n, el] } else { vec![el, *n] }, CLEAN),
            Bucket::Few(v, clean) => {
                let place = |v: &Vec<NodeId>| if v.last().is_none_or(|l| l.index() < el.index()) { Err(v.len()) } else { v.binary_search_by_key(&el.index(), |n| n.index()) };
                let Err(mut at) = place(v) else { return };
                if v.len() == MAX || !new && v.len() >= *clean {
                    // A class that goes from element to element (`selected`) leaves the old ones here.
                    v.retain(|&n| has(n));
                    if v.len() == MAX {
                        *bucket = Bucket::Many;
                        return;
                    }
                    *clean = CLEAN.max(2 * v.len());
                    at = place(v).unwrap_or_else(|at| at);
                }
                v.insert(at, el);
            }
            Bucket::Many => {}
        }
    }
}
