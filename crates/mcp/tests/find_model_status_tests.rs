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

fn status(query: &str) -> String {
    let dir = std::env::temp_dir().join(format!("bare-find-model-status-{}-{}", std::process::id(), query.len()));
    std::fs::create_dir_all(&dir).unwrap();
    let reply = find(PAGE, &dir.join("dump.jsonl"), Some("model"), json!({"query": query}));
    std::fs::remove_dir_all(&dir).unwrap();
    reply
}

/// With the model, the status comes from the probabilities (`findrank::status`), not from the margin rule of the weights.
#[test]
fn a_clear_model_pick_is_supported() {
    let reply = status("log into my account");
    assert!(reply.lines().next().unwrap().contains("match_status=supported"), "{reply}");
}

#[test]
fn a_query_with_nothing_on_the_page_is_not_supported() {
    let reply = status("download the quarterly tax form");
    assert!(!reply.lines().next().unwrap().contains("match_status=supported"), "{reply}");
}
