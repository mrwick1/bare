//! `act op=fill_form`: every field is resolved first, then all are set in one call with one receipt.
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

const FORM: &str = r##"<!doctype html><title>Sign up</title><form>
<label for="n">Full name</label><input id="n" type="text">
<label>Email <input type="email"></label>
<input type="text" placeholder="Nickname">
<label for="c">Country</label><select id="c"><option value="">Choose</option><option value="ke">Kenya</option><option value="in">India</option></select>
<label><input type="checkbox"> Accept terms</label>
<label for="b">Bio</label><textarea id="b"></textarea>
<button type="button">Create account</button></form>"##;

#[test]
fn a_form_is_filled_in_one_call_and_every_expect_line_passes() {
    let expect = ["expect label=\"Full name\" value=\"Ada\"", "expect label=\"Email\" value=\"ada@example.com\"", "expect placeholder=\"Nickname\" value=\"ada\"", "expect label=\"Accept terms\" checked", "expect label=\"Bio\" value=\"Hello\""].join("\n");
    let fields = json!({"Full name": "Ada", "Email": "ada@example.com", "Nickname": "ada", "Country": "Kenya", "Accept terms": true, "Bio": "Hello"});
    let r = calls(FORM, &[("act", json!({"op": "fill_form", "fields": fields, "expect": expect})), ("eval", json!({"js": "document.getElementById('c').value"}))]);
    assert_eq!(r[0]["isError"], false, "{}", r[0]);
    assert_eq!(r[0]["structuredContent"]["action_status"], "completed", "{}", r[0]);
    assert_eq!(r[0]["structuredContent"]["verification"], "passed", "{}", r[0]);
    assert_eq!(r[0]["content"].as_array().unwrap().len(), 2, "one receipt: {}", r[0]);
    // `expect value` does not read a select, so the option is read here.
    assert!(text(&r[1]).contains("ke"), "{}", r[1]);
}

#[test]
fn true_and_false_set_the_check_state() {
    let r = calls(FORM, &[
        ("act", json!({"op": "fill_form", "fields": {"Accept terms": "true"}, "expect": "expect label=\"Accept terms\" checked"})),
        ("act", json!({"op": "fill_form", "fields": {"Accept terms": false}, "expect": "expect label=\"Accept terms\" unchecked"})),
    ]);
    for r in r {
        assert_eq!(r["structuredContent"]["verification"], "passed", "{r}");
    }
}

#[test]
fn a_missing_label_changes_nothing() {
    let r = calls(FORM, &[
        ("act", json!({"op": "fill_form", "fields": {"Full name": "Ada", "Phone": "123"}})),
        ("eval", json!({"js": "document.getElementById('n').value + '|'"})),
    ]);
    assert_eq!(r[0]["isError"], true, "{}", r[0]);
    let failure = &r[0]["structuredContent"]["failure"];
    assert_eq!(failure["code"], "not_found", "{}", r[0]);
    assert_eq!(failure["input_dispatched"], "no", "{}", r[0]);
    assert_eq!(r[0]["structuredContent"]["action_status"], "not_started", "{}", r[0]);
    assert!(text(&r[0]).contains("Phone"), "{}", r[0]);
    assert!(text(&r[1]).contains('|') && !text(&r[1]).contains("Ada"), "{}", r[1]);
}

#[test]
fn an_ambiguous_label_changes_nothing() {
    let html = r##"<!doctype html><label for="a">Address</label><input id="a"><label for="b">Address</label><input id="b"><label for="n">Name</label><input id="n">"##;
    let r = calls(html, &[("act", json!({"op": "fill_form", "fields": {"Name": "Ada", "Address": "x"}})), ("eval", json!({"js": "document.getElementById('n').value + '|'"}))]);
    assert_eq!(r[0]["structuredContent"]["failure"]["code"], "duplicate", "{}", r[0]);
    assert_eq!(r[0]["structuredContent"]["failure"]["input_dispatched"], "no", "{}", r[0]);
    assert!(text(&r[0]).contains("Address"), "{}", r[0]);
    assert!(!text(&r[1]).contains("Ada"), "{}", r[1]);
}

#[test]
fn a_wrong_value_for_a_checkbox_or_missing_fields_is_an_argument_error() {
    let r = calls(FORM, &[("act", json!({"op": "fill_form", "fields": {"Accept terms": "maybe"}})), ("act", json!({"op": "fill_form"}))]);
    for r in r {
        assert_eq!(r["structuredContent"]["failure"]["code"], "invalid_arguments", "{r}");
        assert_eq!(r["structuredContent"]["failure"]["input_dispatched"], "no", "{r}");
    }
}
