//! A lazy index of the `id` attributes, so `getElementById` and `#id` need no walk of the tree.
//!
//! The index maps the hash of an id value to the elements that carry it. It holds every live element with a non-empty `id`, in the tree or not,
//! so it needs no hook for a node that joins, leaves or moves. It changes only when an element gets, changes or loses its `id`, and when
//! a dead tree is queued (`reclaim`). A lookup checks each candidate: the value is the same (the hash may collide), and the root is above it. Two
//! hits under the root need the tree order: the lookup does not answer, and the caller walks. A page that never looks up an id pays no memory and
//! one test of a `None` at an element that gets attributes.

use super::*;

/// Smaller arenas are walked: the walk costs less than the index.
pub(super) const MIN_NODES: usize = 512;
/// A document walks this many lookups before the index is built.
pub(super) const FREE_WALKS: u8 = 3;
/// More candidates than this are walked.
const MAX_CANDIDATES: usize = 8;

type Map<V> = HashMap<u64, V, BuildHasherDefault<NameHash>>;

/// The elements with an `id`, by the hash of its value. `first` holds one element for each hash; `more` holds the others, which are rare (a repeated id
/// or a collision), so it costs nothing for a page with unique ids.
#[derive(Default)]
pub(super) struct IdIndex {
    first: Map<NodeId>,
    more: Map<Vec<NodeId>>,
}

impl IdIndex {
    fn add(&mut self, hash: u64, el: NodeId) {
        match self.first.entry(hash) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(el);
            }
            std::collections::hash_map::Entry::Occupied(_) => self.more.entry(hash).or_default().push(el),
        }
    }

    fn remove(&mut self, hash: u64, el: NodeId) {
        if self.first.get(&hash) == Some(&el) {
            self.first.remove(&hash);
        } else if let Some(v) = self.more.get_mut(&hash) {
            if let Some(at) = v.iter().position(|&n| n == el) {
                v.swap_remove(at);
            }
            if v.is_empty() {
                self.more.remove(&hash);
            }
        }
    }
}

fn id_hash(value: &str) -> u64 {
    let mut h = Fnv::default();
    h.write(value.as_bytes());
    h.finish()
}

/// Forget the elements that a reclaim found dead (`gone` says it for a slot number).
pub(super) fn retain(ix: &mut Option<Box<IdIndex>>, gone: &mut impl FnMut(u32) -> bool) {
    if let Some(ix) = ix {
        ix.first.retain(|_, n| !gone(n.index() as u32));
        ix.more.retain(|_, v| {
            v.retain(|n| !gone(n.index() as u32));
            !v.is_empty()
        });
    }
}

impl Document {
    /// `el` got its attributes at once (the parser, a clone, an import): index its `id` and its classes, if the indexes exist.
    #[inline(always)]
    pub(super) fn id_added(&mut self, el: NodeId) {
        if self.ids.get_mut().is_some() {
            self.id_added_slow(el);
        }
        self.class_added(el);
    }

    #[inline(never)]
    fn id_added_slow(&mut self, el: NodeId) {
        if let Some(v) = self.attr(el, Atom::ID).filter(|v| !v.is_empty()) {
            let hash = id_hash(v);
            self.ids.get_mut().as_mut().unwrap().add(hash, el);
        }
    }

    /// The `id` of `el` becomes `new` (`None`: it goes). Call it before the attribute changes.
    pub(super) fn id_set(&mut self, el: NodeId, new: Option<&str>) {
        if self.ids.get_mut().is_none() {
            return;
        }
        let old = self.attr(el, Atom::ID).filter(|v| !v.is_empty()).map(id_hash);
        let ix = self.ids.get_mut().as_mut().unwrap();
        if let Some(old) = old {
            ix.remove(old, el);
        }
        if let Some(v) = new.filter(|v| !v.is_empty()) {
            ix.add(id_hash(v), el);
        }
    }

    /// The first element under `root` (not `root`) that has the `id` `want`, in tree order: `Some(None)` when there is none. `None` when the caller must
    /// walk the tree: the arena is small, a parser cut is open (the links are not whole), or the answer needs a tree order. `work` gets the steps done.
    pub fn find_id(&self, root: NodeId, want: &str, work: &mut u64) -> Option<Option<NodeId>> {
        // The index holds no empty id.
        if self.cuts > 0 || want.is_empty() {
            return None;
        }
        let mut slot = self.ids.borrow_mut();
        if slot.is_none() {
            // A page that asks once or twice walks: the build costs about three walks.
            let asks = self.id_asks.get();
            self.id_asks.set(asks.saturating_add(1));
            if self.nodes.len() < MIN_NODES || asks < FREE_WALKS {
                return None;
            }
            *work += self.nodes.len() as u64;
            *slot = Some(Box::new(self.build_ids()));
        }
        let ix = slot.as_ref()?;
        let hash = id_hash(want);
        let more = ix.more.get(&hash).map_or(&[][..], |v| &v[..]);
        if more.len() >= MAX_CANDIDATES {
            return None;
        }
        let mut hit = None;
        for &n in ix.first.get(&hash).iter().copied().chain(more) {
            *work += 1;
            if self.attr(n, Atom::ID) != Some(want) {
                continue;
            }
            let mut up = self.nodes[n.index()].parent;
            while let Some(p) = up {
                *work += 1;
                if p == root {
                    break;
                }
                up = self.nodes[p.index()].parent;
            }
            if up.is_some() {
                if hit.is_some() {
                    return None;
                }
                hit = Some(n);
            }
        }
        Some(hit)
    }

    /// Every live element that has a non-empty `id`: the nodes of a dead tree that waits for a slot are not live.
    fn build_ids(&self) -> IdIndex {
        let mut ix = IdIndex::default();
        let mut dead = (self.dead.is_some()).then(|| reclaim::dead_tester(&self.nodes));
        for i in 1..self.nodes.len() {
            if let NodeData::Element { attrs, .. } = self.nodes[i].data
                && attrs.len > 0
                && let Some(v) = self.attr(NodeId::from_index(i), Atom::ID).filter(|v| !v.is_empty())
                && !dead.as_mut().is_some_and(|d| d(i as u32))
            {
                ix.add(id_hash(v), NodeId::from_index(i));
            }
        }
        ix
    }
}
