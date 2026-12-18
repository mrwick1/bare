//! A failed `act` does not paint the page for a failure picture: its compact reply never shows one, and on a busy machine the picture
//! took seconds after the step had ended. The JSON report of `step` (compact false) still names its picture.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// The `fail-L*.png` files under `dir`, at any depth.
fn pictures(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(pictures(&p));
        } else if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("fail-L") && n.ends_with(".png")) {
            out.push(p);
        }
    }
    out
}

#[test]
fn a_failed_act_takes_no_failure_picture() {
    let tmp = std::env::temp_dir().join(format!("bare-mcp-test-fail-picture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("TMPDIR", &tmp).env("TEMP", &tmp).env("TMP", &tmp).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut call = |id: u64, name: &str, arguments: Value| {
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})).unwrap();
        let mut reply = String::new();
        stdout.read_line(&mut reply).unwrap();
        let value: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(value["id"], id);
        value["result"].clone()
    };
    let r = call(1, "open", json!({"url": "data:text/html,<button>Go</button>", "timeout_ms": 1000}));
    assert_ne!(r["isError"], true, "{r}");
    let r = call(2, "act", json!({"op": "click", "loc": "text=\"Missing\"", "snapshot": false}));
    assert_eq!(r["isError"], true, "{r}");
    assert_eq!(pictures(&tmp), Vec::<std::path::PathBuf>::new(), "{r}");
    let r = call(3, "step", json!({"steps": "click text=\"Missing\"", "compact": false}));
    let shots = pictures(&tmp);
    assert_eq!(shots.len(), 1, "{r}");
    assert!(r.to_string().contains(&*shots[0].file_name().unwrap().to_string_lossy()), "{r}");
    drop(stdin);
    child.wait().unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
}
