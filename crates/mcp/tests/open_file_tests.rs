//! `open file:///...` through the stdio server (`docs/internal/design-opaque-documents.md`, PR d1): the flag `--file-root` and the variable
//! `BARE_FILE_ROOT` turn `file:` pages on for a folder, and a file outside it is refused. With neither, the error names both.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    id: u64,
}

impl Server {
    /// A server with `args`, and `BARE_FILE_ROOT` as `env` says (`None`: not set).
    fn start(args: &[&str], env: Option<&Path>) -> Server {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_bare-mcp"));
        cmd.args(args).env_remove("BARE_FILE_ROOT").stdin(Stdio::piped()).stdout(Stdio::piped());
        if let Some(e) = env {
            cmd.env("BARE_FILE_ROOT", e);
        }
        let mut child = cmd.spawn().unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let mut s = Server { child, stdin, stdout, id: 0 };
        s.ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
        writeln!(s.stdin, "{}", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).unwrap();
        s
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        writeln!(self.stdin, "{}", json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params})).unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id, "{line}");
        reply
    }

    /// The text of the reply and whether the call was an error.
    fn tool(&mut self, name: &str, args: Value) -> (String, bool) {
        let r = self.ask("tools/call", json!({"name": name, "arguments": args}));
        (r["result"]["content"][0]["text"].as_str().unwrap().to_string(), r["result"]["isError"] == true)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A new folder with `a.html` and `sub/b.html`, and a file beside it that is outside.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bare-mcp-file-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("root/sub")).unwrap();
    std::fs::write(dir.join("root/a.html"), "<p id=p>file page</p><a href=sub/b.html>b</a>").unwrap();
    std::fs::write(dir.join("root/sub/b.html"), "<p>b</p>").unwrap();
    std::fs::write(dir.join("outside.html"), "<p>outside</p>").unwrap();
    dir.canonicalize().unwrap()
}

fn open_a(s: &mut Server, dir: &Path) {
    let (rep, error) = s.tool("open", json!({"url": format!("file://{}/root/a.html", dir.display()), "snapshot": true, "on_nav": "outline"}));
    assert!(!error && rep.contains("link \"b\"") && !rep.contains("redirected"), "{rep}");
    let (v, error) = s.tool("eval", json!({"js": "location.origin + ' ' + document.getElementById('p').textContent"}));
    assert!(!error && v == "null file page", "{v}");
}

#[test]
fn with_no_file_root_an_open_of_a_file_fails_and_names_both_settings() {
    let dir = scratch("off");
    let mut s = Server::start(&[], None);
    let (rep, error) = s.tool("open", json!({"url": format!("file://{}/root/a.html", dir.display())}));
    assert!(error && rep.contains("--file-root") && rep.contains("BARE_FILE_ROOT"), "{rep}");
}

#[test]
fn the_flag_turns_file_pages_on_for_its_folder_only() {
    let dir = scratch("flag");
    let mut s = Server::start(&["--file-root", dir.join("root").to_str().unwrap()], None);
    open_a(&mut s, &dir);
    let (rep, error) = s.tool("open", json!({"url": format!("file://{}/outside.html", dir.display())}));
    assert!(error && rep.contains("outside the file root"), "{rep}");
    let (rep, error) = s.tool("open", json!({"url": "file:///etc/hostname"}));
    assert!(error && rep.contains("outside the file root"), "{rep}");
    let (rep, error) = s.tool("open", json!({"url": format!("file://{}/root/sub", dir.display())}));
    assert!(error && rep.contains("regular file"), "{rep}");
}

#[test]
fn the_variable_turns_file_pages_on_too_and_a_bad_flag_is_a_usage_error() {
    let dir = scratch("env");
    let mut s = Server::start(&[], Some(&dir.join("root")));
    open_a(&mut s, &dir);
    let out = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).arg("--file-root").stdin(Stdio::null()).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: bare-mcp"), "{}", String::from_utf8_lossy(&out.stderr));
}
