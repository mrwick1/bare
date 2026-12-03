//! The text of the six core tools stays short. Some hosts load every tool text into the agent's context, so each character costs.
//! offstage adds a `screen` argument (about 115 characters) to each of them, and its limit is 14200 for the six and 3300 for act (2900 before the frame and on_nav arguments). The limit rose from 11300 to 13500 for since, profile_mode, report, link folding, iframe frame arguments, on_nav and the find query, with room for one more argument. Cut text before you raise it again.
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
fn the_six_core_tools_fit_the_text_budget() {
    let tools = tools();
    let core: Vec<&Value> = ["open", "snapshot", "find", "act", "step", "close"].iter().map(|n| tools.iter().find(|t| t["name"] == *n).unwrap_or_else(|| panic!("no tool {n}"))).collect();
    let total: usize = core.iter().map(|t| size(t)).sum();
    assert!(total <= 13500, "the six core tools are {total} characters; the limit is 13500");
    let act = size(core[3]);
    assert!(act <= 3200, "act is {act} characters; the limit is 3200");
}
