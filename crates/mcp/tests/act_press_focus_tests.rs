//! `act op=press`: a key that only moves the focus did something, so the receipt must not say "no effect".
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// Open `html`, run each call, and return the result of each one.
fn calls(html: &str, calls: &[(&str, Value)]) -> Vec<Value> {
    let url = format!("data:text/html,{}", html.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>());
    let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut call = |id, name: &str, arguments: Value| {
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})).unwrap();
        let mut reply = String::new();
        stdout.read_line(&mut reply).unwrap();
        let value: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(value["id"], id);
        value["result"].clone()
    };
    call(1, "open", json!({"url": url, "timeout_ms": 1000}));
    let out = calls.iter().enumerate().map(|(i, (name, args))| call(i as u64 + 2, name, args.clone())).collect();
    drop(stdin);
    child.wait().unwrap();
    out
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

const FORM: &str = r##"<!doctype html><form><button type="button" id="edit">Edit email</button><input id="pw" type="password" aria-label="Password"></form>"##;

#[test]
fn tab_that_moves_the_focus_is_not_no_effect() {
    let r = calls(FORM, &[
        ("act", json!({"op": "press", "loc": "css=\"#edit\"", "key": "Tab", "snapshot": false})),
        ("eval", json!({"js": "document.activeElement.id"})),
    ]);
    assert_eq!(r[0]["isError"], false, "{}", r[0]);
    assert!(text(&r[1]).contains("pw"), "the focus did not move: {}", r[1]);
    assert!(!text(&r[0]).contains("no effect"), "{}", r[0]);
}
