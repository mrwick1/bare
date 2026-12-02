//! The temp folders of the server (`crates/mcp/src/scratch.rs`): none is left after the end of input, and a folder of a dead pid goes at start.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn no_bare_mcp_folder_stays_after_the_end_of_input() {
    let tmp = std::env::temp_dir().join(format!("bare-scratch-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    // A folder of a pid that ended, with a file in it: a killed server left it.
    let mut gone = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).arg("--bad").stderr(Stdio::null()).spawn().unwrap();
    gone.wait().unwrap();
    let dead = tmp.join(format!("bare-mcp-{}-1", gone.id()));
    std::fs::create_dir_all(&dead).unwrap();
    std::fs::write(dead.join("fail-L3.png"), b"x").unwrap();
    let other = tmp.join("bare-mcp-probe-keep");
    std::fs::create_dir_all(&other).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("TMPDIR", &tmp).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |id: u64, method: &str, params: Value| {
        writeln!(stdin, "{}", json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let r: Value = serde_json::from_str(&line).unwrap();
        r["result"]["isError"] == true
    };
    ask(1, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}));
    assert!(!ask(2, "tools/call", json!({"name": "open", "arguments": {"url": "about:blank"}})));
    assert!(!ask(3, "tools/call", json!({"name": "screenshot", "arguments": {}})));
    assert!(!dead.exists(), "the folder of a dead pid stays");
    let names = |d: &std::path::Path| std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    assert!(names(&tmp).iter().any(|n| n.starts_with(&format!("bare-mcp-{}-", child.id()))), "the open session has its folders");
    drop(stdin);
    child.wait().unwrap();
    let left = names(&tmp);
    assert_eq!(left, vec!["bare-mcp-probe-keep".to_string()], "{left:?}");
    let _ = std::fs::remove_dir_all(&tmp);
}
