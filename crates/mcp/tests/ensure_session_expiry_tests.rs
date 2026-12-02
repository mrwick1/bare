//! Recovery of saved sessions with an explicit expiry assertion.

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
    let html = match path {
        "/pending" => "<title>Pending</title><p>Try again later</p>",
        _ => r#"<title>Login</title><button onclick="localStorage.setItem('signed-in','yes'); location.reload()">Sign in</button>
            <script>if (localStorage.getItem('signed-in')) document.body.innerHTML = '<h1>Welcome</h1>';</script>"#,
    };
    (200, "text/html", html.as_bytes().to_vec())
}

fn saved_session(path: &str) -> (Server, Value) {
    let mut s = Server::start();
    let url = format!("{}{path}", common::serve_route(page));
    let r = s.call("open", json!({"url": url}));
    assert_ne!(r["isError"], true, "{r}");
    let r = s.call("save_state", json!({"name": "account"}));
    assert_ne!(r["isError"], true, "{r}");
    let args = json!({
        "name": "account", "url": url, "timeout_ms": 150,
        "check": "expect text=\"Welcome\" visible",
        "expired": "expect role=button name=\"Sign in\" visible",
        "login": "click role=button name=\"Sign in\""
    });
    (s, args)
}

#[test]
fn inconclusive_check_returns_the_original_failure_without_login() {
    let (mut s, mut args) = saved_session("/pending");
    // If login runs, this invalid step replaces the original driver's failure.
    args["login"] = json!("invalid-login-step");
    let r = s.call("ensure_session", args);
    assert_eq!(r["isError"], true, "{r}");
    let f = &r["structuredContent"]["failure"];
    assert_eq!(f["code"], "not_found", "{r}");
    assert!(r["content"][0]["text"].as_str().unwrap().contains("Welcome"), "{r}");
}

#[test]
fn confirmed_expiry_recreates_and_saves_the_checked_session() {
    let (mut s, args) = saved_session("/");
    let r = s.call("ensure_session", args.clone());
    assert_ne!(r["isError"], true, "{r}");
    let rep: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(rep["session"], "recreated", "{r}");
    let r = s.call("ensure_session", args);
    assert_ne!(r["isError"], true, "{r}");
    let rep: Value = serde_json::from_str(r["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(rep["session"], "restored", "{r}");
}

#[test]
fn invalid_expiry_is_rejected_before_replacing_the_live_page() {
    let (mut s, mut args) = saved_session("/pending");
    args["url"] = json!(format!("{}/", common::serve_route(page)));
    for invalid in [json!(null), json!(""), json!("expect js \"true\""), json!("click text=\"Sign in\"")] {
        args["expired"] = invalid;
        let r = s.call("ensure_session", args.clone());
        assert_eq!(r["structuredContent"]["failure"]["code"], "invalid_arguments", "{r}");
        let r = s.call("snapshot", json!({"mode": "all", "full": true}));
        assert!(r["content"][0]["text"].as_str().unwrap().contains("Try again later"), "{r}");
    }
}
