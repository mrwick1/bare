//! HTML drag and drop, for a driver that drags one element onto another (`Page::drag` in `control.rs`). A child module of `browser_ui.rs`.
//!
//! The press goes through the pointer path (`pointerdown`, `mousedown`). When the press fell on a draggable element (`draggable="true"`,
//! an `<a href>` or an `<img>` that is not `draggable="false"`) and the pointer moved 4px, the drag starts as in Chrome: `dragstart` (a
//! read/write `DataTransfer`, with the URL of a link or an image already in it), then `pointercancel`. The pointer events and the mouse
//! events stop until the drag ends: no `pointerup`, no `mouseup`, no `click`.
//! Each move then fires `drag` at the source, `dragenter` at a new target, `dragleave` at the old one and `dragover` at the target. A
//! target that cancels `dragover` (with a `dropEffect` that `effectAllowed` permits) takes the drop. The release fires `drop` there, or
//! `dragleave` where there is no taker, and then `dragend` at the source, with the `dropEffect` of the drag (`none` if no `drop` was canceled).
//! The store is read/write at `dragstart`, protected (the types show, `getData` gives `""`) at `drag`, `dragenter`, `dragover`, `dragleave`
//! and `dragend`, and read-only at `drop`.
//!
//! Gaps: no `relatedTarget` on `dragenter` and `dragleave`; no drag of a text selection; no file drag from the system; the drop target of a
//! canceled `dragenter` with no `dragover` is not tracked.

use super::*;

/// A drag that runs.
pub(crate) struct Drag {
    src: NodeId,
    dt: bare_js_api::Persistent,
    over: Option<NodeId>,
    /// The drop effect that the target took (`none`: no taker).
    op: String,
}

impl Drag {
    /// The nodes that the drag names.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = NodeId> {
        std::iter::once(self.src).chain(self.over)
    }
}

impl<E: Eng> Dom<E> {
    /// The element that a press on `n` drags, if any.
    fn drag_source(&self, n: NodeId) -> Option<NodeId> {
        let doc = self.doc.borrow();
        let mut cur = Some(n);
        while let Some(c) = cur {
            match attr(&doc, c, "draggable").map(|v| v.to_ascii_lowercase()).as_deref() {
                Some("true") => return Some(c),
                Some("false") => return None,
                _ if is_tag(&doc, c, "img") || (is_tag(&doc, c, "a") && attr(&doc, c, "href").is_some()) => return Some(c),
                _ => cur = doc.parent_or_host(c),
            }
        }
        None
    }

    fn drag_fire(&self, it: &mut E::Vm, h: E::Raw, ty: &str, dt: E::Raw, target: NodeId, p: &Pointer) -> R<E, bool> {
        let t = self.js_str(it, ty)?;
        let args = [t, dt, E::num(p.x), E::num(p.y), E::num(f64::from(p.buttons))];
        let ev = self.clip_call(it, h, "drag", &args)?;
        self.clip_fire(it, target, ev)
    }

    fn drag_effect(&self, it: &mut E::Vm, h: E::Raw, name: &str, dt: E::Raw) -> R<E, String> {
        let v = self.clip_call(it, h, name, &[dt])?;
        let s = it.to_js_string(v)?;
        it.h_to_string_lossy(s)
    }

    /// The press on `src` became a drag. False when a listener canceled `dragstart`: no drag.
    pub(crate) fn drag_start(&self, it: &mut E::Vm, src: NodeId, p: &Pointer) -> R<E, bool> {
        let Some(h) = self.clip_helper(it)? else { return Ok(false) };
        let w = self.wrap(it, src)?;
        let dt = self.clip_call(it, h, "store", &[w])?;
        let keep = it.persist_value(dt);
        if !self.drag_fire(it, h, "dragstart", dt, src, p)? {
            return Ok(false);
        }
        {
            let mut st = self.st.borrow_mut();
            (st.ui.down, st.ui.held, st.ui.sel_drag, st.ui.capture) = (None, 0, None, None);
            st.ui.drag = Some(Drag { src, dt: keep, over: None, op: "none".into() });
        }
        self.doc.borrow_mut().set_active(None);
        self.capture_events(it, p, -1)?;
        self.mouse_ev(it, src, "pointercancel", p, -1, 0, 0, None)?;
        Ok(true)
    }

    /// The pointer moved over `to` while a drag runs.
    pub(crate) fn drag_over(&self, it: &mut E::Vm, to: Option<NodeId>, p: &Pointer) -> R<E, ()> {
        let Some(h) = self.clip_helper(it)? else { return Ok(()) };
        let (src, dt, old) = match &self.st.borrow().ui.drag {
            Some(d) => (d.src, it.persistent_value(&d.dt), d.over),
            None => return Ok(()),
        };
        self.drag_fire(it, h, "drag", dt, src, p)?;
        if old != to {
            if let Some(t) = to {
                self.drag_fire(it, h, "dragenter", dt, t, p)?;
            }
            if let Some(o) = old {
                self.drag_fire(it, h, "dragleave", dt, o, p)?;
            }
        }
        let mut op = "none".to_string();
        if let Some(t) = to {
            self.clip_call(it, h, "effect", &[dt])?;
            if !self.drag_fire(it, h, "dragover", dt, t, p)? {
                op = self.drag_effect(it, h, "op", dt)?;
            }
        }
        if let Some(d) = &mut self.st.borrow_mut().ui.drag {
            (d.over, d.op) = (to, op);
        }
        Ok(())
    }

    /// The button went up: `drop` where the target took it, `dragleave` where it did not, then `dragend`.
    pub(crate) fn drag_end(&self, it: &mut E::Vm, p: &Pointer) -> R<E, ()> {
        let Some(d) = self.st.borrow_mut().ui.drag.take() else { return Ok(()) };
        let Some(h) = self.clip_helper(it)? else { return Ok(()) };
        let dt = it.persistent_value(&d.dt);
        let mut effect = "none".to_string();
        match d.over {
            Some(t) if d.op != "none" => {
                if !self.drag_fire(it, h, "drop", dt, t, p)? {
                    effect = self.drag_effect(it, h, "op", dt)?;
                }
            }
            Some(t) => {
                self.drag_fire(it, h, "dragleave", dt, t, p)?;
            }
            None => {}
        }
        let e = self.js_str(it, &effect)?;
        self.clip_call(it, h, "done", &[dt, e])?;
        self.drag_fire(it, h, "dragend", dt, d.src, p)?;
        Ok(())
    }
}

impl<E: Eng> Browser<E> {
    /// The element that a press on `node` drags (`draggable`, a link, an image), if any.
    pub fn drag_source(&self, node: NodeId) -> Option<NodeId> {
        self.dom.drag_source(node)
    }

    /// The pointer moved 4px with the button down on `src`: start the HTML drag. A listener that cancels `dragstart` stops it (`dragging`).
    pub fn ui_drag_start(&mut self, src: NodeId, p: Pointer) -> R<E, UiOutcome> {
        self.ui_call(true, |d, it| d.drag_start(it, src, &p).map(drop))
    }

    /// Does an HTML drag run?
    pub fn dragging(&self) -> bool {
        self.dom.st.borrow().ui.drag.is_some()
    }

    /// The pointer moved over `to` while a drag runs.
    pub fn ui_drag_over(&mut self, to: Option<NodeId>, p: Pointer) -> R<E, UiOutcome> {
        self.ui_call(true, |d, it| d.drag_over(it, to, &p))
    }

    /// The button went up while a drag runs.
    pub fn ui_drag_end(&mut self, p: Pointer) -> R<E, UiOutcome> {
        self.ui_call(true, |d, it| d.drag_end(it, &p))
    }
}
