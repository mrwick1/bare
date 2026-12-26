//! The rules that protect a shared login: no `default` for a saved state, no replace or clear while another session uses the profile, the
//! `profiles` tool, and the receipt of `open`.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    fn start(data: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("BARE_DATA_DIR", data).env("BARE_MCP_TOOLS", "all").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, input, output, id: 0 }
    }
    fn try_call(&mut self, name: &str, arguments: Value) -> (String, bool) {
        self.id += 1;
        writeln!(self.input, "{}", json!({"jsonrpc":"2.0", "id":self.id, "method":"tools/call", "params":{"name":name,"arguments":arguments}})).unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], self.id, "{reply}");
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
    }
    fn call(&mut self, name: &str, arguments: Value) -> String {
        let (text, err) = self.try_call(name, arguments);
        assert!(!err, "{name}: {text}");
        text
    }
    fn open(&mut self, session: &str, url: &str, extra: Value) -> (String, bool) {
        let mut a = json!({"url": url, "session": session, "timeout_ms": 3000});
        a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        self.try_call("open", a)
    }
}
impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

/// `/` is a page with a login button, `/set` sets a cookie with a name and a value that must never show in `profiles`.
fn site() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                use std::io::Read;
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let set = if head.starts_with("GET /set") { "Set-Cookie: sessiontok=s3cr3t-value-77; Path=/; Max-Age=3600\r\n" } else { "" };
                let body = r#"<!doctype html><title>Login</title><button onclick="localStorage.setItem('in','yes'); location.reload()">Sign in</button><button id=tab onclick="open('/')">Tab</button>
                    <script>if (localStorage.getItem('in')) document.body.innerHTML = '<h1>Welcome</h1>';</script>"#;
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n{set}\r\n{body}", body.len()).as_bytes());
            });
        }
    });
    origin
}

fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bare-rules-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ensure_args(url: &str, extra: Value) -> Value {
    let mut a = json!({"name": "account", "url": url, "timeout_ms": 3000, "check": "expect text=\"Welcome\" visible", "login": "click role=button name=\"Sign in\""});
    a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    a
}

#[test]
fn open_with_state_and_no_profile_is_in_memory_and_never_makes_default() {
    let (url, dir) = (site(), data_dir("state"));
    let mut s = Server::start(&dir);
    let (r, err) = s.open("a", &url, json!({"profile_mode": "memory"}));
    assert!(!err, "{r}");
    s.call("save_state", json!({"name": "saved", "session": "a"}));
    let (r, err) = s.open("b", &url, json!({"state": "saved"}));
    assert!(!err && r.contains("profile memory"), "{r}");
    assert!(!dir.join("profiles").join("default").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ensure_session_with_no_profile_is_in_memory_and_never_makes_default() {
    let (url, dir) = (site(), data_dir("ensure"));
    let mut s = Server::start(&dir);
    let r = s.call("ensure_session", ensure_args(&url, json!({})));
    assert!(r.contains("created"), "{r}");
    assert!(!dir.join("profiles").join("default").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_state_on_a_profile_another_session_uses_is_refused_and_names_memory() {
    let (url, dir) = (site(), data_dir("replace"));
    let mut s = Server::start(&dir);
    let (r, err) = s.open("a", &url, json!({"profile": "work"}));
    assert!(!err, "{r}");
    s.call("save_state", json!({"name": "saved", "session": "a"}));
    let (r, err) = s.open("b", &url, json!({"profile": "work", "state": "saved"}));
    assert!(err && r.contains("another session uses") && r.contains("profile_mode=memory"), "{r}");
    // A plain open still joins.
    let (r, err) = s.open("c", &url, json!({"profile": "work"}));
    assert!(!err, "{r}");
    // Alone, it works as before.
    s.call("close", json!({"session": "a"}));
    s.call("close", json!({"session": "c"}));
    let (r, err) = s.open("b", &url, json!({"profile": "work", "state": "saved"}));
    assert!(!err, "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clearing_local_or_cookies_is_refused_while_another_session_uses_the_profile() {
    let (url, dir) = (site(), data_dir("clear"));
    let mut s = Server::start(&dir);
    s.open("a", &url, json!({"profile": "work"}));
    s.open("b", &url, json!({"profile": "work"}));
    for area in ["local", "cookies"] {
        let (r, err) = s.try_call("storage", json!({"session": "a", "area": area, "action": "clear"}));
        assert!(err && r.contains("another session uses") && r.contains("profile_mode=memory"), "{area}: {r}");
    }
    // The session area is the page's own: always allowed. A read and a set work too.
    s.call("storage", json!({"session": "a", "area": "session", "action": "clear"}));
    s.call("storage", json!({"session": "a", "area": "local", "action": "set", "key": "k", "value": "v"}));
    s.call("close", json!({"session": "b"}));
    s.call("storage", json!({"session": "a", "area": "local", "action": "clear"}));
    s.call("storage", json!({"session": "a", "area": "cookies", "action": "clear"}));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A tab that the page opened uses the profile with its opener: the two are one use, which ends with the last of them.
#[test]
fn a_tab_holds_the_profile_of_its_opener() {
    let (url, dir) = (site(), data_dir("tab"));
    let mut s = Server::start(&dir);
    s.open("a", &url, json!({"profile": "work"}));
    let r = s.call("act", json!({"session": "a", "op": "click", "loc": "css=\"#tab\"", "snapshot": false}));
    assert!(r.contains("opened tab: a~2"), "{r}");
    s.open("b", &url, json!({"profile": "work"}));
    let (r, err) = s.try_call("storage", json!({"session": "a~2", "area": "cookies", "action": "clear"}));
    assert!(err && r.contains("another session uses"), "{r}");
    s.call("close", json!({"session": "b"}));
    s.call("storage", json!({"session": "a~2", "area": "cookies", "action": "clear"}));
    s.call("close", json!({"session": "a"}));
    let r = s.call("profiles", json!({}));
    assert!(r.contains("sessions here: 1"), "{r}");
    let r = s.call("close", json!({"session": "a~2"}));
    assert!(r.contains("profile work"), "{r}");
    assert!(s.call("profiles", json!({})).contains("sessions here: 0"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn profiles_lists_sites_use_and_errors_and_never_a_cookie_name_or_value() {
    let (url, dir) = (site(), data_dir("list"));
    let mut s = Server::start(&dir);
    assert_eq!(s.call("profiles", json!({})), "no profiles");
    s.open("a", &format!("{url}/set"), json!({"profile": "work"}));
    s.open("b", &url, json!({"profile": "work"}));
    // A damaged profile, an empty directory, and a profile that another process holds.
    let broken = dir.join("profiles").join("broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("cookies.bin"), b"not a profile file").unwrap();
    let empty = dir.join("profiles").join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let mut other = Server::start(&dir);
    other.open("x", &url, json!({"profile": "held"}));
    let r = s.call("profiles", json!({}));
    assert!(r.contains("work: sites 127.0.0.1; last use") && r.contains("sessions here: 2"), "{r}");
    assert!(r.contains("broken: error:") && r.contains("damaged"), "{r}");
    assert!(r.contains("empty: no sites with a cookie") && r.contains("held:"), "{r}");
    assert!(r.contains("not proof of a valid login"), "{r}");
    assert!(!r.contains("s3cr3t-value-77") && !r.contains("sessiontok"), "{r}");
    // It made nothing: no lock file in a profile that nobody opened, no default.
    assert!(!empty.join("profile.lock").exists() && !dir.join("profiles").join("default").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_receipt_of_open_says_new_or_shared_and_close_stays_plain() {
    let (url, dir) = (site(), data_dir("receipt"));
    let mut s = Server::start(&dir);
    let (r, _) = s.open("a", &url, json!({"profile": "fresh"}));
    assert!(r.contains("profile fresh (new, empty)"), "{r}");
    let (r, _) = s.open("b", &url, json!({"profile": "fresh"}));
    assert!(r.contains("profile fresh (shared with 1 session)"), "{r}");
    let (r, _) = s.open("c", &url, json!({"profile": "fresh"}));
    assert!(r.contains("(shared with 2 sessions)"), "{r}");
    let r = s.call("close", json!({"session": "c"}));
    assert!(r.starts_with("closed c") && r.contains("profile fresh)") && !r.contains("shared"), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}
