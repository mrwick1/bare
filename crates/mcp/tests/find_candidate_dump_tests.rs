use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// Open `html`, run one ranked find with `BARE_FIND_DUMP` set to `dump`, and return the reply.
fn find(html: &str, dump: &std::path::Path, args: Value) -> Value {
    let url = format!("data:text/html,{}", html.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>());
    let mut command = Command::new(env!("CARGO_BIN_EXE_bare-mcp"));
    command.env_remove("BARE_RANK_MODEL").env_remove("BARE_RANK_FEEDBACK").env_remove("BARE_FIND_DEBUG").env_remove("BARE_FIND_MODEL");
    command.env("BARE_FIND_DUMP", dump);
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
    out
}

#[test]
fn the_dump_holds_every_candidate_of_a_ranked_find() {
    let dir = std::env::temp_dir().join(format!("bare-find-dump-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dump = dir.join("dump.jsonl");
    let _ = std::fs::remove_file(&dump);
    let page = r##"<!doctype html><nav><a data-fr="1" href="#a">Home</a><a data-fr="2" href="#b">News</a></nav>
        <main><div role="group">Red Atlas <button data-fr="3">Reserve</button></div><button data-fr="4">Cancel</button>
        <button data-fr="5">One</button><button data-fr="6">Two</button><button data-fr="7">Three</button></main>"##;
    let reply = find(page, &dump, json!({"query": "reserve red atlas"}));
    assert!(reply["content"][0]["text"].as_str().unwrap().contains("showing top 5"), "{reply}");
    let text = std::fs::read_to_string(&dump).unwrap();
    let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 1, "{text}");
    let line = &lines[0];
    assert_eq!(line["query"], "reserve red atlas");
    let cands = line["candidates"].as_array().unwrap();
    // The group is a candidate too (`[role]`); it has no mark.
    let frs: Vec<&str> = cands.iter().map(|c| c["fr"].as_str().unwrap()).collect();
    assert_eq!(frs, ["1", "2", "", "3", "4", "5", "6", "7"], "document order: {line}");
    let reserve = &cands[3];
    assert_eq!(reserve["role"], "button");
    assert_eq!(reserve["name"], "Reserve");
    assert!(reserve["context"].as_str().unwrap().contains("Red Atlas"), "{reserve}");
    assert_eq!(reserve["features"].as_array().unwrap().len(), 3);
    assert!(reserve["score"].as_f64().unwrap() > cands[4]["score"].as_f64().unwrap());
    assert_eq!(reserve["rect"].as_array().unwrap().len(), 4);
    assert!(cands[0]["place"].as_str().unwrap().contains("navigation"), "{}", cands[0]);
    std::fs::remove_dir_all(&dir).unwrap();
}
