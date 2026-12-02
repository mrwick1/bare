//! `act query=`: the ranked find picks the target, or the call fails with candidates and sends no input.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// Open `html`, run each call, and return the result of each one.
fn calls(html: &str, calls: &[(&str, Value)]) -> Vec<Value> {
    let url = format!("data:text/html,{}", html.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>());
    let mut command = Command::new(env!("CARGO_BIN_EXE_bare-mcp"));
    command.env_remove("BARE_RANK_MODEL").env_remove("BARE_RANK_FEEDBACK").env_remove("BARE_FIND_DEBUG").env_remove("BARE_FIND_MODEL");
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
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

const SAVE: &str = r##"<!doctype html><title>Form</title><button>Cancel</button><button onclick="document.title='Saved'">Save</button>"##;

#[test]
fn a_clear_match_is_acted_on_and_named_in_the_receipt() {
    let r = calls(SAVE, &[("act", json!({"op": "click", "query": "save", "expect": "expect title=\"Saved\""})), ("eval", json!({"js": "document.title"}))]);
    assert_eq!(r[0]["isError"], false, "{}", r[0]);
    let reply = text(&r[0]);
    assert!(reply.starts_with("target: [e") && reply.lines().next().unwrap().contains("button") && reply.lines().next().unwrap().contains("Save"), "{reply}");
    assert_eq!(r[0]["structuredContent"]["verification"], "passed", "{}", r[0]);
    assert!(text(&r[1]).contains("Saved"), "{}", r[1]);
}

#[test]
fn two_similar_buttons_fail_with_candidates_and_send_no_input() {
    let html = r##"<!doctype html><title>Form</title><form aria-label="Billing"><button onclick="document.title='Saved'">Save</button></form><form aria-label="Shipping"><button onclick="document.title='Saved'">Save</button></form>"##;
    let r = calls(html, &[("act", json!({"op": "click", "query": "save"})), ("eval", json!({"js": "document.title"}))]);
    assert_eq!(r[0]["isError"], true, "{}", r[0]);
    let failure = &r[0]["structuredContent"]["failure"];
    assert_eq!(failure["code"], "ambiguous_target", "{}", r[0]);
    assert_eq!(failure["input_dispatched"], "no", "{}", r[0]);
    assert_eq!(r[0]["structuredContent"]["action_status"], "not_started", "{}", r[0]);
    let reply = text(&r[0]);
    let lines: Vec<&str> = reply.lines().filter(|l| l.starts_with("[e")).collect();
    assert_eq!(lines.len(), 2, "{reply}");
    assert!(lines.iter().all(|l| l.contains("Save")), "{reply}");
    assert!(text(&r[1]).contains("Form") && !text(&r[1]).contains("Saved"), "{}", r[1]);
}

#[test]
fn a_candidate_ref_from_the_failure_can_be_used_in_the_next_call() {
    let html = r##"<!doctype html><title>Form</title><form aria-label="Billing"><button onclick="document.title='Saved'">Save</button></form><form aria-label="Shipping"><button>Save</button></form>"##;
    let r = calls(html, &[("act", json!({"op": "click", "query": "save"}))]);
    let reply = text(&r[0]);
    let first = reply.lines().find(|l| l.starts_with("[e")).unwrap();
    let id = first.trim_start_matches("[e").split(']').next().unwrap();
    let r = calls(html, &[("act", json!({"op": "click", "query": "save"})), ("act", json!({"op": "click", "ref": format!("e{id}"), "expect": "expect title=\"Saved\""}))]);
    assert_eq!(r[1]["structuredContent"]["verification"], "passed", "{}", r[1]);
}

#[test]
fn a_query_with_no_match_fails_before_any_input() {
    let r = calls(SAVE, &[("act", json!({"op": "click", "query": "zzzz qqqq"})), ("eval", json!({"js": "document.title"}))]);
    assert_eq!(r[0]["structuredContent"]["failure"]["code"], "ambiguous_target", "{}", r[0]);
    assert_eq!(r[0]["structuredContent"]["failure"]["input_dispatched"], "no", "{}", r[0]);
    assert!(text(&r[1]).contains("Form"), "{}", r[1]);
}

#[test]
fn query_with_ref_or_loc_is_an_argument_error() {
    let r = calls(SAVE, &[("act", json!({"op": "click", "query": "save", "loc": "role=button name=\"Save\""}))]);
    assert_eq!(r[0]["structuredContent"]["failure"]["code"], "invalid_arguments", "{}", r[0]);
    assert_eq!(r[0]["structuredContent"]["failure"]["input_dispatched"], "no", "{}", r[0]);
}
