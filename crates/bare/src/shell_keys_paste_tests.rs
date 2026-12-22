//! A paste in the address bar (`shell_keys.rs`): while the whole URL is selected, the paste replaces it, as a typed key does.

use crate::shell_keys::{Act, Key, Keys};
use std::time::Instant;

#[test]
fn a_paste_right_after_the_bar_opens_replaces_the_url() {
    let (mut k, t) = (Keys::new(), Instant::now());
    k.address("https://example.com/");
    assert!(k.key(Key::ctrl("v"), true, t).acts.contains(&Act::PasteLine));
    k.insert_text("https://a.test/");
    assert_eq!((k.line.as_str(), k.caret), ("https://a.test/", 15));
    // The URL is no longer selected: a second paste appends.
    k.key(Key::ctrl("v"), true, t);
    k.insert_text("x");
    assert_eq!(k.line, "https://a.test/x");
}

#[test]
fn an_empty_paste_keeps_the_url_selected() {
    let (mut k, t) = (Keys::new(), Instant::now());
    k.address("https://example.com/");
    k.key(Key::ctrl("v"), true, t);
    k.insert_text("");
    assert_eq!(k.line, "https://example.com/");
    assert!(k.fresh);
}

#[test]
fn ctrl_a_selects_the_whole_url_again() {
    let (mut k, t) = (Keys::new(), Instant::now());
    k.address("https://example.com/");
    k.key(Key::plain("End"), true, t);
    assert!(!k.fresh);
    k.key(Key::ctrl("a"), true, t);
    assert!(k.fresh);
    k.key(Key::ctrl("v"), true, t);
    k.insert_text("b.test");
    assert_eq!(k.line, "b.test");
}

#[test]
fn the_press_of_a_modifier_key_alone_keeps_the_url_selected() {
    let (mut k, t) = (Keys::new(), Instant::now());
    // A real Ctrl+V: the Control key comes first, with its own press.
    k.address("https://example.com/");
    k.key(Key::ctrl("Control"), true, t);
    k.key(Key::ctrl("v"), true, t);
    k.insert_text("https://a.test/");
    assert_eq!(k.line, "https://a.test/");
    // Shift before a capital letter: the letter still replaces the URL.
    k.address("https://example.com/");
    k.key(Key::plain("Shift"), true, t);
    k.key(Key::plain("H"), true, t);
    assert_eq!(k.line, "H");
}
