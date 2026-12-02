#[path = "../../drive/tests/common/mod.rs"]
mod common;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Server {
    fn start() -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Server { child, stdin, stdout, id: 0 }
    }

    /// The whole result of a tool call, and the id check of the reply.
    fn call(&mut self, name: &str, args: Value) -> Value {
        self.id += 1;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": self.id, "method": "tools/call", "params": {"name": name, "arguments": args}})).unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id, "{line}");
        reply["result"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn page(_: &str, path: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let html = if path == "/next" {
        "<!doctype html><title>Next</title><h1>Next</h1>"
    } else {
        "<!doctype html><title>Editor</title>
        <form aria-label='Billing'><button type='button'>Save</button></form>
        <form aria-label='Billing extra'><button type='button'>Save</button></form>
        <section aria-label='Settings'><button>Save</button></section>
        <table><tr aria-label='Invoice 42'><td><button>Save</button></td></tr></table>
        <div role='dialog' aria-label='Details'><button>Save</button></div>
        <div role='dialog' aria-label='Details' hidden><button>Save</button></div>
        <div id='choices'></div>
        <button id='apply'>Apply</button><p id='result'>Idle</p>
        <a href='/next'>Next</a>
        <script>
        for (let i=0; i<7; i++) {
            const group = document.createElement('div');
            group.setAttribute('role', 'region');
            group.setAttribute('aria-label', 'Duplicate');
            group.innerHTML = '<button>Save</button>';
            document.getElementById('choices').appendChild(group);
        }
        let clicks = 0;
        document.getElementById('apply').onclick = () => {
            clicks++;
            setTimeout(() => {
                document.getElementById('result').textContent = 'Saved ' + clicks;
                document.getElementById('apply').setAttribute('aria-pressed', 'true');
            }, 25);
        };
        </script>"
    };
    (200, "text/html", html.as_bytes().to_vec())
}

fn open() -> Server {
    let mut s = Server::start();
    let r = s.call("open", json!({"url": common::serve_route(page), "timeout_ms": 700, "snapshot": true, "on_nav": "outline"}));
    assert_ne!(r["isError"], true, "{r}");
    s
}

fn receipt(r: &Value) -> &str {
    r["content"][0]["text"].as_str().unwrap()
}

#[test]
fn semantic_and_ref_scopes_filter_before_ranking() {
    let mut s = open();
    for (role, name) in [("form", "Billing"), ("row", "Invoice 42"), ("dialog", "Details"), ("region", "Settings")] {
        let r = s.call("find", json!({"role": "button", "name": "Save", "scope": {"role": role, "name": name}, "query": "Save"}));
        assert_ne!(r["isError"], true, "{r}");
        assert!(receipt(&r).contains("1 match(es)"), "{r}");
    }
    let r = s.call("find", json!({"css": "form[aria-label='Billing']"}));
    let reference = receipt(&r).split_once("[e").unwrap().1.split_once(']').unwrap().0;
    let scope = json!({"ref": format!("e{reference}")});
    let r = s.call("find", json!({"css": "button", "scope": scope}));
    assert!(receipt(&r).contains("1 match(es)"), "{r}");
    let r = s.call("find", json!({"role": "button", "css": "section", "scope": scope}));
    assert!(receipt(&r).contains("0 match(es)"), "{r}");
    let r = s.call("find", json!({"role": "button", "scope": {"role": "form", "name": "Bill"}}));
    assert_eq!(r["structuredContent"]["failure"]["code"], "scope_not_found", "{r}");
    let r = s.call("act", json!({"op": "click", "loc": "text=\"Next\""}));
    assert_eq!(r["structuredContent"]["page_changes"]["reset"], "document_changed", "{r}");
    let r = s.call("find", json!({"role": "button", "scope": scope}));
    assert_eq!(r["structuredContent"]["failure"]["code"], "stale_ref", "{r}");
}

#[test]
fn ambiguous_scope_returns_stable_usable_choices() {
    let mut s = open();
    let args = json!({"role": "button", "scope": {"role": "region", "name": "Duplicate"}});
    let first = s.call("find", args.clone());
    let second = s.call("find", args);
    let f = &first["structuredContent"]["failure"];
    assert_eq!(f["code"], "ambiguous_scope", "{first}");
    assert_eq!(f["next_action"], "refine_target", "{first}");
    assert_eq!(f["input_dispatched"], "no", "{first}");
    let refs = f["scope_refs"].as_array().unwrap();
    assert_eq!(refs.len(), 5, "{first}");
    assert_eq!(f["scope_refs"], second["structuredContent"]["failure"]["scope_refs"]);
    for reference in refs {
        let r = s.call("find", json!({"role": "button", "scope": {"ref": reference}}));
        assert!(receipt(&r).contains("1 match(es)"), "{r}");
    }
}

#[test]
fn failed_expect_reports_delayed_changes_after_one_dispatch() {
    let mut s = open();
    let r = s.call("act", json!({"op": "click", "loc": "css=\"#apply\"", "expect": "expect title=\"Wrong\""}));
    assert_eq!(r["isError"], true, "{r}");
    let status = &r["structuredContent"];
    assert_eq!(status["action_status"], "completed", "{r}");
    assert_eq!(status["verification"], "failed", "{r}");
    assert_eq!(status["next_action"], "inspect_page", "{r}");
    assert_eq!(status["page_changes"]["changed_refs"].as_array().unwrap().len(), 1, "{r}");
    assert!(status["page_changes"]["text_changes"].as_u64().unwrap() >= 1, "{r}");
    assert!(receipt(&r).contains("text: \"Saved 1\""), "{r}");
    assert_eq!(serde_json::from_str::<Value>(r["content"][1]["text"].as_str().unwrap()).unwrap(), *status);
    let r = s.call("act", json!({"op": "wait", "loc": "css=\"#apply\"", "text": "visible", "snapshot": false}));
    assert_ne!(r["isError"], true, "{r}");
    assert!(r["structuredContent"].get("page_changes").is_none(), "{r}");
}
