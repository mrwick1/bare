//! The tap of a driver on a page with touch emulation (`Emulation::touch`). A child module of `browser_ui.rs`.
//!
//! `act click` and `act dblclick` send, at the element under the point: `pointerdown` (`pointerType: "touch"`), `touchstart`, `pointerup`,
//! `touchend`, then the compatibility `mousedown`, `mouseup` and `click` (a `PointerEvent` of type touch). A listener that cancels
//! `touchstart` or `touchend` stops the three compatibility events, as in Chrome (the Touch Events spec says the same of `touchend`). A
//! canceled `pointerdown` stops the two mouse events and not the click, as for the mouse. The second tap of a double tap sends
//! `dblclick` after its `click`. A disabled control gets the pointer and touch events and nothing more.
//!
//! The touch events come from `shims/touch.js` (`browser_shims.rs`): one finger (`identifier` 0), no `touchmove`, no multi-touch.
//! Gaps: no `pointerover`, `pointerenter`, `pointerout`, `pointerleave` and no `mousemove` around the tap; `:hover` does not follow a tap;
//! the order is the one of the Pointer Events spec and was not compared with Chrome.

use super::*;
use crate::eng::Val;

/// The pointer of a finger: id 2 (the mouse is 1), always primary.
fn finger(pressure: f64) -> Box<PointerData> {
    Box::new(PointerData { id: 2, pressure, kind: "touch".into(), primary: true, ..PointerData::MOUSE })
}

impl<E: Eng> Dom<E> {
    /// The helper of `shims/touch.js`.
    fn touch_helper(&self, it: &mut E::Vm) -> R<E, Option<E::Raw>> {
        if self.st.borrow().ui.touch.is_none() {
            crate::browser_shims::define(self, it, "TouchEvent")?;
        }
        let st = self.st.borrow();
        Ok(st.ui.touch.as_ref().map(|p| it.persistent_value(p)))
    }

    /// A `touchstart` or `touchend` of the finger at `p`, trusted, at `target`. False when a listener canceled it.
    fn touch_fire(&self, it: &mut E::Vm, target: NodeId, ty: &str, p: &Pointer) -> R<E, bool> {
        let Some(h) = self.touch_helper(it)? else { return Ok(true) };
        let off = self.page_offset();
        let (ty, node) = (self.js_str(it, ty)?, self.wrap(it, target)?);
        let args = [ty, node, E::num(p.x), E::num(p.y), E::num(p.x + off.0), E::num(p.y + off.1)];
        let ev = it.call_o(h, E::undef(), &args)?;
        let Val::Object(o) = E::kind(ev) else { return Ok(true) };
        if let Some(e) = self.st.borrow_mut().events.get_mut(&o) {
            e.trusted = true;
        }
        self.dispatch(it, Target::Node(target), o)
    }

    /// A `pointerdown` or `pointerup` of the finger. False when a listener canceled it.
    fn touch_pointer(&self, it: &mut E::Vm, target: NodeId, ty: &str, p: &Pointer, down: bool) -> R<E, bool> {
        let ui = Ui { x: p.x, y: p.y, button: 0, buttons: down as u16, mods: p.mods, frac: true, pointer: Some(finger(if down { 0.5 } else { 0.0 })), ..Ui::default() };
        self.fire_ui(it, target, ty, self.p().pointer, true, true, ui, None)
    }

    /// One tap at `p` on `to`. `count` is 1, or 2 for the second tap of a double tap.
    pub(crate) fn ui_tap(&self, it: &mut E::Vm, to: Option<NodeId>, p: &Pointer, count: u32) -> R<E, ()> {
        let Some(t) = to else { return Ok(()) };
        let disabled = self.is_disabled_control(it, t)?;
        self.st.borrow_mut().ui.by_pointer = true;
        let mouse = self.touch_pointer(it, t, "pointerdown", p, true)?;
        let started = self.touch_fire(it, t, "touchstart", p)?;
        self.touch_pointer(it, t, "pointerup", p, false)?;
        let ended = self.touch_fire(it, t, "touchend", p)?;
        if disabled || !started || !ended {
            return Ok(());
        }
        if mouse {
            if self.mouse_ev(it, t, "mousedown", p, 0, 1, count, None)? {
                self.focus_by_press(it, t, None, count, (p.x, p.y))?;
            }
            self.mouse_ev(it, t, "mouseup", p, 0, 0, count, None)?;
        }
        let ui = Ui { x: p.x, y: p.y, button: 0, buttons: 0, detail: count as i32, mods: p.mods, frac: true, pointer: Some(finger(0.0)), ..Ui::default() };
        self.user_click(it, t, Some(ui))?;
        if count == 2 {
            self.mouse_ev(it, t, "dblclick", p, 0, 0, 2, None)?;
        }
        Ok(())
    }
}

impl<E: Eng> Browser<E> {
    /// A tap of a finger at `p` on `target` (the element under it): see the header. `count` is 1, or 2 for the second tap of a double tap.
    pub fn ui_tap(&mut self, target: Option<NodeId>, p: Pointer, count: u32) -> R<E, UiOutcome> {
        self.ui_call(true, |d, it| d.ui_tap(it, target, &p, count))
    }

    /// Does the page have touch (`Emulation::touch`)?
    pub fn has_touch(&self) -> bool {
        self.dom.emu.borrow().as_deref().is_some_and(crate::emulation::Emulation::touch)
    }
}
