//! The tool list tells an agent about every emulation field: `open` and `emulate` have the same twelve fields in the schema, and the
//! texts of `open`, `emulate` and `act` say what a new `open`, a live change and a tap do.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

const FIELDS: [&str; 12] = ["device", "color_scheme", "reduced_motion", "user_agent", "device_scale_factor", "is_mobile", "has_touch", "locale", "timezone", "geolocation", "geolocation_permission", "vitals"];

fn tools() -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("BARE_MCP_TOOLS", "all").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    writeln!(child.stdin.as_mut().unwrap(), "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    let _ = child.kill();
    let _ = child.wait();
    serde_json::from_str::<Value>(&line).unwrap()["result"]["tools"].as_array().unwrap().clone()
}

#[test]
fn open_and_emulate_list_every_emulation_field_and_the_texts_say_how_they_work() {
    let tools = tools();
    let tool = |n: &str| tools.iter().find(|t| t["name"] == n).unwrap_or_else(|| panic!("no tool {n}")).clone();
    let (open, emulate, act) = (tool("open"), tool("emulate"), tool("act"));
    for f in FIELDS {
        assert!(open["inputSchema"]["properties"].get(f).is_some(), "open has no {f}");
        assert!(emulate["inputSchema"]["properties"].get(f).is_some(), "emulate has no {f}");
        assert!(open["description"].as_str().unwrap().contains(f), "the text of open does not name {f}");
        assert!(emulate["description"].as_str().unwrap().contains(f), "the text of emulate does not name {f}");
    }
    assert!(open["description"].as_str().unwrap().contains("A new open starts a new session"));
    assert!(emulate["description"].as_str().unwrap().contains("A new open does not keep it"));
    assert!(act["description"].as_str().unwrap().contains("one tap"));
}
