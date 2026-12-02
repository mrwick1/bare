//! `navigator.geolocation` (`shims/geolocation.js`, `docs/internal/design-emulation.md` section 8). The position and the permission
//! come from the emulation of the session (`Emulation::geolocation`, `geolocation_permission`); a page with none has no position and, with no
//! decision, no permission.
//!
//! - The getter is on `Navigator.prototype`. The first read runs the shim (`browser_shims::define`), as a read of `Geolocation` does.
//! - Order of the checks: the secure context and the permission (error code 1), then the position (code 2).
//! - Permission: the emulation first (any origin, not saved in a profile), then the decision of the origin in the session store
//!   (`WebStorage::permission`, set by `Browser::set_permission`). `permissions.query({name: "geolocation"})` uses the same lookup
//!   (`prompt` with no decision, though a read of the position gives code 1).
//! - A live change of the emulation calls each watcher again (`Dom::geo_changed`). A `PermissionStatus` gets no `change` event from it.
//! - Not here: a worker (`WorkerNavigator.geolocation`), `timeout` and `maximumAge`.

use crate::browser::*;
use crate::browser_scoped::*;
use crate::eng::{Eng, Ops};
use bare_js_api::{Args, Local};

/// The decision for the permission "geolocation" of this document: `Some(true)` granted, `Some(false)` denied, `None` no decision.
pub(crate) fn decision<E: Eng>(d: &Dom<E>) -> Option<bool> {
    if let Some(p) = d.emu.borrow().as_ref().and_then(|e| e.geo_permission()) {
        return Some(p);
    }
    let origin = crate::browser_basics::doc_origin(d);
    d.nav.s.borrow().store.permission(&origin, "geolocation").map(|p| p == crate::browser_navigation::Permission::Granted)
}

/// Is the permission "geolocation" granted to this document? With no decision it is not.
fn granted<E: Eng>(d: &Dom<E>) -> bool {
    decision(d) == Some(true)
}

/// `host()` of the shim: `[0, latitude, longitude, accuracy]`, or `[1]` (denied), `[2]` (granted, no position), `[3]` (not a secure context).
pub(crate) fn host<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let pos = d.emu.borrow().as_ref().and_then(|e| e.geolocation);
    let items = match pos {
        _ if !crate::browser_basics::secure(d) => vec![s.number(3.0)],
        _ if !granted(d) => vec![s.number(1.0)],
        None => vec![s.number(2.0)],
        Some(p) => vec![s.number(0.0), s.number(p.latitude), s.number(p.longitude), s.number(p.accuracy)],
    };
    s.new_array(&items)
}

/// The getter `navigator.geolocation`: the one object of the shim.
pub(crate) fn getter<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, Local<'s>> {
    let o = old_v::<E>(s, |it| shim(d, it))?;
    s.get_str(o, "g")
}

/// The object that the install function of the shim gave (`g` and `update`), once the shim ran.
fn shim<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, E::Raw> {
    if d.st.borrow().ui.geo.is_none() {
        crate::browser_shims::define(d, it, "Geolocation")?;
    }
    let st = d.st.borrow();
    let p = st.ui.geo.as_ref().expect("the shim ran");
    Ok(it.persistent_value(p))
}

impl<E: Eng> Dom<E> {
    /// The position or the permission changed: each watcher gets the new result. Nothing happens for a page that never read `navigator.geolocation`.
    pub(crate) fn geo_changed(&self, it: &mut E::Vm) -> R<E, ()> {
        if self.st.borrow().ui.geo.is_none() {
            return Ok(());
        }
        let o = shim(self, it)?;
        let key = self.key(it, "update")?;
        let f = it.get_value(o, key)?;
        it.call_o(f, o, &[])?;
        Ok(())
    }
}
