//! `MutationObserver` and `MutationRecord` (DOM Standard, "Mutation observers"). Read by hand, then compared with headless Chrome on 52 cases
//! (`tools/fixtures/ui/mutation-cases.txt`, `tools/ui/chrome_topic.mjs`).
//!
//! How it works
//! - The native document reports each change to one watcher (`bare_html::dom::Document::set_watcher`): a node linked or unlinked, an attribute
//!   set or removed, the text of a node replaced. The watcher is set when the first `observe` call registers a node and is removed when the last
//!   registration goes. A page that never calls `observe` pays one `Option` check at a change and one `Cell` read at a host call. Nothing else.
//! - Registrations are in a table by node (`regs`), as in the standard ("registered observer list"). A change walks the inclusive ancestors of its
//!   target, so a change costs the depth of the node (and nothing when no registration exists). An observer gets one record for a change, also
//!   when it is registered on two ancestors (the old value is kept when any registration asks for it).
//! - A record is queued in the observer at the moment of the change. The delivery is one microtask for the realm ("queue a mutation observer
//!   microtask"). The microtask is queued after the host call that changed the node returns (`Dom::mo_after`, called by `Host::call`), because the
//!   watcher cannot reach the interpreter. A change made by the host itself (a loader, not script) is therefore delivered after the next host call.
//! - Delivery ("notify mutation observers"): the observers in the order of creation, each with its records, as `callback::<E>(records, observer)` with
//!   `this` the observer. A throw is reported (`Browser::take_reports`, type `mutationobserver`) and the next observer runs. A change in a callback
//!   queues the next delivery.
//! - Transient registered observers: when a node is removed, the observers with `subtree` on its ancestors also watch the removed node until their
//!   next delivery, as the standard says.
//! - Groups (`Dom::mo_group`): `textContent`, `innerHTML` (replace all), `replaceChild` and a many-node `append` or `prepend` make one record, not one
//!   for each link and unlink. Inside a group the records of one target merge, and a replace-all keeps only the changes of its own children.
//!
//! Deviations (recorded, none is silent)
//! - `MutationRecord` fields are own read-only data properties, not prototype getters (like `ResizeObserverEntry`): `Object.keys(record)` lists them.
//!   `addedNodes` and `removedNodes` are snapshot arrays with `item` (`wrap_coll`), not `NodeList`.
//! - An observer that has a registration or a queued record is a GC root until `disconnect` (the standard holds the observer weakly from the node).
//! - `replaceChild(new, old)` where `new` has another parent queues the removal record of that parent after the record of `old`, not before. Only a
//!   page that observes both parents can see it.
//! - A text change inside a node that the standard does not model as a change (`insertData`, `Range` edits) is not in the host yet.
//!
//! Bounds (`Limit(Host(name))`): `mutation-observers`, `mutation-registrations`, `mutation-records` (queued records of all observers).

use crate::eng::{Eng, Ops};
use crate::browser_sources::Roots;
use crate::browser::*;
use bare_html::dom::{Atom, Change, Document, NodeId, Watcher};
use crate::browser_scoped::*;
use bare_js_api::{Args, Engine, Error, HostFn, Local, Type};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const MAX_OBSERVERS: usize = 1 << 16;
const MAX_REGS: usize = 1 << 14;
const MAX_RECORDS: usize = 1 << 16;

struct Opts {
    child: bool,
    attrs: bool,
    chars: bool,
    subtree: bool,
    attr_old: bool,
    char_old: bool,
    filter: Option<Vec<Box<str>>>,
}

struct Reg<E: Eng> {
    obs: E::Obj,
    o: Rc<Opts>,
    /// `Some(node)`: a transient registration made because of the registration on `node`.
    source: Option<NodeId>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ty {
    Child,
    Attrs,
    Chars,
}

struct Rec {
    ty: Ty,
    target: NodeId,
    added: Vec<NodeId>,
    removed: Vec<NodeId>,
    prev: Option<NodeId>,
    next: Option<NodeId>,
    name: Option<(Box<str>, Option<&'static str>)>,
    old: Option<Box<str>>,
    group: u32,
}

struct Obs<E: Eng> {
    cb: E::Raw,
    recs: Vec<Rec>,
    /// The place in the order of creation.
    seq: u64,
    /// The node of each registration.
    nodes: Vec<NodeId>,
    /// The node of each transient registration.
    transient: Vec<NodeId>,
    /// It is in `St::pending`.
    pending: bool,
}

#[derive(Clone, Copy)]
struct Grp {
    id: u32,
    /// Replace all: only the changes of the children of this node count, and the siblings of the record are null.
    all: Option<NodeId>,
}

#[derive(Default)]
struct St<E: Eng> {
    observer: Option<<E as Eng>::Obj>,
    record: Option<<E as Eng>::Obj>,
    ctors: Option<(<E as Eng>::Obj, <E as Eng>::Obj)>,
    /// The document has our watcher (a registration exists).
    watching: bool,
    notify: Option<<E as Eng>::Obj>,
    obs: IdMap<<E as Eng>::Obj, Obs<E>>,
    next_seq: u64,
    /// The observers that the next delivery visits: they have a record or a transient registration.
    pending: Vec<<E as Eng>::Obj>,
    regs: HashMap<NodeId, Vec<Reg<E>>>,
    n_regs: usize,
    n_recs: usize,
    grp: Option<Grp>,
    next_grp: u32,
    /// A record was queued and no delivery microtask is queued.
    want: bool,
    queued: bool,
    overflow: bool,
}

#[derive(Default)]
pub(crate) struct Mo<E: Eng> {
    /// True from the first `observe`: `Host::call` then looks at `St::want` after each call.
    armed: Cell<bool>,
    st: OnceCell<Rc<RefCell<St<E>>>>,
}

impl<E: Eng> Mo<E> {
    #[inline]
    pub(crate) fn armed(&self) -> bool {
        self.armed.get()
    }
}

impl<E: Eng> St<E> {
    /// The observers that want a change of kind `ty` at `target` (and whether any registration of theirs asks for the old value).
    fn interested(&self, doc: &Document, target: NodeId, ty: Ty, attr: Option<Atom>) -> Vec<(E::Obj, bool)> {
        let mut out: Vec<(E::Obj, bool)> = Vec::new();
        let mut cur = Some(target);
        while let Some(n) = cur {
            for r in self.regs.get(&n).map_or(&[][..], |v| v) {
                let o = &*r.o;
                if (n != target && !o.subtree) || !(match ty { Ty::Child => o.child, Ty::Attrs => o.attrs, Ty::Chars => o.chars }) {
                    continue;
                }
                if let (Ty::Attrs, Some(a), Some(f)) = (ty, attr, &o.filter)
                    && (doc.attr_ns(a).is_some() || !f.iter().any(|x| &**x == doc.attr_local(a)))
                {
                    continue;
                }
                let old = match ty {
                    Ty::Attrs => o.attr_old,
                    Ty::Chars => o.char_old,
                    Ty::Child => false,
                };
                match out.iter_mut().find(|x| x.0 == r.obs) {
                    Some(x) => x.1 |= old,
                    None => out.push((r.obs, old)),
                }
            }
            cur = doc.parent(n);
        }
        out
    }

    /// The next delivery visits `o`.
    fn pend(&mut self, o: E::Obj) {
        self.want = true;
        if let Some(ob) = self.obs.get_mut(&o)
            && !std::mem::replace(&mut ob.pending, true)
        {
            self.pending.push(o);
        }
    }

    fn push(&mut self, o: E::Obj, mut rec: Rec) {
        if self.n_recs >= MAX_RECORDS {
            self.overflow = true;
            return;
        }
        let grp = self.grp;
        if let Some(g) = grp
            && rec.ty == Ty::Child
        {
            rec.group = g.id;
            if let Some(ob) = self.obs.get_mut(&o)
                && let Some(last) = ob.recs.iter_mut().rev().take_while(|r| r.group == g.id).find(|r| r.ty == Ty::Child && r.target == rec.target)
            {
                last.added.append(&mut rec.added);
                last.removed.append(&mut rec.removed);
                if g.all.is_none() {
                    last.next = rec.next;
                }
                return;
            }
            if g.all.is_some() {
                (rec.prev, rec.next) = (None, None);
            }
        }
        if let Some(ob) = self.obs.get_mut(&o) {
            ob.recs.push(rec);
            self.n_recs += 1;
            self.pend(o);
        }
    }

    fn child(&mut self, doc: &Document, parent: NodeId, node: NodeId, link: bool, prev: Option<NodeId>, next: Option<NodeId>) {
        if let Some(g) = self.grp
            && g.all.is_some_and(|r| r != parent)
        {
            return;
        }
        for (o, _) in self.interested(doc, parent, Ty::Child, None) {
            let (added, removed) = if link { (vec![node], vec![]) } else { (vec![], vec![node]) };
            self.push(o, Rec { ty: Ty::Child, target: parent, added, removed, prev, next, name: None, old: None, group: 0 });
        }
    }

    /// Transient registered observers (standard "remove", step 15): the observers with `subtree` on the ancestors of `parent` watch `node` too.
    fn make_transient(&mut self, doc: &Document, parent: NodeId, node: NodeId) {
        let mut add = Vec::new();
        let mut cur = Some(parent);
        while let Some(n) = cur {
            for r in self.regs.get(&n).map_or(&[][..], |v| v) {
                if r.o.subtree {
                    add.push(Reg { obs: r.obs, o: r.o.clone(), source: Some(r.source.unwrap_or(n)) });
                }
            }
            cur = doc.parent(n);
        }
        if add.is_empty() || self.n_regs + add.len() > MAX_REGS {
            return;
        }
        self.n_regs += add.len();
        for r in &add {
            if let Some(ob) = self.obs.get_mut(&r.obs) {
                ob.transient.push(node);
            }
            // As in Chrome, a transient registration queues a delivery too: it is the delivery that ends it.
            self.pend(r.obs);
        }
        self.regs.entry(node).or_default().extend(add);
    }

    fn on_change(&mut self, doc: &Document, ch: Change) {
        if self.regs.is_empty() {
            return;
        }
        match ch {
            Change::Link { parent, node, prev, next } => self.child(doc, parent, node, true, prev, next),
            Change::Unlink { parent, node, prev, next } => {
                self.child(doc, parent, node, false, prev, next);
                if self.grp.is_none_or(|g| g.all.is_none_or(|r| r == parent)) {
                    self.make_transient(doc, parent, node);
                }
            }
            Change::Attr { el, name, old, .. } => {
                for (o, want_old) in self.interested(doc, el, Ty::Attrs, Some(name)) {
                    let ns = doc.attr_ns(name).map(|n| n.uri());
                    let rec = Rec {
                        ty: Ty::Attrs,
                        target: el,
                        added: vec![],
                        removed: vec![],
                        prev: None,
                        next: None,
                        name: Some((doc.attr_local(name).into(), ns)),
                        old: old.filter(|_| want_old).map(|s| doc.text(s).into()),
                        group: 0,
                    };
                    self.push(o, rec);
                }
            }
            Change::Text { node, old } => {
                for (o, want_old) in self.interested(doc, node, Ty::Chars, None) {
                    let rec = Rec { ty: Ty::Chars, target: node, added: vec![], removed: vec![], prev: None, next: None, name: None, old: want_old.then(|| doc.text(old).into()), group: 0 };
                    self.push(o, rec);
                }
            }
        }
    }

    /// Remove the transient registrations of `o`: all, or those that came from its registration on `source`.
    fn drop_transient(&mut self, o: E::Obj, source: Option<NodeId>) {
        let Some(ob) = self.obs.get_mut(&o) else { return };
        let nodes = std::mem::take(&mut ob.transient);
        let mut kept = Vec::new();
        for n in nodes {
            self.drop_regs(o, n, |r| r.source.is_some() && (source.is_none() || r.source == source));
            if source.is_some() && self.regs.get(&n).is_some_and(|v| v.iter().any(|r| r.obs == o && r.source.is_some())) {
                kept.push(n);
            }
        }
        if let Some(ob) = self.obs.get_mut(&o) {
            ob.transient = kept;
        }
    }

    /// Remove the registrations of `o` on `node` that `gone` names.
    fn drop_regs(&mut self, o: E::Obj, node: NodeId, gone: impl Fn(&Reg<E>) -> bool) {
        let Some(v) = self.regs.get_mut(&node) else { return };
        let before = v.len();
        v.retain(|r| r.obs != o || !gone(r));
        self.n_regs -= before - v.len();
        if v.is_empty() {
            self.regs.remove(&node);
        }
    }
}

// ------------------------------------------------------------------------------------ interface

fn state<E: Eng>(d: &Dom<E>) -> &Rc<RefCell<St<E>>> {
    d.mo.st.get_or_init(Default::default)
}

fn observer_of<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, E::Obj> {
    match obj_id::<E>(s, this) {
        Some(o) if state(d).borrow().obs.contains_key(&o) => Ok(o),
        _ => Err(s.type_error("Illegal invocation")),
    }
}

fn illegal<'s, E: Eng>(_: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    Err(s.type_error("Failed to construct 'MutationRecord': Illegal constructor"))
}

fn construct<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let default = state(d).borrow().observer.expect("made");
    let default = d.obj_local(s, default);
    let proto = s.proto_from_new_target(default)?;
    let proto = obj_id::<E>(s, proto).expect("a prototype is an object");
    let Some(cb) = a.get(0) else {
        return Err(s.type_error("Failed to construct 'MutationObserver': 1 argument required, but only 0 present."));
    };
    if !s.is_callable(cb) {
        return Err(s.type_error("Failed to construct 'MutationObserver': parameter 1 is not of type 'Function'."));
    }
    let cb = s.engine().raw(cb);
    let st = state(d);
    if st.borrow().obs.len() >= MAX_OBSERVERS {
        return Err(d.lim_s(s, "mutation-observers"));
    }
    let o = d.obj_s(s, proto)?;
    let mut s2 = st.borrow_mut();
    let seq = s2.next_seq;
    s2.next_seq += 1;
    s2.obs.insert(o, Obs { cb, recs: Vec::new(), seq, nodes: Vec::new(), transient: Vec::new(), pending: false });
    drop(s2);
    d.own_obj(s.engine(), o, crate::browser::Owner::Mo(o));
    Ok(d.obj_local(s, o))
}

const NEED: &str = "Failed to execute 'observe' on 'MutationObserver': The options object must set at least one of 'attributes', 'characterData', or 'childList' to true.";

/// Member `name` of the options object `v`, `None` when there is no object or the member is `undefined`.
fn member<'s, E: Eng>(s: &mut Sc<'s, E>, v: Option<Local<'s>>, name: &str) -> Res<'s, Option<Local<'s>>> {
    let Some(v) = v.filter(|&v| is_object::<E>(s, v)) else { return Ok(None) };
    let x = s.get_str(v, name)?;
    Ok((s.type_of(x) != Type::Undefined).then_some(x))
}

fn parse_opts<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, v: Option<Local<'s>>) -> Res<'s, Opts> {
    // WebIDL dictionary members are read in alphabetical order.
    let filter = member::<E>(s, v, "attributeFilter")?;
    let attr_old = member::<E>(s, v, "attributeOldValue")?;
    let attrs = member::<E>(s, v, "attributes")?;
    let chars = member::<E>(s, v, "characterData")?;
    let char_old = member::<E>(s, v, "characterDataOldValue")?;
    let child = member::<E>(s, v, "childList")?;
    let subtree = member::<E>(s, v, "subtree")?;
    let b = |s: &Sc<'s, E>, x: Option<Local<'s>>| x.map(|x| s.to_boolean(x));
    let (attr_old, attrs, chars, char_old, child, subtree) = (b(s, attr_old), b(s, attrs), b(s, chars), b(s, char_old), b(s, child), b(s, subtree));
    let filter = match filter {
        None => None,
        Some(f) => {
            let len = s.get_str(f, "length")?;
            let n = s.to_number(len)?;
            let n = if n.is_finite() && n > 0.0 { n as usize } else { 0 };
            if n > 1 << 12 {
                return Err(d.lim_s(s, "mutation-filter"));
            }
            let mut names = Vec::with_capacity(n);
            let base = s.engine().stack_len();
            for i in 0..n {
                let x = s.get_str(f, &i.to_string())?;
                names.push(d.string_arg_s(s, x)?.into_boxed_str());
                s.engine().stack_truncate(base);
            }
            Some(names)
        }
    };
    let attrs = attrs.or((attr_old.is_some() || filter.is_some()).then_some(true));
    let chars = chars.or(char_old.is_some().then_some(true));
    let o = Opts { child: child.unwrap_or(false), attrs: attrs.unwrap_or(false), chars: chars.unwrap_or(false), subtree: subtree.unwrap_or(false), attr_old: attr_old.unwrap_or(false), char_old: char_old.unwrap_or(false), filter };
    let m = |what: &str| format!("Failed to execute 'observe' on 'MutationObserver': The options object may only set '{what}' when '{}' is true or not present.", if what.starts_with("attr") { "attributes" } else { "characterData" });
    if o.attr_old && !o.attrs {
        return Err(s.type_error(&m("attributeOldValue").replace("'attributeOldValue'", "'attributeOldValue' to true")));
    }
    if o.filter.is_some() && !o.attrs {
        return Err(s.type_error(&m("attributeFilter")));
    }
    if o.char_old && !o.chars {
        return Err(s.type_error(&m("characterDataOldValue").replace("'characterDataOldValue'", "'characterDataOldValue' to true")));
    }
    // Chrome checks the old-value and filter members before the "at least one" rule (the standard has them the other way round).
    if !(o.child || o.attrs || o.chars) {
        return Err(s.type_error(NEED));
    }
    Ok(o)
}

fn observe<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let o = observer_of(d, s, this)?;
    let Some(t) = a.get(0) else {
        return Err(s.type_error("Failed to execute 'observe' on 'MutationObserver': 1 argument required, but only 0 present."));
    };
    let Some(target) = d.node_of_s(s, t) else {
        return Err(s.type_error("Failed to execute 'observe' on 'MutationObserver': parameter 1 is not of type 'Node'."));
    };
    let opts = Rc::new(parse_opts(d, s, a.get(1))?);
    let st = state(d);
    let watch = {
        let mut m = st.borrow_mut();
        let m = &mut *m;
        if let Some(r) = m.regs.get_mut(&target).and_then(|v| v.iter_mut().find(|r| r.obs == o && r.source.is_none())) {
            // The standard replaces the options and drops the transient registrations that came from this one.
            r.o = opts;
            m.drop_transient(o, Some(target));
        } else {
            if m.n_regs >= MAX_REGS {
                return Err(d.lim_s(s, "mutation-registrations"));
            }
            m.regs.entry(target).or_default().push(Reg { obs: o, o: opts, source: None });
            m.n_regs += 1;
            m.obs.get_mut(&o).expect("checked").nodes.push(target);
        }
        !std::mem::replace(&mut m.watching, true)
    };
    d.mo.armed.set(true);
    d.ensure_notify(s)?;
    if watch {
        d.sync_watcher();
    }
    Ok(s.undefined())
}

fn disconnect<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = observer_of(d, s, this)?;
    let mut m = state(d).borrow_mut();
    m.drop_transient(o, None);
    let ob = m.obs.get_mut(&o).expect("checked");
    let (recs, nodes) = (std::mem::take(&mut ob.recs), std::mem::take(&mut ob.nodes));
    m.n_recs -= recs.len();
    for n in nodes {
        m.drop_regs(o, n, |_| true);
    }
    drop(m);
    d.mo_unwatch_if_idle();
    Ok(s.undefined())
}

fn take_records<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let o = observer_of(d, s, this)?;
    let recs = {
        let mut m = state(d).borrow_mut();
        let r = std::mem::take(&mut m.obs.get_mut(&o).expect("checked").recs);
        m.n_recs -= r.len();
        r
    };
    old_v::<E>(s, |it| d.record_array(it, recs))
}

impl<E: Eng> Dom<E> {
    fn ensure_notify<'s>(&self, s: &mut Sc<'s, E>) -> Res<'s, ()> {
        if state(self).borrow().notify.is_none() {
            let r = self.add_fn_s_raw(s, notify, "notify", 0, HostFn::Method);
            let f = lift::<E, _>(s, r)?;
            state(self).borrow_mut().notify = Some(f);
        }
        Ok(())
    }

    fn record_array(&self, it: &mut E::Vm, recs: Vec<Rec>) -> R<E, E::Raw> {
        let proto = state(self).borrow().record.expect("made");
        let mut items = Vec::with_capacity(recs.len());
        for r in recs {
            it.charge_o(1)?;
            let o = self.obj(it, proto)?;
            let ty = self.js_str(it, match r.ty { Ty::Child => "childList", Ty::Attrs => "attributes", Ty::Chars => "characterData" })?;
            let target = self.wrap(it, r.target)?;
            let added = crate::browser_gaps::wrap_coll(self, it, &r.added)?;
            let removed = crate::browser_gaps::wrap_coll(self, it, &r.removed)?;
            let (prev, next) = (self.wrap_opt(it, r.prev)?, self.wrap_opt(it, r.next)?);
            let (name, ns) = match &r.name {
                Some((n, ns)) => (self.js_str(it, n)?, match ns { Some(u) => self.js_str(it, u)?, None => E::null() }),
                None => (E::null(), E::null()),
            };
            let old = match &r.old {
                Some(s) => self.js_str(it, s)?,
                None => E::null(),
            };
            for (k, v) in [("type", ty), ("target", target), ("addedNodes", added), ("removedNodes", removed), ("previousSibling", prev), ("nextSibling", next), ("attributeName", name), ("attributeNamespace", ns), ("oldValue", old)] {
                let k = self.key(it, k)?;
                it.define_data(o, k, v, false, true, true)?;
            }
            items.push(E::obj_raw(o));
        }
        it.array_from(&items)
    }

    /// Run `f` as one group of changes (see the header). A page with no observer pays one `Cell` read. `all`: a replace-all of the children of that node.
    pub(crate) fn mo_group<T, X>(&self, all: Option<NodeId>, f: impl FnOnce() -> Result<T, X>) -> Result<T, X> {
        if !self.mo.armed.get() {
            return f();
        }
        let mut s = state(self).borrow_mut();
        s.next_grp = s.next_grp.wrapping_add(1).max(1);
        let id = s.next_grp;
        let prev = s.grp.replace(Grp { id, all });
        drop(s);
        let r = f();
        state(self).borrow_mut().grp = prev;
        r
    }

    /// No registration is left: the document needs no watcher.
    fn mo_unwatch_if_idle(&self) {
        let mut s = state(self).borrow_mut();
        if s.watching && s.n_regs == 0 {
            s.watching = false;
            drop(s);
            self.sync_watcher();
        }
    }

    /// Set the one watcher of the document for what needs it now: the mutation observers, the live ranges and the node iterators. The watcher
    /// goes when none is left, so a page that uses none pays one `Option` check at a change.
    pub(crate) fn sync_watcher(&self) {
        let mo = self.mo.st.get().filter(|s| s.borrow().watching).cloned();
        let rg = self.range.live();
        let ni = self.walk.live();
        let ce = self.ce.watching();
        let w: Option<Watcher> = (mo.is_some() || rg.is_some() || ni.is_some() || ce.is_some()).then(|| -> Watcher {
            Box::new(move |doc, ch| {
                if let Some(m) = &mo {
                    m.borrow_mut().on_change(doc, ch);
                }
                if let Some(r) = &rg {
                    r.borrow_mut().on_change(doc, ch);
                }
                if let Some(i) = &ni {
                    i.borrow_mut().on_change(doc, ch);
                }
                if let Some(c) = &ce {
                    c.borrow_mut().on_change(doc, ch);
                }
            })
        });
        self.doc.borrow_mut().set_watcher(w);
    }

    /// Called by `Host::call` after each host call once an observer exists: queue the delivery microtask when a record is waiting.
    pub(crate) fn mo_after(&self, it: &mut E::Vm) -> R<E, ()> {
        let mut s = state(self).borrow_mut();
        if s.overflow {
            return Err(self.lim("mutation-records"));
        }
        if s.want && !s.queued {
            s.want = false;
            s.queued = true;
            let f = s.notify.expect("made by observe");
            drop(s);
            it.queue_microtask_o(E::obj_raw(f))?;
        }
        Ok(())
    }

    pub(crate) fn mo_roots(&self, out: &mut Roots<'_, '_, E>) {
        let Some(st) = self.mo.st.get() else { return };
        let s = st.borrow();
        out.extend([s.observer, s.record, s.notify, s.ctors.map(|c| c.0), s.ctors.map(|c| c.1)].into_iter().flatten().map(E::obj_raw));
        out.extend(s.obs.iter().filter(|(_, o)| !o.nodes.is_empty() || !o.transient.is_empty() || !o.recs.is_empty()).map(|(&o, _)| E::obj_raw(o)));
    }

    pub(crate) fn mo_trace(&self, owner: E::Obj, t: &mut bare_js_api::Tracer<'_, E::Raw>) {
        let out = &mut Roots::<E>(t);
        if let Some(st) = self.mo.st.get()
            && let Some(o) = st.borrow().obs.get(&owner)
        {
            out.push(o.cb);
        }
    }

    /// The entries of the observer table (tests).
    #[cfg(test)]
    pub(crate) fn mo_entries(&self) -> usize {
        self.mo.st.get().map_or(0, |s| s.borrow().obs.len())
    }

    /// The observers `dead` were collected: drop their entries.
    pub(crate) fn mo_forget(&self, dead: &[E::Obj]) {
        if let Some(st) = self.mo.st.get() {
            let mut s = st.borrow_mut();
            let s = &mut *s;
            for o in dead {
                s.obs.remove(o);
            }
            let obs = &s.obs;
            s.pending.retain(|o| obs.contains_key(o));
        }
    }
}

/// "Notify mutation observers": the delivery microtask.
fn notify<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let order = {
        let mut m = state(d).borrow_mut();
        let m = &mut *m;
        m.queued = false;
        let mut order = std::mem::take(&mut m.pending);
        order.retain(|o| m.obs.get_mut(o).is_some_and(|ob| std::mem::take(&mut ob.pending)));
        order.sort_unstable_by_key(|o| m.obs[o].seq);
        order
    };
    for o in order {
        let (cb, recs) = {
            let mut m = state(d).borrow_mut();
            let Some(ob) = m.obs.get_mut(&o) else { continue };
            let cb = ob.cb;
            let recs = std::mem::take(&mut ob.recs);
            m.n_recs -= recs.len();
            m.drop_transient(o, None);
            if recs.is_empty() {
                continue;
            }
            (cb, recs)
        };
        // The locals of one observer are dropped before the next one.
        let base = s.engine().stack_len();
        let list = old_v::<E>(s, |it| d.record_array(it, recs))?;
        d.mo_unwatch_if_idle();
        let (cb, this) = (s.engine().raw_local(&cb), d.obj_local(s, o));
        match s.call(cb, this, &[list, this]) {
            Ok(_) => {}
            Err(Error::Throw(v)) => {
                let v = s.engine().raw(v);
                d.report(s.engine(), v, "mutationobserver", Target::Window);
            }
            Err(e) => return Err(e),
        }
        s.engine().stack_truncate(base);
    }
    Ok(s.undefined())
}

fn ensure<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, ()> {
    if state(d).borrow().observer.is_some() {
        return Ok(());
    }
    let op = it.object_prototype();
    let (observer, record) = (d.obj(it, op)?, d.obj(it, op)?);
    let (kc, kp) = (d.key(it, "constructor")?, d.key(it, "prototype")?);
    let (co, cr) = (d.add_fn_s_obj(it, construct, "MutationObserver", 1, HostFn::CtorNewTarget)?, d.add_fn_s_obj(it, illegal, "MutationRecord", 0, HostFn::Ctor)?);
    for (f, proto) in [(co, observer), (cr, record)] {
        it.define_data(f, kp, E::obj_raw(proto), false, false, false)?;
        it.define_data(proto, kc, E::obj_raw(f), true, false, true)?;
    }
    d.def_method_enum_s(it, observer, "observe", 1, observe, true)?;
    d.def_method_enum_s(it, observer, "disconnect", 0, disconnect, true)?;
    d.def_method_enum_s(it, observer, "takeRecords", 0, take_records, true)?;
    let mut s = state(d).borrow_mut();
    s.observer = Some(observer);
    s.record = Some(record);
    s.ctors = Some((co, cr));
    Ok(())
}

lazy_global!(lazy_observer, "MutationObserver", ensure, |d| state(d).borrow().ctors.expect("made").0);
lazy_global!(lazy_record, "MutationRecord", ensure, |d| state(d).borrow().ctors.expect("made").1);
use crate::browser_lazy::lazy_global;

pub(crate) fn install<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, ()> {
    table!(lazy = [
        Row::both(1, "MutationObserver", lazy_observer),
        Row::both(1, "MutationRecord", lazy_record),
    ]);
    let g = s.global();
    d.install_rows(s, &[g], &lazy::T::<E>::V)
}

// ------------------------------------------------------------------------------------------ arena reclaim (`browser_reclaim.rs`)

/// The nodes that registrations and queued records name.
pub(crate) fn held<E: Eng>(d: &Dom<E>, out: &mut Vec<NodeId>) {
    let Some(st) = d.mo.st.get() else { return };
    let s = st.borrow();
    for (&n, regs) in &s.regs {
        out.push(n);
        out.extend(regs.iter().filter_map(|r| r.source));
    }
    for r in s.obs.values().flat_map(|o| &o.recs) {
        out.push(r.target);
        out.extend(r.added.iter().chain(&r.removed).copied());
        out.extend(r.prev);
        out.extend(r.next);
    }
    out.extend(s.grp.and_then(|g| g.all));
}
