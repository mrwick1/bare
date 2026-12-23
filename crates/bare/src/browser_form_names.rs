//! Named access on a form: `form.captcha` (HTML Standard "The form element", supported property names). Cause (OFS-134): a sign-up
//! script read `form.captcha.disabled` while it set up the form, and the `TypeError` left the form without its options.
//!
//! - Each `<form>` wrapper (HTML namespace) gets one host named object between it and `HTMLFormElement.prototype`, as `document` has
//!   (`browser_frames.rs`). The object is open (`Heap::new_named_open`): a property of the chain wins over a name, so `form.submit`
//!   stays the method, and the heap finds it without asking the host. This differs from the standard (`[LegacyOverrideBuiltIns]`).
//! - A name is the `id` or the `name` of a control of `form.elements` (`Dom::form_elements`: listed elements whose form owner is the
//!   form, not `input type=image`), in tree order. The empty name is no name.
//! - Deviations: several controls with one name give the first one, not a `RadioNodeList`. `img` elements and the past names map are not
//!   built. `form.elements` has no named access (`form.elements.captcha` stays `undefined`).
//! - Cost: a name that no element ever had (`Document::may_have_name`) is a miss with no walk. Else the controls of the form are found
//!   again after each change of the document (`Document::revision`); the walk charges its steps (`fill`). One list is kept, for the last
//!   form asked.
//! - The object holds the form wrapper (it traces it) and the wrapper holds the object (its prototype). The entry ends with the object
//!   (`prune`).

use crate::browser::*;
use crate::eng::{Eng, Ops};
use bare_html::dom::{Atom, NodeId};
use bare_js_api::{Named, Pending};
use std::cell::RefCell;
use std::collections::HashMap;

/// The fill index of this module (`Pending::Fill`).
const FILL: u32 = u32::MAX;

pub(crate) struct FormNames<E: Eng> {
    s: RefCell<State<E>>,
}

impl<E: Eng> Default for FormNames<E> {
    fn default() -> Self {
        FormNames { s: RefCell::new(State { forms: HashMap::new(), list: None, want: None }) }
    }
}

struct State<E: Eng> {
    /// The named object of each form.
    forms: HashMap<E::Obj, NodeId>,
    /// The controls of the last form asked: its named object, the document revision, the controls.
    list: Option<(E::Obj, u64, Vec<NodeId>)>,
    /// A control whose wrapper `fill` must make.
    want: Option<NodeId>,
}

impl<E: Eng> FormNames<E> {
    /// How many form objects there are.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.s.borrow().forms.len()
    }
}

/// Put the named object of the form `n` between its new wrapper `o` and the prototype `proto`.
pub(crate) fn attach<E: Eng>(d: &Dom<E>, it: &mut E::Vm, n: NodeId, o: E::Obj, proto: E::Obj) -> R<E, ()> {
    let named = d.new_source(it, crate::browser_sources::Source::FormNames, Some(proto))?;
    it.h_set_proto(o, Some(named))?;
    d.form_names.s.borrow_mut().forms.insert(named, n);
    Ok(())
}

fn same(s: &str, key: &[u16]) -> bool {
    s.encode_utf16().eq(key.iter().copied())
}

/// The control named `key` of the form of `owner`. `Ok(None)`: no such name. `Pending::Fill` when the list is stale or the wrapper is
/// not made yet.
fn find<E: Eng>(d: &Dom<E>, owner: E::Obj, key: &[u16]) -> Result<Option<NodeId>, Pending> {
    let s = d.form_names.s.try_borrow().map_err(|_| Pending::Busy)?;
    if key.is_empty() || !s.forms.contains_key(&owner) {
        return Ok(None);
    }
    let doc = d.doc.try_borrow().map_err(|_| Pending::Busy)?;
    if !doc.may_have_name(char::decode_utf16(key.iter().copied()).map(|c| c.unwrap_or('\u{FFFD}'))) {
        return Ok(None);
    }
    let Some((_, _, list)) = s.list.as_ref().filter(|(o, rev, _)| *o == owner && *rev == doc.revision()) else { return Err(Pending::Fill(FILL)) };
    let hit = list.iter().copied().find(|&c| [Atom::ID, Atom::NAME].iter().any(|&a| doc.attr(c, a).is_some_and(|v| same(v, key))));
    drop(doc);
    if let Some(c) = hit
        && d.st.try_borrow().map_err(|_| Pending::Busy)?.wrapper(c).is_none()
    {
        drop(s);
        d.form_names.s.borrow_mut().want = Some(c);
        return Err(Pending::Fill(FILL));
    }
    Ok(hit)
}

pub(crate) fn has<E: Eng>(d: &Dom<E>, owner: E::Obj, key: &[u16]) -> Result<bool, Pending> {
    find(d, owner, key).map(|c| c.is_some())
}

pub(crate) fn get<E: Eng>(d: &Dom<E>, owner: E::Obj, key: &[u16]) -> Result<Option<Named<E::Raw>>, Pending> {
    let Some(c) = find(d, owner, key)? else { return Ok(None) };
    Ok(d.st.try_borrow().map_err(|_| Pending::Busy)?.wrapper(c).map(|w| Named::Value(E::obj_raw(w))))
}

/// The names in tree order: the `id`, then the `name` of each control, each name once.
pub(crate) fn keys<E: Eng>(d: &Dom<E>, owner: E::Obj) -> Result<Vec<Vec<u16>>, Pending> {
    let s = d.form_names.s.try_borrow().map_err(|_| Pending::Busy)?;
    if !s.forms.contains_key(&owner) {
        return Ok(Vec::new());
    }
    let doc = d.doc.try_borrow().map_err(|_| Pending::Busy)?;
    let Some((_, _, list)) = s.list.as_ref().filter(|(o, rev, _)| *o == owner && *rev == doc.revision()) else { return Err(Pending::Fill(FILL)) };
    let mut out: Vec<Vec<u16>> = Vec::new();
    for &c in list {
        for a in [Atom::ID, Atom::NAME] {
            if let Some(v) = doc.attr(c, a).filter(|v| !v.is_empty()) {
                let v: Vec<u16> = v.encode_utf16().collect();
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
    }
    Ok(out)
}

pub(crate) fn len<E: Eng>(d: &Dom<E>, owner: E::Obj) -> Result<usize, Pending> {
    keys(d, owner).map(|k| k.len())
}

/// `Host::fill`: find the controls of the form again (charged), or make the wrapper that `find` asked for.
pub(crate) fn fill<E: Eng>(d: &Dom<E>, it: &mut E::Vm, owner: E::Obj) -> R<E, bool> {
    let Some(&form) = d.form_names.s.borrow().forms.get(&owner) else { return Ok(false) };
    if let Some(c) = d.form_names.s.borrow_mut().want.take() {
        d.wrap(it, c)?;
        return Ok(true);
    }
    let list = d.form_elements(it, form)?;
    let rev = d.doc.borrow().revision();
    d.form_names.s.borrow_mut().list = Some((owner, rev, list));
    Ok(true)
}

/// The reference of the named object `o`: the wrapper of its form.
pub(crate) fn trace<E: Eng>(d: &Dom<E>, o: E::Obj, t: &mut bare_js_api::Tracer<'_, E::Raw>) {
    if let Some(&n) = d.form_names.s.borrow().forms.get(&o)
        && let Some(w) = d.st.borrow().by_node.get(&n)
    {
        t.visit(w);
    }
}

/// Drop the entry of the named object `o`, which the collector freed.
pub(crate) fn prune<E: Eng>(d: &Dom<E>, o: E::Obj) {
    let mut s = d.form_names.s.borrow_mut();
    s.forms.remove(&o);
    if s.list.as_ref().is_some_and(|(l, _, _)| *l == o) {
        s.list = None;
    }
}
