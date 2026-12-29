//! What reads the place of an element among its siblings (`:first-child`, `:nth-child()`, `+`, `~`) and `:empty`. When a node comes or goes,
//! `Places::roots` restyles only the siblings on the right side of it that such a compound can match, and not all of the parent.
//!
//! A compound that is missing here gives a stale style and no error: `places_tests.rs` compares random changes with a full cascade.
//!
//! The filter (`Key`) reads the names as they are now. An element that had a name before has a mark for that change, and `RuleSet::roots`
//! restyles what the name reached.

use crate::cascade::{Scope, pseudo_args};
use crate::selector::{Combinator, Compound, Selector, Simple};
use bare_html::dom::{Atom, ClassId, Document, Fnv, Mark, NodeData, NodeId};
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;

type Names<K, V> = HashMap<K, V, BuildHasherDefault<Fnv>>;

/// The element is the next one after the change (`+`, `:first-child`).
const NEXT: u8 = 1;
/// It is anywhere after the change (`~`, `:nth-child()`).
const LATER: u8 = 2;
/// It is the one before the change (`:last-child`).
const PREV: u8 = 4;
/// It is anywhere before the change (`:nth-last-child()`).
const EARLIER: u8 = 8;
/// The change is in its children (`:empty`).
const INSIDE: u8 = 16;

/// Names that each element of a compound has.
#[derive(Default)]
struct Key {
    tag: Option<Atom>,
    id: Option<Box<str>>,
    class: Vec<ClassId>,
    attr: Vec<Atom>,
}

impl Key {
    fn new(simples: &[Simple]) -> Key {
        let mut k = Key::default();
        for s in simples {
            match s {
                Simple::Tag(t) => k.tag = Some(*t),
                Simple::Id(i) => k.id = Some(i.clone()),
                Simple::Class(c) => k.class.push(*c),
                Simple::Attr { name, .. } => k.attr.push(*name),
                _ => {}
            }
        }
        k
    }

    fn fits(&self, doc: &Document, el: NodeId) -> bool {
        let NodeData::Element { name, .. } = *doc.data(el) else { return false };
        self.tag.is_none_or(|t| t == name)
            && self.class.iter().all(|&c| doc.has_class_id(el, c))
            && self.id.as_deref().is_none_or(|i| doc.attr(el, Atom::ID) == Some(i))
            && self.attr.iter().all(|&a| doc.attr(el, a).is_some())
    }

    fn is_empty(&self) -> bool {
        self.tag.is_none() && self.id.is_none() && self.class.is_empty() && self.attr.is_empty()
    }
}

/// One compound that reads a place.
struct Reader {
    key: Key,
    /// The compound on its left: of the parent (`true`), or of any element above.
    left: Option<(bool, Key)>,
    /// Where the change is, seen from the element (`NEXT` and the others).
    side: u8,
    /// What to restyle from the element.
    at: Scope,
}

impl Reader {
    fn left_fits(&self, doc: &Document, el: NodeId) -> bool {
        let Some((parent, key)) = &self.left else { return true };
        let mut up = std::iter::successors(doc.parent(el), |&n| doc.parent(n));
        if *parent { up.next().is_some_and(|n| key.fits(doc, n)) } else { up.any(|n| key.fits(doc, n)) }
    }
}

/// The compounds of a rule set that read a place, by a class or the tag that they need.
#[derive(Default)]
pub(crate) struct Places {
    class: Names<ClassId, Vec<Reader>>,
    tag: Names<Atom, Vec<Reader>>,
    any: Vec<Reader>,
    /// The union of `side`.
    side: u8,
}

/// The sides that a compound reads for its own element.
fn side_of(simples: &[Simple]) -> u8 {
    simples.iter().fold(0, |f, s| {
        f | match s {
            Simple::FirstChild => NEXT,
            Simple::LastChild => PREV,
            Simple::OnlyChild => NEXT | PREV,
            Simple::Nth(n) if n.from_end => EARLIER,
            Simple::Nth(_) => LATER,
            Simple::Empty => INSIDE,
            Simple::Not(args) | Simple::Is(args) => args.iter().fold(0, |f, a| f | side_of(a)),
            Simple::Host(h) => h.args.iter().fold(0, |f, a| f | side_of(a)),
            _ => 0,
        }
    })
}

impl Places {
    pub fn add(&mut self, selector: &Selector) {
        let at = pseudo_args(selector, |list| self.compound(list, None, 0, Scope::Own));
        self.complex(&selector.compounds, at);
    }

    /// The compounds from the right to the left. `at`: what the first one reaches.
    fn complex(&mut self, compounds: &[Compound], mut at: Scope) {
        for (i, c) in compounds.iter().enumerate() {
            if i > 0 {
                at = at.max(match compounds[i - 1].combinator {
                    Combinator::Next | Combinator::Later => Scope::Siblings,
                    _ => Scope::Subtree,
                });
            }
            let left = compounds.get(i + 1).map(|l| (c.combinator, &l.simples[..]));
            let side = match left {
                Some((Combinator::Next, _)) => NEXT,
                Some((Combinator::Later, _)) => LATER,
                _ => 0,
            };
            self.compound(&c.simples, left, side, at);
        }
    }

    fn compound(&mut self, simples: &[Simple], left: Option<(Combinator, &[Simple])>, side: u8, at: Scope) {
        let side = side | side_of(simples);
        if side != 0 {
            let key = Key::new(simples);
            let left = left.and_then(|(way, l)| match way {
                Combinator::Child => Some((true, Key::new(l))),
                Combinator::Descendant => Some((false, Key::new(l))),
                _ => None,
            });
            let list = match (key.class.first(), key.tag) {
                (Some(&c), _) => self.class.entry(c).or_default(),
                (None, Some(t)) => self.tag.entry(t).or_default(),
                _ => &mut self.any,
            };
            list.push(Reader { key, left: left.filter(|l| !l.1.is_empty()), side, at });
            self.side |= side;
        }
        self.inner(simples, at);
    }

    /// The compounds in the arguments. Those of `:has()` are in `has_answers.rs`.
    fn inner(&mut self, simples: &[Simple], at: Scope) {
        for s in simples {
            match s {
                Simple::Not(args) | Simple::Is(args) => args.iter().for_each(|a| self.inner(a, at)),
                // `:host-context(.a)` also reads the elements above the host.
                Simple::Host(h) if h.context => h.args.iter().for_each(|a| self.compound(a, None, 0, at.max(Scope::Subtree))),
                Simple::Host(h) => h.args.iter().for_each(|a| self.inner(a, at)),
                Simple::Complex(c) => c.args.iter().for_each(|a| self.complex(a, at)),
                _ => {}
            }
        }
    }

    /// The roots of `RuleSet::restyle` for the elements that stay, for all the changes `marks` since the styles were made.
    pub fn roots(&self, doc: &Document, marks: &[Mark], out: &mut Vec<(NodeId, bool)>) {
        if self.side == 0 {
            return;
        }
        let element = |n: NodeId| matches!(doc.data(n), NodeData::Element { .. });
        // Only an element moves the place of others.
        let moved: HashSet<NodeId, BuildHasherDefault<Fnv>> = marks
            .iter()
            .filter_map(|m| match *m {
                Mark::Link { parent, node } | Mark::Unlink { parent, node, .. } if element(node) => Some(parent),
                _ => None,
            })
            .collect();
        // Where a change is, seen from each element near one.
        let mut near: Names<NodeId, u8> = HashMap::default();
        for m in marks {
            let (parent, prev, next) = match *m {
                Mark::Text { node } => (doc.parent(node), None, None),
                // Its neighbours of now. A node that is not here any more has an `Unlink` after this.
                Mark::Link { parent, node } if doc.parent(node) == Some(parent) && element(node) => (Some(parent), doc.prev_sibling(node), doc.next_sibling(node)),
                Mark::Link { parent, .. } => (Some(parent), None, None),
                // A neighbour that left later has an `Unlink` of its own, and that one names the next neighbour.
                Mark::Unlink { parent, prev, next, .. } if moved.contains(&parent) => {
                    let here = |n: &NodeId| doc.parent(*n) == Some(parent);
                    (Some(parent), prev.filter(here), next.filter(here))
                }
                Mark::Unlink { parent, .. } => (Some(parent), None, None),
                _ => continue,
            };
            if let Some(p) = parent.filter(|_| self.side & INSIDE != 0) {
                *near.entry(p).or_default() |= INSIDE;
            }
            self.spread(&mut near, next, NEXT, LATER, element, |n| doc.next_sibling(n));
            self.spread(&mut near, prev, PREV, EARLIER, element, |n| doc.prev_sibling(n));
        }
        let mut siblings: HashSet<NodeId, BuildHasherDefault<Fnv>> = HashSet::default();
        // The answer of `left_fits` is the same for all the children of a parent.
        let mut fits: HashMap<(*const Reader, Option<NodeId>), bool> = HashMap::new();
        let mut classes = Vec::new();
        for (&el, &side) in near.iter().filter(|n| element(*n.0)) {
            classes.clear();
            doc.with_classes(el, |list| classes.extend_from_slice(list));
            let tag = match *doc.data(el) {
                NodeData::Element { name, .. } => self.tag.get(&name),
                _ => None,
            };
            let mut at = Scope::None;
            for r in classes.iter().filter_map(|c| self.class.get(c)).chain(tag).chain([&self.any]).flatten() {
                if r.side & side != 0 && r.at > at && r.key.fits(doc, el) && *fits.entry((r, doc.parent(el))).or_insert_with(|| r.left_fits(doc, el)) {
                    at = r.at;
                }
            }
            match at {
                Scope::None => {}
                Scope::Own | Scope::Subtree => out.push((el, at == Scope::Subtree)),
                // Each sibling once, also when many elements reach it.
                Scope::Siblings => out.extend(std::iter::successors(Some(el), |&n| doc.next_sibling(n)).take_while(|&n| siblings.insert(n)).map(|n| (n, true))),
            }
        }
    }

    /// Note the elements from `from` on, along `step`: the first one is at `one`, and all are at `all`.
    fn spread(&self, near: &mut Names<NodeId, u8>, from: Option<NodeId>, one: u8, all: u8, element: impl Fn(NodeId) -> bool, step: impl Fn(NodeId) -> Option<NodeId>) {
        if self.side & (one | all) == 0 {
            return;
        }
        let mut way = std::iter::successors(from, |&n| step(n)).filter(|&n| element(n));
        let Some(first) = way.next() else { return };
        *near.entry(first).or_default() |= one;
        if self.side & all != 0 {
            for n in std::iter::once(first).chain(way) {
                let side = near.entry(n).or_default();
                if *side & all != 0 {
                    // The ones after it are noted too.
                    break;
                }
                *side |= all;
            }
        }
    }

    pub fn heap_bytes(&self) -> usize {
        use std::mem::size_of;
        let key = |k: &Key| k.id.as_ref().map_or(0, |i| i.len()) + k.class.capacity() * size_of::<ClassId>() + k.attr.capacity() * size_of::<Atom>();
        let list = |l: &Vec<Reader>| l.capacity() * size_of::<Reader>() + l.iter().map(|r| key(&r.key) + r.left.as_ref().map_or(0, |l| key(&l.1))).sum::<usize>();
        (self.class.capacity() + self.tag.capacity()) * 8 / 7 * (size_of::<(ClassId, Vec<Reader>)>() + 1) + self.class.values().chain(self.tag.values()).chain([&self.any]).map(list).sum::<usize>()
    }
}
