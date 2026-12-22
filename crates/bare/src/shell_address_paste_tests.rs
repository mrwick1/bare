//! A paste right after Ctrl+L replaces the URL in the address bar, as a typed key does.

use crate::shell_keys::{Act, Key, Keys};
use std::time::Instant;

#[test]
fn a_paste_after_ctrl_l_replaces_the_url() {
    let mut k = Keys::new();
    k.address("https://a.example/");
    let acts = k.key(Key::ctrl("v"), true, Instant::now()).acts;
    assert!(acts.contains(&Act::PasteLine));
    k.insert_text("https://b.example/");
    assert_eq!(k.line, "https://b.example/");
}

#[test]
fn a_paste_after_an_edit_inserts_at_the_caret() {
    let mut k = Keys::new();
    k.address("https://a.example/");
    k.key(Key::plain("End"), true, Instant::now());
    k.key(Key::ctrl("v"), true, Instant::now());
    k.insert_text("x");
    assert_eq!(k.line, "https://a.example/x");
}
