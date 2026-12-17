//! `act force:true`: click and press act on an `aria-disabled` element (it stays focusable and gets events), never on a disabled control.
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

const PAGE: &str = r##"<!doctype html><button id="b" aria-disabled="true" onclick="o.textContent+='c'" onkeydown="if(event.key==='Enter')o.textContent+='k'">Submit</button><button id="off" disabled onclick="o.textContent+='x'">Off</button><p id="o"></p>"##;

#[test]
fn force_acts_on_aria_disabled_only() {
    let act = |op: &str, css: &str, force: bool| ("act", json!({"op": op, "loc": format!("css=\"{css}\""), "key": "Enter", "force": force, "snapshot": false}));
    let r = calls(PAGE, &[
        act("click", "#b", false),
        act("click", "#b", true),
        act("press", "#b", true),
        act("click", "#off", true),
        ("eval", json!({"js": "document.getElementById('o').textContent"})),
    ]);
    assert_eq!(r[0]["isError"], true, "{}", r[0]);
    assert!(text(&r[0]).contains("aria-disabled") && text(&r[0]).contains("force"), "no hint: {}", r[0]);
    assert_eq!(r[1]["isError"], false, "{}", r[1]);
    assert_eq!(r[2]["isError"], false, "{}", r[2]);
    assert_eq!(r[3]["isError"], true, "a disabled control took a forced click: {}", r[3]);
    assert!(text(&r[4]).contains("ck") && !text(&r[4]).contains('x'), "{}", r[4]);
}
