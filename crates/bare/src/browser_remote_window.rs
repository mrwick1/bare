//! `RemoteWindow`: the window of another page, as a page sees it across the origin line (HTML "cross-origin window").
//!
//! A page has no object of its child page, and the child has none of its parent (`browser_child.rs`: one `Browser`, one heap each). So
//! `iframe.contentWindow` of a child page frame, and `window.parent` and `window.top` in a child page, are a `Proxy` in the heap of the page
//! that reads them. The proxy has a null-prototype target that holds the cross-origin window API only:
//! `window`, `self`, `frames`, `length`, `top`, `parent`, `opener`, `closed`, `postMessage`, `blur`, `focus`, `close`, `location`.
//! Any other read, write, `in`, define or delete throws `SecurityError` (a `DOMException`). One window object is made for each child
//! and each side; it stays the same object while the frame lives.
//!
//! - The five traps (`get`, `set`, `has`, `defineProperty`, `deleteProperty`) are host functions that are shared by all the windows of
//!   a realm. A trap finds its window by the target (`Kids::win_of`).
//! - `postMessage` puts the message in the outbox of the page (`Kids::send`). The driver moves it to the other page, which checks the
//!   target origin and queues a `message` event (`browser_child.rs`, "Messages"). A `MessagePort` in the transfer list crosses as an end
//!   of the port hub (`Dom::export_ports`, `browser_child.rs` "Ports"). `blur`, `focus` and `close` do nothing yet.
//! - GC: each window entry of `Kids::wins` holds persistent handles of its objects (target, proxy, `location` object), and `Kids` holds the
//!   shared functions of `Common` the same way. `Kids::sync` drops the entries of a child that left, and so frees their handles. There is no
//!   hook root for windows.
//! - `length` is 0: the child frames of a child are not counted yet.
//! - `location`: a write to `iframe.contentWindow.location` navigates the child. A read gives an object with `replace(url)` and a `href`
//!   setter (the getter throws `SecurityError`). In a child, `parent.location = url` does nothing yet: the parent is not reachable
//!   from the heap of the child except by a message (3b).
//! - `top` and `parent` of a window of a child, read in the parent: the global of the parent, and its own `top`. In a child page the
//!   parent window and the top window are one object when the child is a frame of the top page. In a deeper child, the `parent` of
//!   the parent window is taken as the top window (the exact grandparent needs 3b).
//! - Sibling frames: in a child page, a read of a name on the parent window that is not of the API above gives the window of the other
//!   child page of the parent whose iframe has that `name` (HTML "document-tree child navigable target name property set"; a captcha
//!   widget finds its anchor frame this way). The driver gives each child the frames of its parent before its turn
//!   (`Kids::set_siblings`). A message to a sibling goes to the parent, which moves it to the sibling (`Browser::route_up`). Its
//!   `source` is the window of the sender in the heap of the sibling.
use crate::eng::{Eng, Ops, Val};
use crate::browser::*;
use crate::browser_scoped::*;
use crate::browser_child::{FrameId, Out};
use bare_js_api::{Args, HostFn, Local};

/// Which page a window stands for, seen from the page that holds it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    /// The child page `FrameId` of the page that holds the window.
    Child(FrameId),
    /// The page that embeds the page that holds the window.
    Parent,
    /// The top page.
    Top,
    /// The document that opened this popup.
    Opener,
    /// Another child page `FrameId` of the parent of the page that holds the window.
    Sibling(FrameId),
}

/// What a trap knows about its target.
#[derive(Clone, Copy)]
pub(crate) struct Win<E: Eng> {
    pub side: Side,
    pub proxy: E::Obj,
    /// The target is the `location` object of the window, not the window.
    pub location: bool,
}

/// The host functions that all windows of one realm share.
#[derive(Clone, Copy)]
pub(crate) struct Common<E: Eng> {
    pub handler: E::Obj,
    /// `Proxy.revocable`: only the engine's own proxy creation prepares it to find the traps (`Heap::new_proxy` alone does not).
    /// A host call cannot `new Proxy`, because the host check of a constructor refuses it.
    pub ctor: E::Obj,
    pub no_op: [E::Obj; 4],
    pub closed: E::Obj,
    pub replace: E::Obj,
    pub href_get: E::Obj,
    pub href_set: E::Obj,
}

const API: [&str; 13] = ["window", "self", "frames", "length", "top", "parent", "opener", "closed", "postMessage", "blur", "focus", "close", "location"];

fn text<E: Eng>(s: &Sc<'_, E>, v: Local<'_>) -> Option<String> {
    s.as_str(v).map(|t| t.to_string_lossy())
}

fn blocked<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, verb: &str, key: &str) -> bare_js_api::Error<'s> {
    let origin = d.cur_rec().map_or_else(|_| "null".to_string(), |r| r.origin());
    d.dom_err_s(s, "SecurityError", &format!("Failed to {verb} a named property '{key}' {} 'Window': Blocked a frame with origin \"{origin}\" from accessing a cross-origin frame.", if verb == "read" { "from" } else { "on" }))
}

fn key_text<E: Eng>(s: &Sc<'_, E>, v: Local<'_>) -> String {
    text::<E>(s, v).unwrap_or_default()
}

fn readable<E: Eng>(d: &Dom<E>, s: &mut Sc<'_, E>, target: Local<'_>, name: &str) -> bool {
    API.contains(&name)
        && (matches!(name, "postMessage" | "closed") || !d.popup.attached()
            || !obj_id::<E>(s, target).and_then(|t| d.kids.win_of(t)).is_some_and(|w| w.side == Side::Opener))
}

fn trap_get<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (target, k) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    // A symbol key (`Symbol.toPrimitive`, `Symbol.toStringTag`) and `then` read as `undefined`, as in a browser.
    let Some(name) = text::<E>(s, k) else { return Ok(s.undefined()) };
    if name == "then" {
        return Ok(s.undefined());
    }
    if !readable(d, s, target, &name) {
        return match sibling(d, s, target, &name) {
            Some(id) => old_v::<E>(s, |it| d.sibling_window(it, id)),
            None => Err(blocked(d, s, "read", &name)),
        };
    }
    s.get(target, k)
}

/// The sibling frame named `name`, when `target` is the parent window.
fn sibling<E: Eng>(d: &Dom<E>, s: &mut Sc<'_, E>, target: Local<'_>, name: &str) -> Option<FrameId> {
    obj_id::<E>(s, target).and_then(|t| d.kids.win_of(t)).filter(|w| w.side == Side::Parent && !w.location).and_then(|_| d.kids.sibling_named(name))
}

fn trap_set<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (target, k, v) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1), arg_s::<E>(s, a, 2));
    let name = key_text::<E>(s, k);
    let win = obj_id::<E>(s, target).and_then(|t| d.kids.win_of(t));
    match (name.as_str(), win) {
        ("location", Some(w)) if !w.location && w.side != Side::Opener => {
            let url = d.string_arg_s(s, v)?;
            if let Side::Child(id) = w.side {
                d.kids.navigate(d, id, &url);
            }
            Ok(s.boolean(true))
        }
        _ => Err(blocked(d, s, "set", &name)),
    }
}

fn trap_has<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let (target, k) = (arg_s::<E>(s, a, 0), arg_s::<E>(s, a, 1));
    match text::<E>(s, k) {
        Some(name) if !readable(d, s, target, &name) && sibling(d, s, target, &name).is_none() => Err(blocked(d, s, "read", &name)),
        Some(_) => Ok(s.boolean(true)),
        None => Ok(s.boolean(false)),
    }
}

fn trap_define<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let k = arg_s::<E>(s, a, 1);
    let name = key_text::<E>(s, k);
    Err(blocked(d, s, "define", &name))
}

fn trap_delete<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let k = arg_s::<E>(s, a, 1);
    let name = key_text::<E>(s, k);
    Err(blocked(d, s, "delete", &name))
}

fn win_closed<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    let Some(t) = obj_id::<E>(s, this) else { return Ok(s.boolean(true)) };
    let closed = match d.kids.win_of(t).map(|w| w.side) {
        Some(Side::Child(id)) => !d.kids.alive(id),
        Some(Side::Opener) => !d.popup.connected(),
        Some(Side::Sibling(id)) => !d.kids.has_sibling(id),
        _ => false,
    };
    Ok(s.boolean(closed))
}

/// `postMessage` of a remote window: the message goes to the outbox of this page. The driver routes it (`Browser::kids_turn`).
fn win_post<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let win = obj_id::<E>(s, this).and_then(|p| d.kids.target_of(p)).and_then(|t| d.kids.win_of(t));
    let Some(Win { side: to, .. }) = win else { return Err(s.type_error("Illegal invocation")) };
    post(d, s, to, a)?;
    Ok(s.undefined())
}

fn post<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, to: Side, a: Args<'s>) -> Res<'s, ()> {
    let (target, list) = crate::browser_basics::post_args(d, s, a)?;
    let origin = d.window_origin();
    let target_origin = match crate::browser_basics::target_origin(s, d, &target)? {
        Some(o) => o,
        None if target == "*" => target,
        None => origin.clone(),
    };
    if matches!(to, Side::Child(id) if !d.kids.alive(id)) {
        return Ok(());
    }
    let msg = arg_s::<E>(s, a, 0);
    if to == Side::Opener {
        if !list.is_empty() {
            return Err(d.dom_err_s(s, "DataCloneError", "Popup callbacks do not transfer objects."));
        }
        if d.popup.connected() {
            let cloned = crate::browser_navigation_state::clone_state_with(d, s, msg, &[])?;
            if !d.popup.send(Out { to, target_origin, origin, cloned, via: None }) {
                return Err(d.lim_s(s, "messages"));
            }
        }
        return Ok(());
    }
    if d.kids.outbox_len() >= d.max_messages() {
        return Err(d.lim_s(s, "messages"));
    }
    let mut cloned = crate::browser_navigation_state::clone_state_with(d, s, msg, &list)?;
    d.export_ports(s, &mut cloned)?;
    d.kids.send(Out { to, target_origin, origin, cloned, via: None });
    Ok(())
}

fn loc_target<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>) -> Res<'s, Win<E>> {
    match obj_id::<E>(s, this).and_then(|t| d.kids.win_of(t)).filter(|w| w.location) {
        Some(w) => Ok(w),
        None => Err(s.type_error("Illegal invocation")),
    }
}

fn loc_replace<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let w = loc_target(d, s, this)?;
    let url = d.arg_str_s(s, a, 0)?;
    if let Side::Child(id) = w.side {
        d.kids.navigate(d, id, &url);
    }
    Ok(s.undefined())
}

fn loc_href_get<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, _: Args<'s>) -> Res<'s, Local<'s>> {
    Err(blocked(d, s, "read", "href"))
}

fn loc_href_set<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    loc_replace(d, s, this, a)
}

fn common<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, Common<E>> {
    if let Some(c) = d.kids.common.get() {
        return Ok(c);
    }
    let handler = it.h_new_object(None)?;
    let traps: [(&str, HS<E>); 5] = [("get", trap_get), ("set", trap_set), ("has", trap_has), ("defineProperty", trap_define), ("deleteProperty", trap_delete)];
    for (name, h) in traps {
        let f = d.add_fn_s_obj(it, h, name, 3, HostFn::Method)?;
        let k = d.key(it, name)?;
        it.define_data(handler, k, E::obj_raw(f), true, false, true)?;
    }
    let mut no_op = [handler; 4];
    for (slot, name) in no_op.iter_mut().zip(["postMessage", "blur", "focus", "close"]) {
        *slot = if name == "postMessage" { d.add_fn_s_obj(it, win_post, name, 1, HostFn::Method)? } else { d.add_fn_s_obj(it, |_, s, _, _| Ok(s.undefined()), name, 0, HostFn::Method)? };
    }
    let closed = d.add_fn_s_obj(it, win_closed, "get closed", 0, HostFn::Method)?;
    let replace = d.add_fn_s_obj(it, loc_replace, "replace", 1, HostFn::Method)?;
    let href_get = d.add_fn_s_obj(it, loc_href_get, "get href", 0, HostFn::Method)?;
    let href_set = d.add_fn_s_obj(it, loc_href_set, "set href", 1, HostFn::Method)?;
    let g = E::obj_raw(it.global_object());
    let kp = d.key(it, "Proxy")?;
    let px = it.get_value(g, kp)?;
    let kr = d.key(it, "revocable")?;
    let Val::Object(ctor) = E::kind(it.get_value(px, kr)?) else { return Err(it.type_error_o("Proxy is not available")) };
    let c = Common { handler, ctor, no_op, closed, replace, href_get, href_set };
    d.kids.set_common(it, c);
    Ok(c)
}

/// The window object for `side` in this realm: a new proxy over a fresh target. `top` and `parent` are the values for the properties of the
/// same names (`None`: the window itself).
pub(crate) fn make<E: Eng>(d: &Dom<E>, it: &mut E::Vm, side: Side, top: Option<E::Raw>, parent: Option<E::Raw>) -> R<E, E::Obj> {
    let c = common(d, it)?;
    let target = it.h_new_object(None)?;
    let made = it.call_o(E::obj_raw(c.ctor), E::undef(), &[E::obj_raw(target), E::obj_raw(c.handler)])?;
    let kp = d.key(it, "proxy")?;
    let Val::Object(proxy) = E::kind(it.get_value(made, kp)?) else { return Err(it.type_error_o("Proxy failed")) };
    if side == Side::Opener {
        let k = d.key(it, "postMessage")?;
        it.define_data(target, k, E::obj_raw(c.no_op[0]), false, true, false)?;
        let k = d.key(it, "closed")?;
        d.define_accessor(it, target, k, c.closed, None)?;
        d.kids.add_win(it, target, Win { side, proxy, location: false });
        return Ok(proxy);
    }
    let me = E::obj_raw(proxy);
    for (name, v) in [("window", me), ("self", me), ("frames", me), ("length", E::num(0.0)), ("top", top.unwrap_or(me)), ("parent", parent.unwrap_or(me)), ("opener", E::null())] {
        let k = d.key(it, name)?;
        it.define_data(target, k, v, false, true, true)?;
    }
    for (name, f) in ["postMessage", "blur", "focus", "close"].into_iter().zip(c.no_op) {
        let k = d.key(it, name)?;
        it.define_data(target, k, E::obj_raw(f), true, true, true)?;
    }
    let k = d.key(it, "closed")?;
    d.define_accessor(it, target, k, c.closed, None)?;
    // The `location` object, with its own target so that its functions find the window.
    let loc = it.h_new_object(None)?;
    let k = d.key(it, "replace")?;
    it.define_data(loc, k, E::obj_raw(c.replace), true, true, true)?;
    let k = d.key(it, "href")?;
    d.define_accessor(it, loc, k, c.href_get, Some(c.href_set))?;
    let k = d.key(it, "location")?;
    it.define_data(target, k, E::obj_raw(loc), true, true, true)?;
    d.kids.add_win(it, target, Win { side, proxy, location: false });
    d.kids.add_win(it, loc, Win { side, proxy, location: true });
    Ok(proxy)
}

/// In a child page: `window.parent` and `window.top` are windows of the page that embeds it, and of the top page. They are one object for
/// a frame of the top page.
pub(crate) fn install_up<E: Eng>(d: &Dom<E>, it: &mut E::Vm, depth: u8) -> R<E, ()> {
    let parent = make(d, it, Side::Parent, None, None)?;
    let top = if depth <= 1 { parent } else { make(d, it, Side::Top, None, None)? };
    if depth > 1 {
        // The parent window of a deeper child reports the top window as its `parent`.
        let k = d.key(it, "parent")?;
        if let Some(t) = d.kids.target_of(parent) {
            it.define_data(t, k, E::obj_raw(top), false, true, true)?;
        }
    }
    let g = it.global_object();
    let (kp, kt) = (d.key(it, "parent")?, d.key(it, "top")?);
    it.define_data(g, kp, E::obj_raw(parent), true, true, true)?;
    it.define_data(g, kt, E::obj_raw(top), false, true, false)?;
    Ok(())
}

impl<E: Eng> Dom<E> {
    /// The window of the child page `id` of this page, in this heap. The same object each time while the frame lives.
    pub(crate) fn child_window(&self, it: &mut E::Vm, id: FrameId) -> R<E, E::Raw> {
        if let Some(w) = self.kids.window_of(id) {
            return Ok(E::obj_raw(w));
        }
        let g = E::obj_raw(it.global_object());
        let kt = self.key(it, "top")?;
        let top = it.get_value(g, kt)?;
        let w = make(self, it, Side::Child(id), Some(top), Some(g))?;
        self.kids.set_window(id, w);
        Ok(E::obj_raw(w))
    }

    /// In a child page: the window of the sibling frame `id`, in this heap. The same object each time while the frame lives.
    pub(crate) fn sibling_window(&self, it: &mut E::Vm, id: FrameId) -> R<E, E::Raw> {
        if let Some(w) = self.kids.proxy_of(Side::Sibling(id)) {
            return Ok(E::obj_raw(w));
        }
        let g = E::obj_raw(it.global_object());
        let (kt, kp) = (self.key(it, "top")?, self.key(it, "parent")?);
        let (top, parent) = (it.get_value(g, kt)?, it.get_value(g, kp)?);
        Ok(E::obj_raw(make(self, it, Side::Sibling(id), Some(top), Some(parent))?))
    }
}
