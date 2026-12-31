//! The answers that `:has()` gave while a cascade ran (`Answers`). The styles of a page keep them (`StyleKeep`). After a change, `RuleSet::has_roots`
//! asks again only for the anchors that the change can reach, and restyles only what reads an answer that moved.
//!
//! In one cascade each question is asked once: `body:has(.x) p` tests `body` for each `p` of the page, and each test can read the whole page.
//!
//! Every answer that a style depends on must be here, else a change leaves a stale style and no error. So the matcher itself writes them down
//! (`answer`), and a table that is full says so (`complete`): the host then runs the whole cascade.

use crate::cascade::Scope;
use crate::has_names::{HasNames, reads_above};
use crate::selector::{Has, USES_DISABLED, USES_FORM, flags_of};
use bare_html::dom::{Document, Fnv, Mark, NodeId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::rc::Rc;

/// The most answers that the styles keep. An answer takes about 10 bytes.
const MAX_ANSWERS: usize = 1 << 18;

/// The answers of one `:has()`, by the element that it tested (the anchor).
type OfOne = HashMap<NodeId, bool, BuildHasherDefault<Fnv>>;

/// The answers of each `:has()` of a rule set, by its address (the rule set holds it).
#[derive(Default, Clone)]
pub(crate) struct Answers {
    of: HashMap<usize, OfOne, BuildHasherDefault<Fnv>>,
    count: usize,
}

thread_local! {
    /// The answers of the cascade that runs now. `None`: no cascade runs, and a match (`querySelector`) keeps nothing.
    static OPEN: RefCell<Option<Answers>> = const { RefCell::new(None) };
}

/// A cascade runs: the matcher reads and keeps answers until this is dropped.
pub(crate) struct Open(());

impl Open {
    pub fn new(known: Answers) -> Open {
        OPEN.set(Some(known));
        Open(())
    }

    pub fn close(self) -> Answers {
        OPEN.take().unwrap_or_default()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        OPEN.set(None);
    }
}

/// The answer of `h` for `el`: the one that this cascade has, else the one of `find`.
pub(crate) fn answer(h: &Has, el: NodeId, find: impl FnOnce() -> bool) -> bool {
    let key = std::ptr::from_ref(h) as usize;
    if let Some(known) = OPEN.with_borrow(|o| o.as_ref()?.of.get(&key)?.get(&el).copied()) {
        return known;
    }
    let found = find();
    OPEN.with_borrow_mut(|o| {
        if let Some(a) = o.as_mut().filter(|a| a.count <= MAX_ANSWERS) {
            a.of.entry(key).or_default().insert(el, found);
            a.count += 1;
        }
    });
    found
}

/// One `:has()` of the rules.
pub(crate) struct OneHas {
    has: Rc<Has>,
    /// Where its compound stands in the selector: what to restyle when the answer for an anchor moves.
    at: Scope,
    names: HasNames,
    /// The user states that it reads (`selector::USES_*`).
    user: u8,
    /// A change can move the answer of an anchor that is not above it: the anchor has the change after it (`+`, `~`), an argument reads above the
    /// anchor, or a form element far away changes its state (a `fieldset`, the radio group).
    wide: bool,
}

impl OneHas {
    pub fn new(has: &Rc<Has>, at: Scope) -> OneHas {
        let user = has.args.iter().flatten().fold(0, |f, c| f | flags_of(&c.simples));
        let mut names = HasNames::default();
        names.add(has);
        OneHas { at, user, wide: has.sibling || reads_above(has) || user & (USES_FORM | USES_DISABLED) != 0 || names.reads_all(), names, has: has.clone() }
    }

    pub fn heap_bytes(&self) -> usize {
        self.names.heap_bytes()
    }
}

impl Answers {
    /// For styles whose matches kept no answer: they never count as complete.
    pub fn lost() -> Answers {
        Answers { of: HashMap::default(), count: usize::MAX }
    }

    /// Are all the answers of the cascade here?
    pub fn complete(&self) -> bool {
        self.count <= MAX_ANSWERS
    }

    /// `node` came to a new place: an anchor in it can have other siblings, or others above it. Its answers that read them go. The restyle of
    /// `node` asks again.
    pub fn moved(&mut self, doc: &Document, all: &[OneHas], node: NodeId) {
        for h in all.iter().filter(|h| h.wide) {
            let Some(known) = self.of.get_mut(&(Rc::as_ptr(&h.has) as usize)).filter(|k| !k.is_empty()) else { continue };
            let mut stack = vec![node];
            while let Some(n) = stack.pop() {
                self.count -= usize::from(known.remove(&n).is_some());
                stack.extend(doc.children(n));
            }
        }
    }

    /// Ask each `:has()` of `all` again where the changes `marks`, or a move of the user states `moved` on the elements of `user`, can move its
    /// answer. Gives each element with another answer, and what reads it from there.
    pub fn update(&mut self, doc: &Document, all: &[OneHas], marks: &[Mark], moved: u8, user: impl Iterator<Item = NodeId>, mut out: impl FnMut(Scope, NodeId)) {
        // The elements above the changes, as the tree is now. An element that was above a change and is not any more lost it by an unlink, and that
        // mark names the parent that it left: the elements above that parent are here too.
        let mut above: HashSet<NodeId, BuildHasherDefault<Fnv>> = HashSet::default();
        let places = marks.iter().filter_map(|m| match *m {
            Mark::Link { parent, .. } | Mark::Unlink { parent, .. } => Some(parent),
            Mark::Text { node: el } | Mark::Attr { el, .. } | Mark::Ui { el } | Mark::State { el } => Some(el),
            Mark::Shadow { .. } | Mark::Image { .. } | Mark::Animated { .. } | Mark::Pixels { .. } | Mark::Container { .. } => None,
        });
        for from in places.chain(user) {
            let mut up = Some(from);
            while let Some(n) = up.filter(|n| above.insert(*n)) {
                up = doc.parent(n);
            }
        }
        for h in all {
            let Some(known) = self.of.get_mut(&(Rc::as_ptr(&h.has) as usize)) else { continue };
            let ask: Vec<NodeId> = if h.wide {
                known.keys().copied().collect()
            } else if above.len() < known.len() {
                above.iter().copied().filter(|n| known.contains_key(n)).collect()
            } else {
                known.keys().copied().filter(|n| above.contains(n)).collect()
            };
            if ask.is_empty() || h.user & moved == 0 && !marks.iter().any(|&m| h.names.read(doc, m)) {
                continue;
            }
            for el in ask {
                let now = crate::matching::has_now(doc, el, &h.has);
                if known.insert(el, now) != Some(now) {
                    out(h.at, el);
                }
            }
        }
    }
}
