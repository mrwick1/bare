//! The ARIA attributes as properties of an element (WAI-ARIA 1.3, "ARIAMixin"): `el.ariaPressed` is the attribute `aria-pressed`, `el.role` is
//! `role`. The value is the text of the attribute, or null without one. A write of null or undefined takes the attribute away.
//!
//! The heap asks for a name at its first miss, for a read and for a write (`browser_handlers::lazy_key`), so a page that uses none pays nothing.
//!
//! Gaps: `Object.keys(Element.prototype)` shows a name only after its first use. The properties that hold elements
//! (`ariaLabelledByElements` and the like) are absent.

use crate::browser::*;
use crate::browser_scoped::*;
use crate::eng::Eng;
use bare_js_api::{Args, Local, Type};

fn get<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, attr: &str) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    match crate::browser_reflect::text(d, n, attr) {
        Some(t) => d.js_str_s(s, &t),
        None => Ok(s.null()),
    }
}

fn set<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, this: Local<'s>, a: Args<'s>, attr: &str) -> Res<'s, Local<'s>> {
    let n = d.el_s(s, this)?;
    let v = arg_s::<E>(s, a, 0);
    if matches!(s.type_of(v), Type::Null | Type::Undefined) {
        d.doc.borrow_mut().remove_attr(n, attr);
    } else {
        let text = d.string_arg_s(s, v)?;
        crate::browser_dom::attr_set_s(d, s, n, attr, &text)?;
    }
    Ok(s.undefined())
}

macro_rules! members {
    ($($prop:literal => $attr:literal,)*) => {
        /// Define `key` on `Element.prototype`. Gives whether it is one of the names.
        pub(crate) fn define<E: Eng>(d: &Dom<E>, it: &mut E::Vm, key: &str) -> R<E, bool> {
            let o = d.p().element;
            match key {
                $($prop => d.def_get_s(it, o, $prop, |d, s, t, _| get(d, s, t, $attr), Some(|d, s, t, a| set(d, s, t, a, $attr)))?,)*
                _ => return Ok(false),
            };
            Ok(true)
        }
    };
}

members! {
    "role" => "role",
    "ariaAtomic" => "aria-atomic",
    "ariaAutoComplete" => "aria-autocomplete",
    "ariaBrailleLabel" => "aria-braillelabel",
    "ariaBrailleRoleDescription" => "aria-brailleroledescription",
    "ariaBusy" => "aria-busy",
    "ariaChecked" => "aria-checked",
    "ariaColCount" => "aria-colcount",
    "ariaColIndex" => "aria-colindex",
    "ariaColIndexText" => "aria-colindextext",
    "ariaColSpan" => "aria-colspan",
    "ariaCurrent" => "aria-current",
    "ariaDescription" => "aria-description",
    "ariaDisabled" => "aria-disabled",
    "ariaExpanded" => "aria-expanded",
    "ariaHasPopup" => "aria-haspopup",
    "ariaHidden" => "aria-hidden",
    "ariaInvalid" => "aria-invalid",
    "ariaKeyShortcuts" => "aria-keyshortcuts",
    "ariaLabel" => "aria-label",
    "ariaLevel" => "aria-level",
    "ariaLive" => "aria-live",
    "ariaModal" => "aria-modal",
    "ariaMultiLine" => "aria-multiline",
    "ariaMultiSelectable" => "aria-multiselectable",
    "ariaOrientation" => "aria-orientation",
    "ariaPlaceholder" => "aria-placeholder",
    "ariaPosInSet" => "aria-posinset",
    "ariaPressed" => "aria-pressed",
    "ariaReadOnly" => "aria-readonly",
    "ariaRelevant" => "aria-relevant",
    "ariaRequired" => "aria-required",
    "ariaRoleDescription" => "aria-roledescription",
    "ariaRowCount" => "aria-rowcount",
    "ariaRowIndex" => "aria-rowindex",
    "ariaRowIndexText" => "aria-rowindextext",
    "ariaRowSpan" => "aria-rowspan",
    "ariaSelected" => "aria-selected",
    "ariaSetSize" => "aria-setsize",
    "ariaSort" => "aria-sort",
    "ariaValueMax" => "aria-valuemax",
    "ariaValueMin" => "aria-valuemin",
    "ariaValueNow" => "aria-valuenow",
    "ariaValueText" => "aria-valuetext",
}
