//! A call that panics gets an error reply that names where the panic was, so a report of it points at the failing code. A message
//! that the code formats at run time can hold page text, so the reply carries only a fixed message.

use super::*;

fn text(v: &Value) -> &str {
    v["content"][0]["text"].as_str().unwrap()
}

#[test]
fn a_panic_reply_names_its_location_and_fixed_message() {
    let r = guarded(|| panic!("the box has no size"));
    assert_eq!(r["isError"], true, "{r}");
    let t = text(&r);
    assert!(t.starts_with("internal error: the call panicked at crates/mcp/src/panic_note_tests.rs:"), "{t}");
    assert!(t.ends_with(": the box has no size"), "{t}");
}

#[test]
fn a_formatted_panic_message_stays_out_of_the_reply() {
    let typed = String::from("typed by the agent");
    let r = guarded(|| panic!("{typed}"));
    let t = text(&r);
    assert!(t.contains("panic_note_tests.rs:"), "{t}");
    assert!(!t.contains("typed by the agent"), "{t}");
}

#[test]
fn a_call_that_returns_keeps_its_reply() {
    assert_eq!(guarded(|| json!({"ok": 1})), json!({"ok": 1}));
}
