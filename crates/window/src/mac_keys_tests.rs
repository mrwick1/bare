//! The key names and the shortcuts of a Mac.

use crate::Mods;
use crate::mac::*;

const NONE: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const CMD: Mods = Mods { meta: true, ..NONE };
const OPT: Mods = Mods { alt: true, ..NONE };
const CTRL: Mods = Mods { ctrl: true, ..NONE };

#[test]
fn key_codes_name_the_physical_key() {
    for (vk, code) in [(0, "KeyA"), (6, "KeyZ"), (12, "KeyQ"), (18, "Digit1"), (29, "Digit0"), (36, "Enter"), (46, "KeyM"), (48, "Tab"), (49, "Space"), (50, "Backquote"), (51, "Backspace"), (53, "Escape"), (55, "MetaLeft"), (63, "Fn"), (65, "NumpadDecimal"), (76, "NumpadEnter"), (82, "Numpad0"), (92, "Numpad9"), (96, "F5"), (111, "F12"), (115, "Home"), (117, "Delete"), (122, "F1"), (123, "ArrowLeft"), (126, "ArrowUp"), (127, ""), (999, "")] {
        assert_eq!(code_of(vk), code, "key code {vk}");
    }
    let mut letters: Vec<_> = (0..127).map(code_of).filter(|c| c.starts_with("Key") || c.starts_with("Digit")).collect();
    letters.sort();
    letters.dedup();
    assert_eq!(letters.len(), 36, "every letter and digit, once");
}

#[test]
fn keys_have_their_dom_name() {
    assert_eq!(key_of("KeyA", "a"), "a");
    assert_eq!(key_of("KeyE", "é"), "é");
    assert_eq!(key_of("Enter", "\r"), "Enter");
    assert_eq!(key_of("NumpadEnter", "\u{3}"), "Enter");
    assert_eq!(key_of("ArrowUp", "\u{f700}"), "ArrowUp");
    assert_eq!(key_of("MetaRight", ""), "Meta");
    assert_eq!(key_of("F5", "\u{f708}"), "F5");
    assert_eq!(key_of("KeyE", ""), "Dead");
    assert_eq!(key_of("", "\u{f740}"), "Unidentified");
}

#[test]
fn the_modifiers_tell_left_from_right() {
    assert_eq!(mods_of(0x10_0108), CMD);
    assert_eq!((modifier_bit(55), modifier_bit(54), modifier_bit(0)), (Some(0x8), Some(0x10), None));
}

#[test]
fn command_is_control_and_option_goes_by_word() {
    let shift = |m: Mods| Mods { shift: true, ..m };
    assert_eq!(shortcut("c", CMD), Some(("c", CTRL)));
    assert_eq!(shortcut("V", shift(CMD)), Some(("V", shift(CTRL))));
    assert_eq!(shortcut("ArrowLeft", CMD), Some(("Home", NONE)));
    assert_eq!(shortcut("ArrowRight", shift(CMD)), Some(("End", shift(NONE))));
    assert_eq!(shortcut("Backspace", OPT), Some(("Backspace", CTRL)));
    assert_eq!(shortcut("€", OPT), Some(("€", NONE)), "Option types");
    // The rest stays: a site has Command+K and Command+Enter for itself, and Control keeps its own meaning.
    for (k, m) in [("k", CMD), ("Enter", CMD), ("a", NONE), ("a", CTRL), ("Tab", CTRL)] {
        assert_eq!(shortcut(k, m), None, "{k} {m:?}");
    }
}
