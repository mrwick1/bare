//! The thin client (`BARE_MCP_HOST=1`): `bare-mcp` that pipes stdin and stdout to the host (`host_server.rs`) and does nothing else. It starts
//! the host when none runs.
//!
//! One state (`Link`) under one lock holds the connection and the calls that wait for a reply. The agent never has a request that no
//! thread answers: a request that arrives is sent on the live connection, or it waits for a new one.
//! - The host dies in a call: the agent gets an error for each open `tools/call` (the input may have been sent). The client never sends a
//!   call again. An open `initialize`, `ping` or `tools/list` has no effect, so these are sent again to the new host.
//! - The next request starts a new host. The names of the sessions that ended go in its hello, so that the error says why.
//! - After 3 deaths in a minute, or when no host can be used, this process serves in its own process (`client::serve`).
use crate::client::{self, ClientOpts};
use crate::hostmode::{self, Paths};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

/// How long a client waits for a host to answer, starting one if needed.
const WAIT: Duration = Duration::from_secs(5);
/// This many deaths in `DEATH_WINDOW` and the client gives up the host.
const DEATHS: usize = 3;
const DEATH_WINDOW: Duration = Duration::from_secs(60);

/// What the thin client knows. It changes only under the lock of `Thin::link`.
#[derive(Default)]
struct Link {
    conn: Option<UnixStream>,
    /// Counts connections: a thread that finds its connection dead ends only that one.
    epoch: u64,
    /// `tools/call` requests on the connection: the id, and the tool and session of `open`, `ensure_session` and `close`.
    open: Vec<(Value, Option<(String, String)>)>,
    /// `initialize`, `ping` and `tools/list` that wait: the id and the line, to send again.
    quick: Vec<(Value, String)>,
    /// Sessions that this agent opened, and the ones that ended with a dead host.
    names: HashSet<String>,
    lost: Vec<String>,
    /// The agent saw `more_tools`: a new host starts with the full tool list.
    all_tools: bool,
    deaths: Vec<Instant>,
    /// The host stopped on purpose (`--host-stop`): this end is no death.
    stopped: bool,
    /// Own process: requests go to this channel, and the main thread serves them. `handoff` is the other end, until the main thread takes it.
    own: Option<mpsc::Sender<String>>,
    handoff: Option<(mpsc::Receiver<String>, String)>,
}

struct Thin {
    link: Mutex<Link>,
    changed: Condvar,
    paths: Paths,
    /// Held while a thread makes a new connection.
    redo: Mutex<()>,
}

impl Thin {
    fn link(&self) -> std::sync::MutexGuard<'_, Link> {
        self.link.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Serve this process through the host until the agent closes its input. `Err(why)`: the host cannot be used, and nothing has been read from
/// the agent yet, so the caller serves in its own process and tells the agent why.
pub(crate) fn run() -> Result<std::convert::Infallible, String> {
    let paths = hostmode::paths().ok_or("XDG_RUNTIME_DIR is not set")?;
    let conn = connect(&paths, &[], false)?;
    let thin = Arc::new(Thin { link: Mutex::new(Link { conn: Some(conn), epoch: 1, ..Default::default() }), changed: Condvar::new(), paths, redo: Mutex::new(()) });
    let t = thin.clone();
    std::thread::spawn(move || t.requests());
    thin.replies();
    std::process::exit(0)
}

/// Connect, start a host if none answers, and say hello. A host that ends while we arrive closes the connection with no reply: try again.
fn connect(paths: &Paths, lost: &[String], all_tools: bool) -> Result<UnixStream, String> {
    let end = Instant::now() + WAIT;
    let mut started: Option<Instant> = None;
    loop {
        match UnixStream::connect(&paths.sock) {
            Ok(conn) => match hello(&conn, lost, all_tools)? {
                true => return Ok(conn),
                false => {}
            },
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused) => {
                if started.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) {
                    started = Some(Instant::now());
                    start_host(paths);
                }
            }
            Err(e) => return Err(format!("{}: {e}", paths.sock.display())),
        }
        if Instant::now() > end {
            return Err("no host answered in 5 s".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `Ok(true)`: the host accepted. `Ok(false)`: it closed with no reply (it was ending). `Err`: it refused, with the reason.
fn hello(conn: &UnixStream, lost: &[String], all_tools: bool) -> Result<bool, String> {
    let mut out = conn;
    if writeln!(out, "{}", hostmode::hello(lost, all_tools)).and_then(|_| out.flush()).is_err() {
        return Ok(false);
    }
    let _ = conn.set_read_timeout(Some(Duration::from_secs(10)));
    let mut line = String::new();
    if BufReader::new(conn).read_line(&mut line).unwrap_or(0) == 0 {
        return Ok(false);
    }
    let _ = conn.set_read_timeout(None);
    let reply: Value = serde_json::from_str(&line).map_err(|e| format!("the host answered with {line:?}: {e}"))?;
    if reply["ok"] == true { Ok(true) } else { Err(reply["error"].as_str().unwrap_or("the host refused").to_string()) }
}

/// Start the host in a systemd user unit: T3 stops the whole cgroup of an agent, and a transient unit is not in it. The unit has a fixed
/// name, so two clients that start it at once start one. Without systemd, start it in a session of its own. No secret goes in the unit.
fn start_host(paths: &Paths) {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut unit = Command::new("systemd-run");
    // `systemd-run` finds the user manager through the real runtime folder. A test with a private one names the real one here.
    if let Some(real) = std::env::var_os("BARE_MCP_HOST_SYSTEMD_XDG") {
        unit.env("XDG_RUNTIME_DIR", real);
    }
    unit.args(["--user", "--collect", "--quiet", &format!("--unit={}", paths.unit)]);
    let mut pass = |name: &str, value: Option<std::ffi::OsString>| {
        if let Some(v) = value.and_then(|v| v.into_string().ok()) {
            unit.arg(format!("--setenv={name}={v}"));
        }
    };
    pass("XDG_RUNTIME_DIR", std::env::var_os("XDG_RUNTIME_DIR"));
    pass("BARE_DATA_DIR", std::env::var_os("BARE_DATA_DIR").or_else(|| bare_os::data_dir().map(Into::into)));
    // Every variable that the crates read, without the `BARE_` prefix (section "Environment of the host" of `2026-12-26-host-socket.md`).
    for name in ["BARE_MCP_HOST_IDLE_MS", "WAYLAND_DISPLAY", "TMPDIR", "TZ", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "DBUS_SESSION_BUS_ADDRESS", "BARE_MCP_HOST_MEM_KIB"] {
        pass(name, std::env::var_os(name));
    }
    // The host has no agent's folder: `/`, not the folder of the client that starts it.
    pass("BARE_MCP_HOST_START", Some("systemd".into()));
    unit.arg("--working-directory=/").arg(&exe).arg("--host").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let refused = match unit.output() {
        Ok(o) if o.status.success() => return,
        // The unit exists already: another client started the host.
        Ok(o) => !String::from_utf8_lossy(&o.stderr).contains("already"),
        Err(_) => true,
    };
    if refused {
        let mut host = Command::new(exe);
        host.arg("--host").current_dir("/").env("BARE_MCP_HOST_START", "session").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        bare_os::ipc::detach(&mut host);
        let _ = host.spawn();
    }
}

fn error_reply(id: &Value) -> String {
    let text = "the browser ended; the input may have been sent; look at the page before a repeat";
    json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": text}], "isError": true}}).to_string()
}

/// The lines of the requests of the agent that an own process serves.
struct Lines {
    rx: mpsc::Receiver<String>,
    buf: Vec<u8>,
    at: usize,
}

impl std::io::Read for Lines {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let data = self.fill_buf()?;
        let n = data.len().min(out.len());
        out[..n].copy_from_slice(&data[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Lines {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.at >= self.buf.len() {
            self.buf.clear();
            self.at = 0;
            if let Ok(line) = self.rx.recv() {
                self.buf.extend_from_slice(line.as_bytes());
                self.buf.push(b'\n');
            }
        }
        Ok(&self.buf[self.at..])
    }

    fn consume(&mut self, n: usize) {
        self.at += n;
    }
}

impl Thin {
    /// The requests of the agent, in order. Each one goes to the live connection. With none, this thread makes one first (the host starts
    /// again) or, after too many deaths, hands the agent to an own process.
    fn requests(&self) {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            self.forward(line);
        }
        // The agent is done. In an own process, the end of the channel ends `serve`. With a host, the host cancels what it still runs when it
        // sees the end of the connection.
        let mut l = self.link();
        if l.own.take().is_some() {
            return;
        }
        if let Some(c) = l.conn.take() {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
        drop(l);
        std::process::exit(0);
    }

    fn forward(&self, line: String) {
        let msg = serde_json::from_str::<Value>(&line).ok();
        loop {
            let mut l = self.link();
            if let Some(tx) = &l.own {
                let _ = tx.send(line);
                return;
            }
            let sent = l.conn.as_ref().map(|conn| {
                let mut c = conn;
                writeln!(c, "{line}").and_then(|_| c.flush()).is_ok()
            });
            if let Some(sent) = sent {
                if sent {
                    l.note_request(msg.as_ref(), &line);
                    return;
                }
                // The host died between two requests: end this connection, and go on with a new one. This request was not sent.
                let epoch = l.epoch;
                drop(l);
                self.died(epoch);
                continue;
            }
            // No connection: start the host again, or serve in an own process.
            drop(l);
            self.reconnect();
        }
    }

    /// Start the host again (or serve in an own process after too many deaths or when no host answers). One thread at a time: the second
    /// finds the work done. Requests that have no effect and wait for a reply are sent again to the new host.
    fn reconnect(&self) {
        let _one = self.redo.lock().unwrap_or_else(|e| e.into_inner());
        let mut l = self.link();
        if l.conn.is_some() || l.own.is_some() {
            return;
        }
        let (lost, all_tools, many) = (std::mem::take(&mut l.lost), l.all_tools, l.deaths.iter().filter(|t| t.elapsed() < DEATH_WINDOW).count() >= DEATHS);
        drop(l);
        let result = if many { Err(format!("the host ended {DEATHS} times in a minute")) } else { connect(&self.paths, &lost, all_tools) };
        let mut l = self.link();
        match result {
            Ok(conn) => {
                l.epoch += 1;
                l.stopped = false;
                l.conn = Some(conn);
                let quick: Vec<String> = l.quick.iter().map(|(_, line)| line.clone()).collect();
                for q in quick {
                    if let Some(c) = l.conn.as_ref() {
                        let mut c = c;
                        let _ = writeln!(c, "{q}").and_then(|_| c.flush());
                    }
                }
            }
            Err(why) => {
                let (tx, rx) = mpsc::channel();
                for (_, q) in &l.quick {
                    let _ = tx.send(q.clone());
                }
                l.own = Some(tx);
                l.handoff = Some((rx, why));
            }
        }
        self.changed.notify_all();
    }

    /// The connection `epoch` is dead. Only the first thread that finds it ends it: the agent gets an error for each call that was open.
    fn died(&self, epoch: u64) {
        let mut l = self.link();
        if l.epoch != epoch || l.conn.is_none() {
            return;
        }
        if let Some(c) = l.conn.take() {
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
        if !std::mem::take(&mut l.stopped) {
            l.deaths.push(Instant::now());
        }
        let names: Vec<String> = l.names.drain().collect();
        l.lost.extend(names);
        let calls = std::mem::take(&mut l.open);
        let mut out = std::io::stdout().lock();
        for (id, _) in calls {
            let _ = writeln!(out, "{}", error_reply(&id));
        }
        let _ = out.flush();
    }

    /// Copy the replies of the host to the agent, over each connection in turn. Returns only to serve in an own process, and then never.
    fn replies(&self) {
        loop {
            let (conn, epoch) = {
                let mut l = self.link();
                loop {
                    if let Some(h) = l.handoff.take() {
                        drop(l);
                        return self.own(h);
                    }
                    if let Some(c) = l.conn.as_ref().and_then(|c| c.try_clone().ok()) {
                        break (c, l.epoch);
                    }
                    l = self.changed.wait(l).unwrap_or_else(|e| e.into_inner());
                }
            };
            for line in BufReader::new(conn).lines() {
                let Ok(line) = line else { break };
                let (id, text) = line.split_once('\t').unwrap_or(("", &line));
                if id == "!stop" {
                    self.link().stopped = true;
                    continue;
                }
                if text.contains("notifications/tools/list_changed") {
                    self.link().all_tools = true;
                }
                if !id.is_empty() {
                    let id: Value = serde_json::from_str(id).unwrap_or(Value::Null);
                    self.link().done(&id, text);
                }
                let mut out = std::io::stdout().lock();
                if writeln!(out, "{text}").and_then(|_| out.flush()).is_err() {
                    std::process::exit(0);
                }
            }
            self.died(epoch);
            // A request that has no effect still waits for its reply: the agent asked, and no later request may come to start the host again.
            let waiting = {
                let l = self.link();
                l.conn.is_none() && l.own.is_none() && !l.quick.is_empty()
            };
            if waiting {
                self.reconnect();
            }
        }
    }

    fn own(&self, (rx, why): (mpsc::Receiver<String>, String)) -> ! {
        let _monitor = bare_observe::process::Process::from_env(false).ok();
        bare_net::parallel::limit_malloc_arenas(false);
        crate::scratch::remove_stale();
        let mut opts = ClientOpts::from_env();
        opts.host_note = Some(why);
        client::serve(crate::host::Host::new(), Lines { rx, buf: Vec::new(), at: 0 }, std::io::stdout(), opts);
        std::process::exit(0)
    }
}

impl Link {
    /// A request went to the host: keep what is needed to answer for it when the host dies.
    fn note_request(&mut self, msg: Option<&Value>, line: &str) {
        let Some(m) = msg else { return };
        let id = m.get("id").cloned();
        match (m["method"].as_str(), id) {
            (Some("tools/call"), Some(id)) => {
                let tool = m["params"]["name"].as_str().unwrap_or("").to_string();
                let session = m["params"]["arguments"]["session"].as_str().unwrap_or("main").to_string();
                let tracked = matches!(tool.as_str(), "open" | "ensure_session" | "close").then_some((tool, session));
                self.open.push((id, tracked));
            }
            (Some("initialize" | "ping" | "tools/list"), Some(id)) => self.quick.push((id, line.to_string())),
            (Some("notifications/cancelled"), None) => {
                let r = &m["params"]["requestId"];
                self.open.retain(|(o, _)| o != r);
            }
            _ => {}
        }
    }

    /// The reply for request `id` came.
    fn done(&mut self, id: &Value, text: &str) {
        self.quick.retain(|(q, _)| q != id);
        let Some(at) = self.open.iter().position(|(o, _)| o == id) else { return };
        let (_, tracked) = self.open.remove(at);
        let Some((tool, session)) = tracked else { return };
        // Only an `open` that worked made a session. The reply is a JSON line: `isError` is in its result.
        if serde_json::from_str::<Value>(text).is_ok_and(|v| v["result"]["isError"] != true) {
            if tool == "close" {
                self.names.remove(&session);
            } else {
                self.names.insert(session);
            }
        }
    }
}

/// `bare-mcp --host-status` and `--host-stop`: ask the running host, never start one. Prints the answer; the exit code is 0 when it is good.
pub(crate) fn control(what: &str) -> i32 {
    let Some(paths) = hostmode::paths() else { return say("XDG_RUNTIME_DIR is not set", 1) };
    let Ok(conn) = UnixStream::connect(&paths.sock) else { return say("no host is running", 1) };
    let mut out = &conn;
    if writeln!(out, "{}", json!({"protocol": hostmode::PROTOCOL, "control": what})).and_then(|_| out.flush()).is_err() {
        return say("no host is running", 1);
    }
    let _ = conn.set_read_timeout(Some(Duration::from_secs(30)));
    let mut line = String::new();
    if BufReader::new(&conn).read_line(&mut line).unwrap_or(0) == 0 {
        return say("the host closed the connection with no answer", 1);
    }
    let v: Value = serde_json::from_str(&line).unwrap_or_default();
    // After `stop` the host closes the connection when its process ends: wait for that, so that the host is gone when this command returns.
    let _ = std::io::Read::read_to_end(&mut &conn, &mut Vec::new());
    say(v["text"].as_str().or(v["error"].as_str()).unwrap_or("no text"), if v["ok"] == true { 0 } else { 1 })
}

fn say(text: &str, code: i32) -> i32 {
    println!("{text}");
    code
}
