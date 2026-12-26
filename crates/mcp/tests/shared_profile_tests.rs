//! Sessions of one server share one disk profile: what one writes the other sees at once, and the files hold the last state of both.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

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
    fn open(&mut self, session: &str, profile: &str, url: &str) {
        self.call("open", json!({"url": url, "session": session, "profile": profile, "timeout_ms": 3000}));
    }
    fn eval(&mut self, session: &str, js: &str) -> String { self.call("eval", json!({"session": session, "js": js})) }
}
impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

/// A server of three paths: `/set?v=X` sets the cookie `c=X`, `/echo` shows and records the `Cookie` header, `/private` gives a reply
/// that a private cache may keep, with the number of requests that reached the server.
struct Site { origin: String, cookies: Arc<Mutex<Vec<String>>>, private_hits: Arc<Mutex<u32>> }
fn site() -> Site {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let (cookies, hits) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(0u32)));
    let (c, h) = (cookies.clone(), hits.clone());
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let (c, h) = (c.clone(), h.clone());
            std::thread::spawn(move || {
                let mut seen = Vec::new();
                let mut piece = [0u8; 4096];
                loop {
                    let end = loop {
                        if let Some(at) = seen.windows(4).position(|w| w == b"\r\n\r\n") { break at + 4; }
                        match s.read(&mut piece) { Ok(0) | Err(_) => return, Ok(n) => seen.extend_from_slice(&piece[..n]) }
                    };
                    let head = String::from_utf8_lossy(&seen[..end]).to_string();
                    seen.drain(..end);
                    let target = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let cookie = head.lines().find_map(|l| l.strip_prefix("Cookie: ").or_else(|| l.strip_prefix("cookie: "))).unwrap_or("").to_string();
                    let mut extra = String::new();
                    let body = if let Some(v) = target.strip_prefix("/set?v=") {
                        extra = format!("Set-Cookie: c={v}; Path=/; Max-Age=3600\r\n");
                        format!("<!doctype html><p>set {v}</p>")
                    } else if target == "/echo" {
                        c.lock().unwrap().push(cookie.clone());
                        format!("<!doctype html><p>cookie[{cookie}]</p>")
                    } else if target == "/private" {
                        extra = "Cache-Control: private, max-age=3600\r\n".into();
                        let mut n = h.lock().unwrap();
                        *n += 1;
                        format!("<!doctype html><p>hit {n}</p>")
                    } else {
                        "<!doctype html><p>x</p>".into()
                    };
                    let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n{extra}\r\n{body}", body.len());
                    if s.write_all(reply.as_bytes()).is_err() { return; }
                }
            });
        }
    });
    Site { origin, cookies, private_hits: hits }
}

fn data_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bare-shared-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The `Cookie` header that a fresh visit of `/echo` sends in `session`.
fn echoed(server: &mut Server, site: &Site, session: &str, profile: &str) -> String {
    server.open(session, profile, &format!("{}/echo", site.origin));
    site.cookies.lock().unwrap().last().cloned().unwrap_or_default()
}

#[test]
fn two_sessions_see_each_others_cookie_and_local_storage_at_once() {
    let (site, dir) = (site(), data_dir("see"));
    let mut s = Server::start(&dir);
    s.open("a", "work", &format!("{}/set?v=one", site.origin));
    s.open("b", "work", &format!("{}/set?v=two", site.origin));
    s.eval("a", "localStorage.setItem('k', 'from-a')");
    assert!(s.eval("b", "localStorage.getItem('k')").contains("from-a"));
    s.eval("b", "localStorage.setItem('k2', 'from-b')");
    assert!(s.eval("a", "localStorage.getItem('k2')").contains("from-b"));
    // The cookie that b replaced is the one a sends next.
    assert!(s.eval("a", "document.cookie").contains("c=two"));
    assert_eq!(echoed(&mut s, &site, "a", "work"), "c=two");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_last_session_to_change_a_cookie_wins_after_the_other_closed() {
    let (site, dir) = (site(), data_dir("last"));
    let mut s = Server::start(&dir);
    s.open("a", "work", &format!("{}/set?v=one", site.origin));
    s.open("b", "work", &format!("{}/set?v=one", site.origin));
    s.call("close", json!({"session": "a"}));
    s.open("b", "work", &format!("{}/set?v=final", site.origin));
    s.call("close", json!({"session": "b"}));
    let mut next = Server::start(&dir);
    drop(s);
    assert_eq!(echoed(&mut next, &site, "c", "work"), "c=final");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_threads_change_different_things_and_nothing_is_lost_after_reopen() {
    let (site, dir) = (site(), data_dir("threads"));
    let s = Arc::new(Mutex::new(Server::start(&dir)));
    for name in ["a", "b"] { s.lock().unwrap().open(name, "work", &format!("{}/", site.origin)); }
    let threads: Vec<_> = ["a", "b"].into_iter().map(|name| {
        let s = s.clone();
        std::thread::spawn(move || {
            for i in 0..15 {
                let mut s = s.lock().unwrap();
                s.eval(name, &format!("localStorage.setItem('{name}{i}', '{i}'); document.cookie = '{name}{i}={i}; Path=/; Max-Age=3600'"));
            }
        })
    }).collect();
    for t in threads { t.join().unwrap(); }
    s.lock().unwrap().call("close", json!({"session": "a"}));
    s.lock().unwrap().call("close", json!({"session": "b"}));
    drop(s);
    let mut next = Server::start(&dir);
    next.open("c", "work", &format!("{}/", site.origin));
    let (ls, ck) = (next.eval("c", "Object.keys(localStorage).length"), next.eval("c", "document.cookie.split('; ').length"));
    assert!(ls.contains("30"), "local storage items: {ls}");
    assert!(ck.contains("30"), "cookies: {ck}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_change_is_on_disk_after_a_kill_nine() {
    let (site, dir) = (site(), data_dir("kill"));
    let mut s = Server::start(&dir);
    s.open("a", "work", &format!("{}/set?v=one", site.origin));
    s.open("b", "work", &format!("{}/set?v=survivor", site.origin));
    s.eval("a", "localStorage.setItem('k', 'kept')");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let _ = s.child.kill();
    let _ = s.child.wait();
    drop(s);
    let mut next = Server::start(&dir);
    assert_eq!(echoed(&mut next, &site, "c", "work"), "c=survivor");
    assert!(next.eval("c", "localStorage.getItem('k')").contains("kept"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_profiles_share_nothing() {
    let (site, dir) = (site(), data_dir("apart"));
    let mut s = Server::start(&dir);
    s.open("a", "one", &format!("{}/set?v=mine", site.origin));
    s.eval("a", "localStorage.setItem('k', 'mine')");
    s.open("a", "one", &format!("{}/private", site.origin));
    s.open("b", "two", &format!("{}/echo", site.origin));
    assert_eq!(site.cookies.lock().unwrap().last().unwrap(), "", "cookie crossed");
    assert!(s.eval("b", "String(localStorage.getItem('k'))").contains("null"));
    s.open("b", "two", &format!("{}/private", site.origin));
    assert_eq!(*site.private_hits.lock().unwrap(), 2, "a private reply of one profile served the other");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_second_process_on_a_held_profile_is_refused() {
    let (site, dir) = (site(), data_dir("refused"));
    let mut s = Server::start(&dir);
    s.open("a", "work", &format!("{}/", site.origin));
    s.open("b", "work", &format!("{}/", site.origin));
    let mut other = Server::start(&dir);
    let (r, err) = other.try_call("open", json!({"url": format!("{}/", site.origin), "session": "c", "profile": "work", "timeout_ms": 3000}));
    assert!(err && r.contains("in use by"), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_permission_set_in_one_session_shows_in_the_other() {
    let (site, dir) = (site(), data_dir("perm"));
    let mut s = Server::start(&dir);
    s.open("a", "work", &format!("{}/", site.origin));
    s.open("b", "work", &format!("{}/", site.origin));
    s.call("notifications", json!({"session": "a", "op": "grant"}));
    s.open("b", "work", &format!("{}/", site.origin));
    assert!(s.eval("b", "Notification.permission").contains("granted"));
    let _ = std::fs::remove_dir_all(&dir);
}
