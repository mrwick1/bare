//! The event path across shadow trees (DOM Standard "dispatch", "get the parent", "retarget", `Event.composedPath`).
//!
//! A document with no shadow root never comes here: `dispatch_inner` keeps its plain path (the target, its ancestors and `window`) and no
//! per-entry data is made. With shadow roots, the path goes through the assigned slot of a slotted node, and from a shadow root to its host
//! when the event is composed (or when the root is not the root of the target). Each entry has its own phase and `relatedTarget`; an entry is
//! "at target" (`AT_TARGET`) when its shadow-adjusted target is itself (the target, and each host that the path reaches from inside its tree).
//! `target` and `relatedTarget` are set before each entry runs. They are cleared after the dispatch when the standard says so.
//!
//! `composedPath()` hides the nodes of closed trees, and of trees that the current target may not see (the algorithm of the standard, with the
//! "root of closed tree" and "slot in closed tree" flags of each entry).

use crate::browser::*;
use crate::eng::{Eng, Ops, Val};
use bare_html::dom::{Document, NodeData, NodeId};

/// What one path entry knows besides its invocation target (the same index in `EventState::path`).
#[derive(Clone, Copy)]
pub(crate) struct Ent<E: Eng> {
    /// The shadow-adjusted target is the entry itself: the phase is `AT_TARGET`.
    pub at: bool,
    pub related: Option<Target<E>>,
    pub root_closed: bool,
    pub slot_closed: bool,
}

/// The per-entry data of a dispatch that has shadow roots in its document.
pub(crate) struct ShadowPath<E: Eng> {
    pub ents: Vec<Ent<E>>,
    /// Clear `target` and `relatedTarget` after the dispatch.
    pub clear: bool,
    /// The entry whose listeners run now.
    pub cur: usize,
}

/// Is `a` the node `b` or one of its shadow-including ancestors?
fn sic_ancestor(doc: &Document, a: NodeId, b: Option<NodeId>) -> bool {
    doc.in_chain(a, b)
}

/// DOM "retarget" of `a` against `b` (`None`: `window`, which has no shadow-including ancestor).
pub(crate) fn retarget(doc: &Document, mut a: NodeId, b: Option<NodeId>) -> NodeId {
    if !doc.has_shadow_roots() {
        return a;
    }
    loop {
        let root = doc.tree_root(a);
        match doc.shadow_host(root) {
            Some(h) if !sic_ancestor(doc, root, b) => a = h,
            _ => return a,
        }
    }
}

/// DOM "get the parent" of the node `n` for an event: the assigned slot, the host of a shadow root (when the event is composed, or the
/// root is not the root of the first target `first`), or the parent. A top document gives `None` here: the caller adds `window`.
pub(crate) fn event_parent(doc: &Document, n: NodeId, composed: bool, first: NodeId) -> Option<NodeId> {
    if let Some(s) = doc.assigned_slot(n) {
        return Some(s);
    }
    if matches!(doc.data(n), NodeData::ShadowRoot) && doc.parent(n).is_none() {
        return if composed || doc.tree_root(first) != n { doc.shadow_host(n) } else { None };
    }
    doc.parent(n)
}

fn node_of<E: Eng>(t: Option<Target<E>>) -> Option<NodeId> {
    match t {
        Some(Target::Node(n)) => Some(n),
        _ => None,
    }
}

fn closed_root(doc: &Document, n: NodeId) -> bool {
    doc.shadow_host(n).is_some() && !doc.shadow_is_open(n)
}

impl<E: Eng> Dom<E> {
    /// The related target of event `ev` as a target, `None` when it has none.
    fn related_of(&self, ev: E::Obj) -> Option<Target<E>> {
        let st = self.st.borrow();
        let e = &st.events[&ev];
        if e.is_submit {
            return None;
        }
        match E::kind(*e.related.raw()) {
            Val::Object(o) => st.by_obj.get(&o).copied(),
            _ => None,
        }
    }

    /// Make the path of `ev` from the node `n` when the document has shadow roots. Gives the entries and the path; `None` when the standard
    /// says that nothing is dispatched (the related target is the target, retargeted).
    pub(crate) fn shadow_path(&self, it: &mut E::Vm, n: NodeId, ev: E::Obj, ty: &str) -> R<E, Option<(Vec<Target<E>>, Vec<Ent<E>>, bool)>> {
        let composed = self.st.borrow().events[&ev].composed;
        let rel = self.related_of(ev);
        let doc = self.doc.borrow();
        let rt = |p: Option<NodeId>| rel.map(|r| match r {
            Target::Node(a) => Target::Node(retarget(&doc, a, p)),
            o => o,
        });
        let first = rt(Some(n));
        if first == Some(Target::Node(n)) && rel != Some(Target::Node(n)) {
            return Ok(None);
        }
        let mut path = vec![Target::Node(n)];
        let mut ents = vec![Ent { at: true, related: first, root_closed: closed_root(&doc, n), slot_closed: false }];
        let mut slottable = doc.assigned_slot(n).is_some();
        let mut cur = n;
        // The next entry after the node `x`: its parent, or `window` after the top of the document (not for `load`).
        let next = |x: NodeId| match event_parent(&doc, x, composed, n) {
            Some(q) => Some(Target::Node(q)),
            None => (x == doc.root() && ty != "load").then_some(Target::Window),
        };
        let mut parent = next(n);
        while let Some(p) = parent {
            it.charge_o(1)?;
            if path.len() > self.lim.max_tree_depth + 2 {
                return Err(self.lim("dom-path"));
            }
            let pn = node_of(Some(p));
            let mut slot_closed = false;
            if slottable {
                slottable = false;
                slot_closed = pn.is_some_and(|x| closed_root(&doc, doc.tree_root(x)));
            }
            if let Some(x) = pn
                && doc.assigned_slot(x).is_some()
            {
                slottable = true;
            }
            let related = rt(pn);
            let at = if pn.is_none() || sic_ancestor(&doc, doc.tree_root(cur), pn) {
                false
            } else if related == Some(p) {
                break;
            } else {
                true
            };
            if at {
                cur = pn.expect("a node");
            }
            path.push(p);
            ents.push(Ent { at, related, root_closed: pn.is_some_and(|x| closed_root(&doc, x)), slot_closed });
            parent = pn.and_then(next);
        }
        // Clear `target` and `relatedTarget` when the last at-target entry is in a shadow tree, or its related target is.
        let in_shadow = |t: Option<Target<E>>| node_of(t).is_some_and(|x| doc.shadow_host(doc.tree_root(x)).is_some());
        let clear = ents.iter().rposition(|e| e.at).is_some_and(|i| in_shadow(Some(path[i])) || in_shadow(ents[i].related));
        Ok(Some((path, ents, clear)))
    }

    /// The entry `i` is about to run: `target` and `relatedTarget` are what the standard says for it.
    pub(crate) fn enter_entry(&self, it: &mut E::Vm, ev: E::Obj, i: usize) -> R<E, ()> {
        let (tgt, rel, had_related) = {
            let mut st = self.st.borrow_mut();
            let e = st.events.get_mut(&ev).expect("event is registered");
            let sp = e.shadow.as_mut().expect("a shadow path");
            sp.cur = i;
            let j = sp.ents[..=i].iter().rposition(|x| x.at).unwrap_or(0);
            (e.path[j], sp.ents[i].related, sp.ents[0].related.is_some())
        };
        let tv = self.target_value(it, tgt)?;
        let rv = match rel {
            Some(r) if had_related => self.target_value(it, r)?,
            _ => E::null(),
        };
        let mut st = self.st.borrow_mut();
        let e = st.events.get_mut(&ev).expect("event is registered");
        it.store_value(&mut e.target, tv);
        if had_related {
            it.store_value(&mut e.related, rv);
        }
        Ok(())
    }
}

/// The nodes that `composedPath()` gives for a path and the current entry `cur`.
pub(crate) fn composed_path_of<E: Eng>(path: &[Target<E>], ents: &[Ent<E>], cur: usize) -> Vec<Target<E>> {
    let mut out = vec![path[cur]];
    let mut level = 0i32;
    let mut i = path.len();
    while i > 0 {
        i -= 1;
        if ents[i].root_closed {
            level += 1;
        }
        if i == cur {
            break;
        }
        if ents[i].slot_closed {
            level -= 1;
        }
    }
    let (mut now, mut max) = (level, level);
    for i in (0..cur).rev() {
        if ents[i].root_closed {
            now += 1;
        }
        if now <= max {
            out.insert(0, path[i]);
        }
        if ents[i].slot_closed {
            now -= 1;
            max = max.min(now);
        }
    }
    let (mut now, mut max) = (level, level);
    for i in cur + 1..path.len() {
        if ents[i].slot_closed {
            now += 1;
        }
        if now <= max {
            out.push(path[i]);
        }
        if ents[i].root_closed {
            now -= 1;
            max = max.min(now);
        }
    }
    out
}
