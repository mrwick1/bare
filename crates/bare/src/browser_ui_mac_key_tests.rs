//! The keys of a Mac for the default actions of the page (`mac_key`).

use crate::browser_ui::{KeyInput, Mods, mac_key};

#[test]
fn a_mac_key_becomes_the_linux_one_and_keeps_the_rest() {
    let k = KeyInput { key: "ArrowLeft".into(), code: "ArrowLeft".into(), text: None, repeat: true, mods: Mods { meta: true, shift: true, ..Mods::default() } };
    let m = mac_key(&k).expect("a shortcut");
    assert_eq!((m.key.as_str(), m.code.as_str(), m.repeat, m.mods), ("Home", "ArrowLeft", true, Mods { shift: true, ..Mods::default() }));
    let typed = KeyInput { key: "€".into(), text: Some("€".into()), mods: Mods { alt: true, ..Mods::default() }, ..k.clone() };
    assert_eq!(mac_key(&typed).map(|m| (m.text, m.mods)), Some((Some("€".into()), Mods::default())), "Option types");
    assert!(mac_key(&KeyInput { key: "k".into(), ..k }).is_none());
}
