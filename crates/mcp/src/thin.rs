//! The thin client (`BARE_MCP_HOST=1`): `bare-mcp` that pipes stdin and stdout to the host (`host_server.rs`) and does nothing else. It starts
//! the host when none runs. It never sends a call twice: when the host dies in a call, the agent gets an error that says the call may have
//! been sent.
use crate::hostmode::{self, Paths};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a client waits for a host to answer, starting one if needed.
const WAIT: Duration = Duration::from_secs(5);

/// Serve this process through the host until the agent closes its input. `Err(why)`: the host cannot be used, and nothing has been read from
/// the agent yet, so the caller serves in its own process and tells the agent why.
pub(crate) fn run() -> Result<std::convert::Infallible, String> {
    let paths = hostmode::paths().ok_or("XDG_RUNTIME_DIR is not set")?;
    let conn = connect(&paths)?;
    pipe(conn);
    // Here only when the host ended. The agent's own end exits inside `pipe`.
    std::process::exit(1)
}

/// Connect, start a host if none answers, and say hello. A host that ends while we arrive closes the connection with no reply: try again.
fn connect(paths: &Paths) -> Result<UnixStream, String> {
    let end = Instant::now() + WAIT;
    let mut started: Option<Instant> = None;
    loop {
        match UnixStream::connect(&paths.sock) {
            Ok(conn) => match hello(&conn)? {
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
fn hello(conn: &UnixStream) -> Result<bool, String> {
    let mut out = conn;
    if writeln!(out, "{}", hostmode::hello()).and_then(|_| out.flush()).is_err() {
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
    for name in ["BARE_MCP_HOST_IDLE_MS", "WAYLAND_DISPLAY", "TMPDIR", "TZ", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "DBUS_SESSION_BUS_ADDRESS"] {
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

/// Copy requests to the host and replies to the agent. Replies come as `<id>\t<json>`: the id tells which call is done. The agent closing
/// its input ends the process at once. The host closing the connection first ends this function: it tells the agent about each open call.
fn pipe(conn: UnixStream) {
    let open: Arc<Mutex<Vec<Value>>> = Arc::default();
    let Ok(read) = conn.try_clone() else { return };
    let (open_w, mut to_host) = (open.clone(), conn);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Ok(m) = serde_json::from_str::<Value>(&line) {
                let mut open = open_w.lock().unwrap_or_else(|e| e.into_inner());
                match m["method"].as_str() {
                    Some("tools/call") if m.get("id").is_some() => open.push(m["id"].clone()),
                    Some("notifications/cancelled") => open.retain(|o| *o != m["params"]["requestId"]),
                    _ => {}
                }
            }
            if writeln!(to_host, "{line}").and_then(|_| to_host.flush()).is_err() {
                return;
            }
        }
        // The agent is done. The host cancels what it still runs when it sees the end of the connection.
        let _ = to_host.shutdown(std::net::Shutdown::Both);
        std::process::exit(0);
    });
    let mut stdout = std::io::stdout().lock();
    for line in BufReader::new(read).lines() {
        let Ok(line) = line else { break };
        let (id, text) = line.split_once('\t').unwrap_or(("", &line));
        if !id.is_empty() {
            let id: Value = serde_json::from_str(id).unwrap_or(Value::Null);
            open.lock().unwrap_or_else(|e| e.into_inner()).retain(|o| *o != id);
        }
        if writeln!(stdout, "{text}").and_then(|_| stdout.flush()).is_err() {
            return;
        }
    }
    let lost: Vec<Value> = std::mem::take(&mut *open.lock().unwrap_or_else(|e| e.into_inner()));
    for id in lost {
        let _ = writeln!(stdout, "{}", error_reply(&id));
    }
    let _ = stdout.flush();
}
