//! `{...src}` and `Object.assign(target, src)` between two plain objects. For two shapes that were seen before, the result shape and the places
//! of the values are known, so a copy is one shape change and one move for each value: no key is looked up or added.

use crate::interp_rt::{Key, R, Realm};
use crate::object::{F_ARGS, F_CALLABLE, F_HOST, F_LAZY, F_LAZYM, F_LAZYTAB, F_NOEXT, F_PROTO, F_SLOWIDX, K_NONE, Obj};
use crate::shapes::{A_ACC, A_C, A_E, A_W, ShapeId};

/// The plans that a realm keeps (a power of two). A plan has the place that its two shapes give.
const PLANS: usize = 64;

/// How the enumerable properties of an object of shape `src` go into an object of shape `dst`.
struct Plan {
    /// `Object.assign` writes with `Set`, which asks the prototypes of the target: such a plan holds for one `Shapes::proto_epoch`.
    protos: u64,
    /// The shape of the target after the copy.
    to: ShapeId,
    /// The slot in the source and the slot in the target.
    slots: Vec<(u32, u32)>,
}

#[derive(Default)]
struct Place {
    key: (u32, u32, bool),
    /// `None`: the two shapes met once. Most pairs meet once only, so the plan is made the second time.
    plan: Option<Plan>,
}

#[derive(Default)]
pub(crate) struct Plans {
    /// `Shapes::epoch`: when it changes, an ID can be of another shape.
    epoch: u32,
    places: Vec<Place>,
}

impl Realm {
    /// Copy the enumerable properties of `src` into `dst` when both are plain objects and no script can run. `assign`: with `Set`, as
    /// `Object.assign`, else with `CreateDataProperty`, as a spread. False: nothing changed, and the caller copies.
    pub(crate) fn copy_plain(&mut self, dst: Obj, src: Obj, assign: bool) -> R<bool> {
        const ODD: u32 = F_HOST | F_LAZYM | F_LAZYTAB | F_LAZY | F_ARGS | F_SLOWIDX | F_CALLABLE;
        let odd = |o: Obj, more: u32| !o.is_kind(K_NONE) || !o.is_object_layout() || o.has_flag(ODD | more);
        let (s, d) = (src.shape(&self.shapes), dst.shape(&self.shapes));
        if odd(src, 0) || odd(dst, F_NOEXT | F_PROTO) || !self.shapes.cacheable(s) || !self.shapes.cacheable(d) {
            return Ok(false);
        }
        if self.plans.epoch != self.shapes.epoch() || self.plans.places.is_empty() {
            self.plans.epoch = self.shapes.epoch();
            self.plans.places.clear();
            self.plans.places.resize_with(PLANS, Place::default);
        }
        let key = (s.raw(), d.raw(), assign);
        let at = (key.0 ^ key.1.wrapping_mul(31)) as usize % PLANS;
        let place = &mut self.plans.places[at];
        let seen = place.key == key;
        if seen
            && let Some(p) = &place.plan
            && (!assign || p.protos == self.shapes.proto_epoch())
        {
            return Ok(dst.take_slots(&mut self.heap, &mut self.shapes, p.to, src, &p.slots).is_some());
        }
        if !seen {
            *place = Place { key, plan: None };
        }
        if assign && !self.sets_plain(dst, src)? {
            return Ok(false);
        }
        let from: Vec<_> = self.shapes.tree_entries(s).iter().filter(|e| e.attrs() & A_E != 0).map(|e| (e.key(), e.attrs(), e.slot())).collect();
        if from.iter().any(|e| e.1 & A_ACC != 0) {
            return Ok(false);
        }
        for &(k, _, slot) in &from {
            self.define(dst, Key::Name(k), src.slot(&self.shapes, slot))?;
        }
        let to = dst.shape(&self.shapes);
        if seen && self.shapes.cacheable(to) && src.shape(&self.shapes) == s && self.shapes.epoch() == self.plans.epoch {
            let slots = from.iter().map(|&(k, _, slot)| (slot, self.shapes.find(to, k).expect("a copied key").slot())).collect();
            self.plans.places[at].plan = Some(Plan { protos: self.shapes.proto_epoch(), to, slots });
        }
        Ok(true)
    }

    /// Would `dst[k] = v` for each enumerable key of `src` only write or add a plain property of `dst`? The flag on `Object.prototype` makes
    /// each change of it a new `proto_epoch`.
    fn sets_plain(&mut self, dst: Obj, src: Obj) -> R<bool> {
        let top = self.object_proto;
        let proto = dst.proto(&self.shapes);
        if proto.is_some_and(|p| p != top.cell()) || top.proto(&self.shapes).is_some() || top.has_flag(F_HOST | F_LAZYM) {
            return Ok(false);
        }
        top.set_flag(F_PROTO);
        let keys: Vec<_> = self.shapes.tree_entries(src.shape(&self.shapes)).iter().filter(|e| e.attrs() & A_E != 0).map(|e| e.key()).collect();
        for k in keys {
            // `Set` keeps the attributes of a property that the target has, and `define` gives it all three.
            let plain = if let Some(e) = self.shapes.find(dst.shape(&self.shapes), k) {
                e.attrs() == A_W | A_E | A_C
            } else if proto.is_some() && self.lookup_g(top, k).is_some() {
                self.shapes.find(top.shape(&self.shapes), k).is_some_and(|e| e.attrs() & (A_ACC | A_W) == A_W)
            } else {
                true
            };
            if !plain {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
