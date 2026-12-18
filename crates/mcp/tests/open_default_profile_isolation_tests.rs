//! A test build (debug or release) never opens the profile `default` of the machine, also when it runs outside cargo (no BARE_DATA_DIR from `.cargo/config.toml`).
//! The server here has no BARE_DATA_DIR and a home of its own: an `open` with no profile is in memory, and no file of a profile is made.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn a_test_build_with_no_data_dir_keeps_the_machine_default_profile_untouched() {
    let home = std::env::temp_dir().join(format!("bare-mcp-default-iso-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp"))
        .env_remove("BARE_DATA_DIR")
        .envs(["HOME", "XDG_DATA_HOME", "LOCALAPPDATA", "APPDATA"].map(|k| (k, &home)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "open", "arguments": {"url": "about:blank"}}});
    writeln!(input, "{call}").unwrap();
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    let reply: Value = serde_json::from_str(&line).unwrap();
    let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
    let made: Vec<_> = walk(&home);
    let _ = std::fs::remove_dir_all(&home);
    assert!(reply["result"]["isError"] != true && !text.contains("profile default"), "{text}");
    assert!(made.iter().all(|p| !p.contains("profiles")), "{made:?}");
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().flat_map(|e| {
        let p = e.path();
        let mut v = vec![p.display().to_string()];
        if p.is_dir() {
            v.extend(walk(&p));
        }
        v
    }).collect()
}
