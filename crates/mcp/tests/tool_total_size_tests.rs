//! The text of all tools stays short. Some hosts load every tool text into the agent's context, so each character costs.
//! The total is the description and the input schema of every tool. Cut text before you raise the limit.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn tools() -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("BARE_MCP_TOOLS", "all").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    writeln!(child.stdin.as_mut().unwrap(), "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    serde_json::from_str::<Value>(&line).unwrap()["result"]["tools"].as_array().unwrap().clone()
}

/// The size of the description and the input schema of one tool, as the host receives them.
fn size(t: &Value) -> usize {
    t["description"].as_str().unwrap().len() + t["inputSchema"].to_string().len()
}

#[test]
fn all_tools_fit_the_total_text_budget() {
    let total: usize = tools().iter().map(size).sum();
    assert!(total <= 24000, "the tools are {total} characters; the limit is 24000");
}
