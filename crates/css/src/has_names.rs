//! What the arguments of `:has()` read (`HasNames`). A change of the tree that touches none of it cannot move the answer of a `:has()`, so
//! `RuleSet::has_roots` asks nothing again.
//!
//! A name that is missing here gives a stale style and no error. So what this file does not know counts as "reads everything", and a random
//! test (`has_names_tests.rs`) compares each partial restyle with a full cascade.

use crate::cascade::{changed_classes, form_reach, Scope};
use crate::form::Form;
use crate::matching::test_value;
use crate::selector::{AttrTest, Combinator, Compound, Has, Simple, User};
use bare_html::dom::{Atom, ClassId, Document, Fnv, Mark, NodeData, NodeId};
use std::collections::HashMap;
use std::hash::BuildHasherDefault;

/// For which elements near a linked or unlinked node a name counts (`HasNames`).
mod near {
    /// The elements of the node itself.
    pub const TREE: u8 = 1;
    /// The elements next to it: `+`, `:first-child`, `:last-child` and `:only-child`.
    pub const NEXT: u8 = 2;
    /// All its siblings: `:nth-child()`.
    pub const PLACE: u8 = 4;
    /// Its parent: `:empty`.
    pub const PARENT: u8 = 8;
}
use near::*;

/// The most siblings that one change looks at. With more, the change counts: a page that drops thousands of rows one by one would pay for the
/// rest of the list each time.
const MAX_SIBLINGS: usize = 512;

type Names<K, V = u8> = HashMap<K, V, BuildHasherDefault<Fnv>>;

/// The names that occur in the arguments of `:has()`, at any depth. A change of an attribute matters for every name. A linked or unlinked node
/// matters for the names that are the key of a compound: each element that matches the compound has that name. The value of a name tells
/// near which nodes it counts (`near`).
#[derive(Default)]
pub(crate) struct HasNames {
    class: Names<ClassId>,
    id: Names<Box<str>>,
    /// With the tests of the value: a change that gives each test the same answer does not matter.
    attr: Names<Atom, (u8, Vec<AttrTest>)>,
    tag: Names<Atom>,
    href: Option<u8>,
    /// A form pseudo-class: a linked form element can also change the state of others (a radio group, the options of a `select`).
    form: bool,
    /// `:focus-visible`: the ring can come or go alone (`Mark::Ui`).
    ring: bool,
    /// `:defined` and `:state()`.
    state: bool,
    /// The union of the values of all the names.
    near: u8,
    /// A compound with no key: each linked or unlinked element matters (and text, for `PARENT`).
    any: u8,
    /// Something that this table does not follow: each change matters.
    all: bool,
}

/// Can an argument read an element above or before the one that `:has()` tests? `:has(:is(.a .b))` finds a `.b` below it, and the `.a` can be
/// anywhere above that.
pub(crate) fn reads_above(h: &Has) -> bool {
    fn of(list: &[Simple]) -> bool {
        list.iter().any(|s| match s {
            Simple::Complex(_) => true,
            Simple::Not(args) | Simple::Is(args) => args.iter().any(|a| of(a)),
            _ => false,
        })
    }
    h.args.iter().flatten().any(|c| of(&c.simples))
}

/// Where a change of the tree can move the answer of a compound for an element that stays: the bits of `near`.
fn place(list: &[Simple]) -> u8 {
    list.iter().fold(0, |f, s| {
        f | match s {
            Simple::FirstChild | Simple::LastChild | Simple::OnlyChild => NEXT,
            Simple::Nth(_) => PLACE,
            Simple::Empty => PARENT,
            Simple::Not(args) | Simple::Is(args) => args.iter().fold(0, |f, a| f | place(a)),
            Simple::Complex(c) => c.args.iter().fold(0, |f, a| f | place(&a[0].simples) | after(a, 0)),
            _ => 0,
        }
    })
}

/// `NEXT` when compound `i` is right of a `+`.
fn after(compounds: &[Compound], i: usize) -> u8 {
    if i + 1 < compounds.len() && matches!(compounds[i].combinator, Combinator::Next) { NEXT } else { 0 }
}

impl HasNames {
    /// Does each change matter?
    pub fn reads_all(&self) -> bool {
        self.all
    }

    pub fn add(&mut self, h: &Has) {
        for a in &h.args {
            self.complex(a, true);
        }
    }

    /// One complex selector, from the right to the left. `first`: its first compound tests an element of its own. The first compound of an
    /// argument of `:is()` or `:not()` tests the element of the compound around it, which has the key.
    /// A new element counts for the first compound. A compound left of a space or `>` needs that not: when its element is new, so is the
    /// element below it. Left of `+`, the element on the right has the key. Left of `~` it needs one.
    fn complex(&mut self, compounds: &[Compound], first: bool) {
        for (i, c) in compounds.iter().enumerate() {
            self.names(&c.simples);
            if i == 0 && !first {
                continue;
            }
            let new = i == 0 || matches!(compounds[i - 1].combinator, Combinator::Later);
            let near = place(&c.simples) | after(compounds, i) | if new { TREE } else { 0 };
            if near != 0 {
                self.key(&c.simples, near);
            }
        }
    }

    fn names(&mut self, list: &[Simple]) {
        for s in list {
            match s {
                Simple::Class(c) => {
                    self.class.entry(*c).or_default();
                }
                Simple::Id(id) => {
                    self.id.entry(id.clone()).or_default();
                }
                Simple::Attr { name, test } => {
                    let tests = &mut self.attr.entry(*name).or_default().1;
                    if !tests.contains(test) {
                        tests.push(test.clone());
                    }
                }
                Simple::Link => {
                    self.href.get_or_insert_default();
                }
                Simple::Form(_) => self.form = true,
                Simple::User(User::FocusVisible) => self.ring = true,
                Simple::Not(args) | Simple::Is(args) => args.iter().for_each(|a| self.names(a)),
                Simple::Complex(c) => c.args.iter().for_each(|a| self.complex(a, false)),
                Simple::Has(_) | Simple::Host(_) | Simple::Container(_) => self.all = true,
                Simple::Defined | Simple::State(_) => self.state = true,
                // `place` reads those of the place. A tag, the root and the anchor do not change. A user state has roots of its own
                // (`RuleSet::has_roots`).
                Simple::FirstChild | Simple::LastChild | Simple::OnlyChild | Simple::Nth(_) | Simple::Empty => {}
                Simple::Tag(_) | Simple::Root | Simple::Scope(_) | Simple::User(_) | Simple::Never | Simple::Gen(_) => {}
            }
        }
    }

    /// Choose the key of a compound: one name that each element that matches it has.
    fn key(&mut self, list: &[Simple], near: u8) {
        // The anchor is not a new element here: a link of it restyles it.
        if list.iter().any(|s| matches!(s, Simple::Never | Simple::Scope(Some(_)))) {
            return;
        }
        self.near |= near;
        let rank = |s: &Simple| match s {
            Simple::Id(_) => 0,
            Simple::Class(_) => 1,
            Simple::Attr { .. } | Simple::Link => 2,
            // Only form elements match it, and `reads_element` asks for them.
            Simple::Form(f) if !matches!(f, Form::ReadOnly | Form::ReadWrite) => 3,
            Simple::Tag(_) => 4,
            Simple::Is(_) => 5,
            Simple::Complex(c) if !c.not => 5,
            _ => 6,
        };
        match list.iter().min_by_key(|s| rank(s)).filter(|s| rank(s) < 6) {
            Some(Simple::Id(id)) => *self.id.entry(id.clone()).or_default() |= near,
            Some(Simple::Class(c)) => *self.class.entry(*c).or_default() |= near,
            Some(Simple::Attr { name, .. }) => self.attr.entry(*name).or_default().0 |= near,
            Some(Simple::Link) => *self.href.get_or_insert_default() |= near,
            Some(Simple::Form(_)) => {}
            Some(Simple::Tag(t)) => *self.tag.entry(*t).or_default() |= near,
            Some(Simple::Is(args)) => args.iter().for_each(|a| self.key(a, near)),
            Some(Simple::Complex(c)) => c.args.iter().for_each(|a| self.key(&a[0].simples, near)),
            _ => self.any |= near,
        }
    }

    /// Can the change `mark` move the answer of a `:has()`?
    pub fn read(&self, doc: &Document, mark: Mark) -> bool {
        if self.all {
            return true;
        }
        match mark {
            Mark::Link { parent, node } => self.reads_link(doc, parent, node, true),
            Mark::Unlink { parent, node, .. } => self.reads_link(doc, parent, node, false),
            Mark::Text { node } => doc.parent(node).is_some_and(|p| self.reads_text(doc, p)),
            Mark::Ui { .. } => self.form || self.ring,
            Mark::State { .. } => self.state,
            // No selector in an argument reads a picture, the size of a container or a shadow tree.
            Mark::Shadow { .. } | Mark::Image { .. } | Mark::Animated { .. } | Mark::Pixels { .. } | Mark::Container { .. } => false,
            Mark::Attr { el, name, old } => {
                let (old, new) = (old.map(|s| doc.text(s)), doc.attr(el, name));
                if old == new {
                    return false;
                }
                let (was, is) = (old.unwrap_or(""), new.unwrap_or(""));
                self.attr.get(&name).is_some_and(|(_, tests)| tests.iter().any(|t| old.is_some_and(|v| test_value(t, v)) != new.is_some_and(|v| test_value(t, v))))
                    || name == Atom::CLASS && !self.class.is_empty() && changed_classes(was, is).filter_map(|c| doc.class_lookup(c)).any(|c| self.class.contains_key(&c))
                    || name == Atom::ID && (self.id.contains_key(was) || self.id.contains_key(is))
                    || self.href.is_some() && doc.atom_str(name) == "href"
                    || self.form && form_reach(doc, el, doc.atom_str(name)) != Some(Scope::None)
            }
        }
    }

    /// `:empty`, or `:placeholder-shown` of a `textarea`, whose text is its first value.
    fn reads_text(&self, doc: &Document, parent: NodeId) -> bool {
        self.near & PARENT != 0 && self.reads_element(doc, parent, PARENT) || self.form && doc.is_html(parent, "textarea")
    }

    /// `node` came into the children of `parent` (`linked`) or left them. Each change of the tree has its mark, also one in a tree that was
    /// unlinked before. So this reads the tree as it is now: what differs from the time of the change has a mark that counts for it.
    fn reads_link(&self, doc: &Document, parent: NodeId, node: NodeId, linked: bool) -> bool {
        if self.reads_text(doc, parent) {
            return true;
        }
        if !matches!(doc.data(node), NodeData::Element { .. } | NodeData::ShadowRoot | NodeData::Document) {
            return false;
        }
        let near = self.near & (NEXT | PLACE);
        if near != 0 {
            let element = |n: &NodeId| matches!(doc.data(*n), NodeData::Element { .. });
            // An unlinked node does not tell where it was, so each sibling can be the one that was next to it. It may be a child of `parent` again.
            if linked && doc.parent(node) == Some(parent) {
                let next = std::iter::successors(doc.next_sibling(node), |&n| doc.next_sibling(n)).find(element);
                let prev = std::iter::successors(doc.prev_sibling(node), |&n| doc.prev_sibling(n)).find(element);
                if prev.into_iter().chain(next).any(|n| self.reads_element(doc, n, NEXT)) {
                    return true;
                }
            }
            let near = if linked { near & PLACE } else { near };
            if near != 0 && doc.children(parent).filter(element).enumerate().any(|(i, n)| i == MAX_SIBLINGS || self.reads_element(doc, n, near)) {
                return true;
            }
        }
        let mut stack = vec![node];
        while let Some(n) = stack.pop() {
            if self.reads_element(doc, n, TREE) {
                return true;
            }
            stack.extend(doc.children(n));
        }
        false
    }

    /// Is a name of `el` a key for `near`?
    fn reads_element(&self, doc: &Document, el: NodeId, near: u8) -> bool {
        let NodeData::Element { name, attrs } = *doc.data(el) else { return false };
        const FORM: [&str; 10] = ["button", "fieldset", "form", "input", "legend", "optgroup", "option", "progress", "select", "textarea"];
        let hit = |v: Option<&u8>| v.is_some_and(|v| v & near != 0);
        self.any & near != 0
            || hit(self.tag.get(&name))
            || self.form && FORM.contains(&doc.atom_str(name))
            || doc.attrs(attrs).iter().any(|a| {
                self.attr.get(&a.name).is_some_and(|(v, tests)| v & near != 0 && tests.iter().any(|t| test_value(t, doc.text(a.value))))
                    || a.name == Atom::ID && hit(self.id.get(doc.text(a.value)))
                    || hit(self.href.as_ref()) && doc.atom_str(a.name) == "href"
            })
            || !self.class.is_empty() && doc.with_classes(el, |list| list.iter().any(|c| hit(self.class.get(c))))
    }

    pub fn heap_bytes(&self) -> usize {
        fn slots<K, V>(m: &Names<K, V>) -> usize {
            m.capacity() * 8 / 7 * (std::mem::size_of::<(K, V)>() + 1)
        }
        slots(&self.class) + slots(&self.id) + slots(&self.attr) + slots(&self.tag)
            + self.id.keys().map(|k| k.len()).sum::<usize>()
            + self.attr.values().map(|v| v.1.capacity() * std::mem::size_of::<AttrTest>()).sum::<usize>()
    }
}
