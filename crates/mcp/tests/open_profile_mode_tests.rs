//! `open profile_mode=memory`: a clean session that reads and writes no profile.
#[path = "../../drive/tests/common/mod.rs"]
mod common;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    fn start(data: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("BARE_DATA_DIR", data).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output, id: 0 }
    }
    fn call(&mut self, name: &str, arguments: Value) -> (String, bool) {
        self.id += 1;
        writeln!(self.input, "{}", json!({"jsonrpc":"2.0", "id":self.id, "method":"tools/call", "params":{"name":name,"arguments":arguments}})).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id, "{reply}");
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
    }
    fn open(&mut self, url: &str, extra: Value) -> (String, bool) {
        let mut a = json!({"url": url, "timeout_ms": 2000});
        for (k, v) in extra.as_object().unwrap() {
            a[k] = v.clone();
        }
        self.call("open", a)
    }
    fn cookie(&mut self) -> String {
        self.call("eval", json!({"js": "document.cookie"})).0
    }
}
impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}
fn page(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let js = if target.starts_with("/set") { "document.cookie='mark=1; max-age=3600; path=/';" } else { "" };
    (200, "text/html", format!("<!doctype html><body><p>x</p><script>{js}</script></body>").into_bytes())
}
fn data_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bare-mcp-mode-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn memory_mode_ignores_a_cookie_saved_in_the_default_profile() {
    let (url, dir) = (common::serve_route(page), data_dir("read"));
    let mut s = Server::start(&dir);
    let (r, err) = s.open(&format!("{url}/set"), json!({}));
    assert!(!err, "{r}");
    assert_eq!(s.cookie(), "mark=1");
    s.call("close", json!({}));
    let (r, err) = s.open(&format!("{url}/"), json!({"profile_mode": "memory"}));
    assert!(!err && r.contains("profile memory (nothing saved)"), "{r}");
    assert_eq!(s.cookie(), "");
    s.call("close", json!({}));
    let (r, err) = s.open(&format!("{url}/"), json!({}));
    assert!(!err, "{r}");
    assert_eq!(s.cookie(), "mark=1");
    s.call("close", json!({}));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn memory_mode_writes_nothing_to_the_default_profile() {
    let (url, dir) = (common::serve_route(page), data_dir("write"));
    let mut s = Server::start(&dir);
    let (r, err) = s.open(&format!("{url}/"), json!({}));
    assert!(!err, "{r}");
    s.call("close", json!({}));
    let file = dir.join("profiles").join("default").join("cookies.bin");
    let before = std::fs::read(&file).ok();
    let (r, err) = s.open(&format!("{url}/set"), json!({"profile_mode": "memory"}));
    assert!(!err, "{r}");
    assert_eq!(s.cookie(), "mark=1");
    s.call("close", json!({}));
    assert_eq!(std::fs::read(&file).ok(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn memory_mode_with_a_profile_is_an_argument_error() {
    let (url, dir) = (common::serve_route(page), data_dir("both"));
    let mut s = Server::start(&dir);
    let (r, err) = s.open(&url, json!({"profile_mode": "memory", "profile": "work"}));
    assert!(err && r.contains("profile_mode memory takes no profile"), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_profile_mode_is_an_argument_error() {
    let (url, dir) = (common::serve_route(page), data_dir("bad"));
    let mut s = Server::start(&dir);
    let (r, err) = s.open(&url, json!({"profile_mode": "ram"}));
    assert!(err && r.contains("disk") && r.contains("memory"), "{r}");
    let (r, err) = s.open(&url, json!({"profile_mode": "disk"}));
    assert!(!err, "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}
