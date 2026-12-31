//! The keyboard of a Mac as plain logic: key codes to DOM names, and the Mac shortcuts to the ones that the page and the shell know.
//! No AppKit here, so a test can check it on any OS (`mac_keys_tests.rs`).

use crate::Mods;

/// The DOM `KeyboardEvent.code` of a virtual key code (`kVK_*`), or `""`.
pub fn code_of(vk: u16) -> &'static str {
    const CODES: [&str; 127] = [
        "KeyA", "KeyS", "KeyD", "KeyF", "KeyH", "KeyG", "KeyZ", "KeyX", "KeyC", "KeyV", "IntlBackslash", "KeyB", "KeyQ", "KeyW", "KeyE", "KeyR", // 0
        "KeyY", "KeyT", "Digit1", "Digit2", "Digit3", "Digit4", "Digit6", "Digit5", "Equal", "Digit9", "Digit7", "Minus", "Digit8", "Digit0", "BracketRight", "KeyO", // 16
        "KeyU", "BracketLeft", "KeyI", "KeyP", "Enter", "KeyL", "KeyJ", "Quote", "KeyK", "Semicolon", "Backslash", "Comma", "Slash", "KeyN", "KeyM", "Period", // 32
        "Tab", "Space", "Backquote", "Backspace", "", "Escape", "MetaRight", "MetaLeft", "ShiftLeft", "CapsLock", "AltLeft", "ControlLeft", "ShiftRight", "AltRight", "ControlRight", "Fn", // 48
        "F17", "NumpadDecimal", "", "NumpadMultiply", "", "NumpadAdd", "", "NumLock", "", "", "", "NumpadDivide", "NumpadEnter", "", "NumpadSubtract", "F18", // 64
        "F19", "NumpadEqual", "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6", "Numpad7", "F20", "Numpad8", "Numpad9", "IntlYen", "IntlRo", "NumpadComma", // 80
        "F5", "F6", "F7", "F3", "F8", "F9", "Lang2", "F11", "Lang1", "F13", "F16", "F14", "", "F10", "ContextMenu", "F12", // 96
        "", "F15", "Insert", "Home", "PageUp", "Delete", "F4", "End", "F2", "PageDown", "F1", "ArrowLeft", "ArrowRight", "ArrowDown", "ArrowUp", // 112
    ];
    CODES.get(vk as usize).copied().unwrap_or("")
}

/// The bit of `modifierFlags` that is set while this modifier key is down. It tells the left key from the right one.
pub fn modifier_bit(vk: u16) -> Option<usize> {
    Some(match vk {
        59 => 0x1,
        56 => 0x2,
        60 => 0x4,
        55 => 0x8,
        54 => 0x10,
        58 => 0x20,
        61 => 0x40,
        62 => 0x2000,
        57 => 0x1_0000,
        _ => return None,
    })
}

/// The modifiers of an event (`NSEventModifierFlags`).
pub fn mods_of(flags: usize) -> Mods {
    Mods { shift: flags & (1 << 17) != 0, ctrl: flags & (1 << 18) != 0, alt: flags & (1 << 19) != 0, meta: flags & (1 << 20) != 0 }
}

/// The DOM `KeyboardEvent.key`: the name of a named key, else the characters of the key. macOS gives the keys with no character a private
/// one (`NSUpArrowFunctionKey`), and a dead key none.
pub fn key_of(code: &str, chars: &str) -> String {
    let named = match code {
        "ShiftLeft" | "ShiftRight" => "Shift",
        "ControlLeft" | "ControlRight" => "Control",
        "AltLeft" | "AltRight" => "Alt",
        "MetaLeft" | "MetaRight" => "Meta",
        "NumpadEnter" => "Enter",
        "Enter" | "Tab" | "Backspace" | "Delete" | "Escape" | "Insert" | "Home" | "End" | "PageUp" | "PageDown" | "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "CapsLock" | "NumLock" | "ContextMenu" => code,
        _ if code.starts_with('F') => code,
        _ if chars.is_empty() => "Dead",
        _ if chars.chars().any(|c| c.is_control() || ('\u{f700}'..='\u{f8ff}').contains(&c)) => "Unidentified",
        _ => chars,
    };
    named.to_string()
}

/// The editing and browser shortcuts of a Mac, as the keys that do the same on Linux: Command is Control, Option with an arrow or a delete
/// goes by word, and Command with an arrow goes to the end of the line or the page. `None`: the key is no such shortcut. The events of the
/// page keep the real keys; only the default actions use this.
pub fn shortcut(key: &str, m: Mods) -> Option<(&str, Mods)> {
    let ctrl = Mods { ctrl: true, meta: false, alt: false, ..m };
    let plain = Mods { ctrl: false, meta: false, alt: false, ..m };
    if m.ctrl {
        return None;
    }
    match (key, m.meta, m.alt) {
        ("ArrowLeft" | "ArrowUp", true, false) => Some(("Home", plain)),
        ("ArrowRight" | "ArrowDown", true, false) => Some(("End", plain)),
        ("a" | "b" | "c" | "d" | "i" | "l" | "r" | "t" | "u" | "v" | "w" | "x" | "A" | "B" | "C" | "D" | "I" | "L" | "R" | "T" | "U" | "V" | "W" | "X", true, false) => Some((key, ctrl)),
        ("ArrowLeft" | "ArrowRight" | "Backspace" | "Delete", false, true) => Some((key, ctrl)),
        // Option types characters (`é`, `€`, `@` on some layouts).
        (_, false, true) if key.chars().count() == 1 => Some((key, plain)),
        _ => None,
    }
}
