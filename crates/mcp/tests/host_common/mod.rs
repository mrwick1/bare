//! Real `bare-mcp` processes with the host on. Each test has a private data folder and runtime folder under a temp folder, so it never
//! touches `~/.local/share/bare`, the real `$XDG_RUNTIME_DIR/bare`, the installed `bare-mcp` or the host of another agent.
//! The `Env` stops the host of its own folder at the end, also when the test fails.
#![allow(dead_code)]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

pub struct Env {
    pub root: PathBuf,
    pub data: PathBuf,
    pub xdg: PathBuf,
    pub idle_ms: u64,
}

impl Env {
    pub fn new(name: &str) -> Env {
        let root = std::env::temp_dir().join(format!("bare-host-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        let (data, xdg) = (root.join("data"), root.join("x"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&xdg).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&xdg, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Env { root, data, xdg, idle_ms: 600 }
    }

    /// A `bare-mcp` command with the host on and this folder. `current_dir` is the working folder of the agent.
    pub fn with_idle(mut self, ms: u64) -> Env {
        self.idle_ms = ms;
        self
    }

    pub fn command(&self, cwd: Option<&Path>) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_bare-mcp"));
        for (k, _) in std::env::vars() {
            if k.starts_with("BARE_") {
                c.env_remove(k);
            }
        }
        // `systemd-run --user` finds the user manager through the bus of the real runtime folder.
        let real = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
        c.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={real}/bus"))
            .env("BARE_MCP_HOST", "1")
            .env("BARE_DATA_DIR", &self.data)
            .env("XDG_RUNTIME_DIR", &self.xdg)
            .env("BARE_MCP_HOST_IDLE_MS", self.idle_ms.to_string())
            .env("BARE_MCP_TOOLS", "all")
            .env("BARE_MCP_HOST_SYSTEMD_XDG", std::env::var_os("BARE_MCP_HOST_SYSTEMD_XDG").or_else(|| std::env::var_os("XDG_RUNTIME_DIR")).unwrap_or_default());
        if let Some(d) = cwd {
            c.current_dir(d);
        }
        c
    }

    pub fn client(&self, cwd: Option<&Path>) -> Client {
        Client::from(self.command(cwd))
    }

    /// The host processes of this folder: `bare-mcp --host` with this `XDG_RUNTIME_DIR`.
    pub fn host_pids(&self) -> Vec<u32> {
        let want = format!("XDG_RUNTIME_DIR={}", self.xdg.display());
        let mut out = Vec::new();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            let Ok(cmd) = std::fs::read(e.path().join("cmdline")) else { continue };
            let args: Vec<&[u8]> = cmd.split(|&b| b == 0).filter(|a| !a.is_empty()).collect();
            if args.len() != 2 || args[1] != b"--host" || !args[0].ends_with(b"bare-mcp") {
                continue;
            }
            let Ok(env) = std::fs::read(e.path().join("environ")) else { continue };
            if env.split(|&b| b == 0).any(|v| v == want.as_bytes()) {
                out.push(pid);
            }
        }
        out
    }

    pub fn socket_dir(&self) -> PathBuf {
        self.xdg.join("bare")
    }

    /// The unit names of the host(s) of this folder: `bare-host-<name of the socket>`.
    fn units(&self) -> Vec<String> {
        std::fs::read_dir(self.socket_dir()).into_iter().flatten().flatten().filter_map(|e| {
            let p = e.path();
            (p.extension()? == "lock").then(|| format!("bare-host-{}.service", p.file_stem().unwrap().to_string_lossy()))
        }).collect()
    }

    pub fn lock_pid(&self) -> Option<u32> {
        let dir = std::fs::read_dir(self.socket_dir()).ok()?;
        dir.flatten().find(|e| e.path().extension().is_some_and(|x| x == "lock")).and_then(|e| std::fs::read_to_string(e.path()).ok()?.trim().parse().ok())
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for u in self.units() {
            let _ = Command::new("systemctl").args(["--user", "stop", &u]).output();
            let _ = Command::new("systemctl").args(["--user", "reset-failed", &u]).output();
        }
        for pid in self.host_pids() {
            let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
}

/// One agent: a `bare-mcp` process that speaks JSON-RPC on its stdin and stdout.
pub struct Client {
    pub child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl From<Command> for Client {
    fn from(mut c: Command) -> Client {
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Client { child, input, output, id: 0 }
    }
}

impl Client {
    pub fn raw(&mut self, v: Value) -> Value {
        writeln!(self.input, "{v}").unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(!line.is_empty(), "the client closed its output");
        serde_json::from_str(&line).unwrap()
    }

    pub fn initialize(&mut self) -> Value {
        self.raw(json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}))
    }

    /// A call with a request id of the test (the same id in two clients is fine).
    pub fn call_id(&mut self, id: u64, name: &str, arguments: Value) -> (String, bool) {
        let reply = self.raw(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}}));
        assert_eq!(reply["id"], id, "{reply}");
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
    }

    /// Write a call and do not wait for the reply: `reply` reads it.
    pub fn send_call(&mut self, id: u64, name: &str, arguments: Value) {
        writeln!(self.input, "{}", json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}})).unwrap();
    }

    /// The next line of the client, as a call result: its text and whether it is an error.
    pub fn reply(&mut self) -> (u64, String, bool) {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(!line.is_empty(), "the client closed its output");
        let v: Value = serde_json::from_str(&line).unwrap();
        (v["id"].as_u64().unwrap_or(0), v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), v["result"]["isError"] == true)
    }

    pub fn try_call(&mut self, name: &str, arguments: Value) -> (String, bool) {
        self.id += 1;
        self.call_id(self.id, name, arguments)
    }

    pub fn call(&mut self, name: &str, arguments: Value) -> String {
        let (t, err) = self.try_call(name, arguments);
        assert!(!err, "{name}: {t}");
        t
    }

    pub fn open(&mut self, session: &str, profile: Option<&str>, url: &str) -> String {
        let mut a = json!({"url": url, "session": session, "timeout_ms": 5000});
        match profile {
            Some(p) => a["profile"] = json!(p),
            None => a["profile_mode"] = json!("memory"),
        }
        self.call("open", a)
    }

    pub fn eval(&mut self, session: &str, js: &str) -> String {
        self.call("eval", json!({"session": session, "js": js}))
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A site with `/set?v=X` (sets the cookie `c=X`), `/echo` (shows and records the `Cookie` header), `/private` (a reply that a private
/// cache may keep, with the number of requests that reached the server) and `/page` (a download link and a file input).
pub struct Site {
    pub origin: String,
    pub cookies: Arc<Mutex<Vec<String>>>,
    pub private_hits: Arc<Mutex<u32>>,
}

pub fn site() -> Site {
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
                        if let Some(at) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                            break at + 4;
                        }
                        match s.read(&mut piece) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => seen.extend_from_slice(&piece[..n]),
                        }
                    };
                    let head = String::from_utf8_lossy(&seen[..end]).to_string();
                    seen.drain(..end);
                    let target = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let cookie = head.lines().find_map(|l| l.strip_prefix("Cookie: ").or_else(|| l.strip_prefix("cookie: "))).unwrap_or("").to_string();
                    let (mut extra, mut kind) = (String::new(), "text/html");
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
                    } else if target == "/file" {
                        extra = "Content-Disposition: attachment; filename=\"got.txt\"\r\n".into();
                        kind = "text/plain";
                        "from the site".into()
                    } else if target == "/page" {
                        "<!doctype html><title>page</title><a id=get href=\"/file\">Get</a> <input type=file id=f>".into()
                    } else {
                        "<!doctype html><p>x</p>".into()
                    };
                    let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{extra}\r\n{body}", body.len());
                    if s.write_all(reply.as_bytes()).is_err() {
                        return;
                    }
                }
            });
        }
    });
    Site { origin, cookies, private_hits: hits }
}

/// `kill -9` of a process that the test started.
pub fn kill9(pid: u32) {
    let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while alive(pid) && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
