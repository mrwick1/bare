use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// Open `html`, run one ranked find with `BARE_FIND_DUMP` set to `dump` and `BARE_FIND_RANKER` set to `ranker` (or unset), and return the reply text.
fn find(html: &str, dump: &std::path::Path, ranker: Option<&str>, args: Value) -> String {
    let url = format!("data:text/html,{}", html.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>());
    let mut command = Command::new(env!("CARGO_BIN_EXE_bare-mcp"));
    command.env_remove("BARE_RANK_MODEL").env_remove("BARE_RANK_FEEDBACK").env_remove("BARE_FIND_DEBUG").env_remove("BARE_FIND_MODEL").env_remove("BARE_FIND_RANKER");
    command.env("BARE_FIND_DUMP", dump);
    if let Some(ranker) = ranker {
        command.env("BARE_FIND_RANKER", ranker);
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut call = |id, name: &str, arguments: Value| {
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})).unwrap();
        let mut reply = String::new();
        stdout.read_line(&mut reply).unwrap();
        let value: Value = serde_json::from_str(&reply).unwrap();
        value["result"].clone()
    };
    call(1, "open", json!({"url": url, "timeout_ms": 1000}));
    let out = call(2, "find", args);
    drop(stdin);
    child.wait().unwrap();
    out["content"][0]["text"].as_str().unwrap().to_string()
}

const PAGE: &str = r##"<!doctype html><header><a data-fr="1" href="/">Acme</a><nav><a data-fr="2" href="/products">Products</a><a data-fr="3" href="/pricing">Pricing</a>
    <a data-fr="4" href="/changelog">Changelog</a><a data-fr="5" href="/login">Sign in</a></nav></header>
    <main><h1>Welcome</h1><p>Build faster with Acme.</p><button data-fr="6">Start free trial</button><a data-fr="7" href="/docs">Read the docs</a></main>
    <footer><a data-fr="8" href="/about">About us</a><a data-fr="9" href="/contact">Contact</a></footer>"##;

fn dump_lines(dump: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(dump).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

#[test]
fn the_model_ranker_picks_sign_in_for_log_into_my_account() {
    let dir = std::env::temp_dir().join(format!("bare-find-ranker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dump = dir.join("dump.jsonl");
    let _ = std::fs::remove_file(&dump);
    let reply = find(PAGE, &dump, Some("model"), json!({"query": "log into my account"}));
    let first = reply.lines().nth(1).unwrap_or_default();
    assert!(first.contains("Sign in"), "{reply}");
    let line = &dump_lines(&dump)[0];
    let cands = line["candidates"].as_array().unwrap();
    let best = cands.iter().max_by(|a, b| a["model"].as_f64().unwrap().total_cmp(&b["model"].as_f64().unwrap())).unwrap();
    assert_eq!(best["name"], "Sign in", "{line}");
    // The dump keeps the weighted score of the rule.
    assert!(best["score"].as_f64().is_some());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn without_the_variable_or_with_another_value_the_model_does_not_run() {
    let dir = std::env::temp_dir().join(format!("bare-find-ranker-off-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (i, ranker) in [None, Some("rule")].into_iter().enumerate() {
        let dump = dir.join(format!("dump{i}.jsonl"));
        find(PAGE, &dump, ranker, json!({"query": "log into my account"}));
        let line = &dump_lines(&dump)[0];
        assert!(line["candidates"].as_array().unwrap().iter().all(|c| c.get("model").is_none()), "{line}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
