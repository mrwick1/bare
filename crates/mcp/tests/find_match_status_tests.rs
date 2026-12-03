use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// Open `html`, run each find, and return the whole result of each one. These tests check the rule, so the learned ranker is off.
fn finds(html: &str, env: &[(&str, &str)], calls: &[Value]) -> Vec<Value> {
    let url = format!("data:text/html,{}", html.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>());
    let mut command = Command::new(env!("CARGO_BIN_EXE_bare-mcp"));
    command.env_remove("BARE_RANK_MODEL").env_remove("BARE_RANK_FEEDBACK").env_remove("BARE_FIND_DEBUG").env_remove("BARE_FIND_MODEL");
    command.env("BARE_FIND_RANKER", "off");
    command.envs(env.iter().copied());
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
    let out = calls.iter().enumerate().map(|(i, args)| call(i as u64 + 2, "find", args.clone())).collect();
    drop(stdin);
    child.wait().unwrap();
    out
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

const LOGIN: &str = r##"<!doctype html><button>Cancel</button><button>Login</button><a href="#h">Help centre</a><button>Log in</button>"##;

#[test]
fn log_in_finds_the_login_button() {
    let r = finds(r##"<!doctype html><a href="#h">Help centre</a><button>Cancel</button><button>Login</button>"##, &[], &[json!({"query": "log in"})]);
    let reply = text(&r[0]);
    assert!(reply.lines().nth(1).unwrap().contains("Login"), "{reply}");
    assert!(reply.lines().next().unwrap().contains("match_status=supported"), "{reply}");
    assert_eq!(r[0]["structuredContent"]["match_status"], "supported", "{}", r[0]);
    assert!(r[0]["structuredContent"]["top_score"].as_f64().unwrap() > 0.0);
}

#[test]
fn sign_in_finds_the_log_in_button() {
    let r = finds(
        r##"<!doctype html><a href="#h">Help centre</a><button>Cancel</button><button>Log in</button>"##,
        &[],
        &[json!({"query": "sign in"}), json!({"role": "button", "query": "Sign-in"})],
    );
    for r in r {
        assert!(text(&r).lines().nth(1).unwrap().contains("Log in"), "{r}");
        assert_eq!(r["structuredContent"]["match_status"], "supported", "{r}");
    }
}

#[test]
fn stems_and_synonyms_fold_to_one_word() {
    let r = finds(
        r##"<!doctype html><button>Dismiss</button><button>Create account</button><a href="#n">Next page</a><button>Send</button>"##,
        &[],
        &[json!({"query": "register"}), json!({"query": "close"}), json!({"query": "more"}), json!({"role": "button", "query": "save"})],
    );
    for (r, want) in r.iter().zip(["Create account", "Dismiss", "Next page", "Send"]) {
        assert!(text(r).lines().nth(1).unwrap().contains(want), "{want}: {r}");
        assert_eq!(r["structuredContent"]["match_status"], "supported", "{want}: {r}");
    }
}

#[test]
fn tied_save_in_two_forms_is_ambiguous_and_names_both_forms() {
    let r = finds(
        r##"<!doctype html><form aria-label="Billing"><button>Save</button></form><form aria-label="Shipping"><button>Save</button></form>"##,
        &[],
        &[json!({"role": "button", "query": "Save"})],
    );
    let reply = text(&r[0]);
    assert!(reply.lines().next().unwrap().contains("match_status=ambiguous"), "{reply}");
    assert!(reply.contains("Billing") && reply.contains("Shipping"), "{reply}");
    let s = &r[0]["structuredContent"];
    assert_eq!(s["match_status"], "ambiguous", "{}", r[0]);
    let all = s["candidates"].to_string();
    assert!(all.contains("Billing") && all.contains("Shipping"), "{all}");
}

#[test]
fn no_name_overlap_is_insufficient_evidence() {
    let r = finds(LOGIN, &[], &[json!({"role": "button", "query": "checkout"}), json!({"role": "link", "name": "nothing here", "query": "x"})]);
    assert_eq!(r[0]["structuredContent"]["match_status"], "insufficient_evidence", "{}", r[0]);
    assert!(text(&r[0]).lines().next().unwrap().contains("match_status=insufficient_evidence"), "{}", r[0]);
    assert_eq!(r[1]["structuredContent"]["match_status"], "insufficient_evidence", "{}", r[1]);
}

#[test]
fn plain_find_has_no_match_status() {
    let r = finds(LOGIN, &[], &[json!({"role": "button"})]);
    assert!(!text(&r[0]).contains("match_status"), "{}", r[0]);
    assert!(r[0]["structuredContent"].is_null(), "{}", r[0]);
}

#[test]
fn features_show_only_with_the_debug_variable() {
    let page = r##"<!doctype html><div role="group">Red Atlas <button>Reserve</button></div><div role="group">Blue Atlas <button>Reserve</button></div>"##;
    let args = [json!({"role": "button", "query": "Reserve Red Atlas"})];
    let off = finds(page, &[], &args);
    assert!(off[0]["structuredContent"].get("features").is_none(), "{}", off[0]);
    let on = finds(page, &[("BARE_FIND_DEBUG", "1")], &args);
    let f = &on[0]["structuredContent"]["features"];
    for key in ["role_overlap", "name_overlap", "context_overlap", "margin", "tied_best", "candidates", "coverage", "exact_name", "extra_words"] {
        assert!(f.get(key).is_some_and(|v| v.is_number()), "{key}: {}", on[0]);
    }
    assert_eq!(f["candidates"], 2);
    assert_eq!(f["tied_best"], 1);
    assert_eq!(on[0]["structuredContent"]["match_status"], "supported");
}

#[test]
fn a_lone_row_that_lacks_a_query_word_is_ambiguous() {
    let r = finds(
        r##"<!doctype html><div role="group">Blue Atlas <button>Reserve</button></div>"##,
        &[],
        &[json!({"role": "button", "query": "Reserve Red Atlas"}), json!({"role": "button", "query": "Reserve Blue Atlas"})],
    );
    assert_eq!(r[0]["structuredContent"]["match_status"], "ambiguous", "{}", r[0]);
    assert_eq!(r[1]["structuredContent"]["match_status"], "supported", "{}", r[1]);
}

#[test]
fn a_match_that_lacks_two_of_five_words_is_ambiguous_and_a_full_one_is_supported() {
    let page = r##"<!doctype html><div role="group">Red Atlas <button>Reserve</button></div><div role="group">Blue Atlas <button>Reserve</button></div><div role="group">Red Lantern <button>Reserve</button></div>"##;
    let r = finds(page, &[], &[json!({"role": "button", "query": "Reserve Red Atlas"}), json!({"role": "button", "query": "Reserve Red Atlas Annex Deluxe"})]);
    assert_eq!(r[0]["structuredContent"]["match_status"], "supported", "{}", r[0]);
    assert_eq!(r[1]["structuredContent"]["match_status"], "ambiguous", "{}", r[1]);
}

#[test]
fn the_model_runs_in_shadow_and_never_changes_match_status() {
    let page = r##"<!doctype html><div role="group">Red Atlas <button>Reserve</button></div><div role="group">Red Atlas Annex <button>Reserve</button></div>"##;
    let args = [json!({"role": "button", "query": "Reserve Red Atlas"})];
    let on = finds(page, &[("BARE_FIND_DEBUG", "1")], &args);
    let s = &on[0]["structuredContent"];
    assert_eq!(s["shadow"]["rule"], s["match_status"], "{}", on[0]);
    assert!(s["shadow"]["model"].is_string() && s["shadow"]["score"].is_number(), "{}", on[0]);
    assert_eq!(s["features"]["bins"].as_array().unwrap().len(), 9, "{}", on[0]);
    let plain = finds(page, &[], &args);
    assert_eq!(plain[0]["structuredContent"]["match_status"], s["match_status"], "{}", plain[0]);
    assert!(plain[0]["structuredContent"].get("shadow").is_none(), "{}", plain[0]);
    let off = finds(page, &[("BARE_FIND_DEBUG", "1"), ("BARE_FIND_MODEL", "off")], &args);
    assert!(off[0]["structuredContent"].get("shadow").is_none(), "{}", off[0]);
    assert_eq!(off[0]["structuredContent"]["match_status"], s["match_status"], "{}", off[0]);
}
