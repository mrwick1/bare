//! `bare-mcp --host`: one process that serves the agents of one user over a Unix socket (section 8 of
//! `docs/internal/design-shared-profiles.md`). Each connection is one client (`client::serve`), with its own sessions and working folder.
//!
//! Two races end here. The lock file settles who starts: the host holds it for its whole life, so a second host finds it taken and
//! leaves. The `State` mutex settles who ends: a connection is counted and the end is decided under the same lock, so a client that
//! arrives while the host ends is either counted (and the host stays) or turned away before it gets a reply (and it starts a new host).
use crate::client::{self, ClientOpts};
use crate::host::Host;
use crate::hostmode::{self, Paths};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

struct State {
    clients: u32,
    /// The connection of each client, to end them on `--host-stop`.
    conns: std::collections::HashMap<u32, UnixStream>,
    next: u32,
    ending: bool,
    last_left: Instant,
}

struct Server {
    host: Arc<Host>,
    paths: Paths,
    state: Mutex<State>,
    changed: Condvar,
    idle: Duration,
}

pub(crate) fn run() -> Result<(), String> {
    let paths = hostmode::paths().ok_or("XDG_RUNTIME_DIR is not set")?;
    hostmode::private_dir(&paths.dir)?;
    let idle = Duration::from_millis(std::env::var("BARE_MCP_HOST_IDLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(30_000));
    let lock = take_lock(&paths)?;
    let Some(lock) = lock else { return Ok(()) };
    let _ = std::fs::remove_file(&paths.sock);
    let listener = UnixListener::bind(&paths.sock).map_err(|e| format!("{}: {e}", paths.sock.display()))?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&paths.sock, std::fs::Permissions::from_mode(0o600));
    }
    bare_net::parallel::limit_malloc_arenas(false);
    crate::scratch::remove_stale();
    let server = Arc::new(Server {
        host: Host::new(),
        paths,
        state: Mutex::new(State { clients: 0, conns: Default::default(), next: 1, ending: false, last_left: Instant::now() }),
        changed: Condvar::new(),
        idle,
    });
    let watch = server.clone();
    std::thread::spawn(move || watch.watch_idle());
    for conn in listener.incoming() {
        let Ok(conn) = conn else { continue };
        let server = server.clone();
        std::thread::spawn(move || server.connection(conn));
    }
    drop(lock);
    Ok(())
}

/// Take the lock of the host. `Ok(None)`: another host is alive. The lock is taken or the socket of the other host answers; in between, the
/// other host is starting or ending, so wait a little.
fn take_lock(paths: &Paths) -> Result<Option<std::fs::File>, String> {
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&paths.lock).map_err(|e| format!("{}: {e}", paths.lock.display()))?;
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        match file.try_lock() {
            Ok(()) => {
                file.set_len(0).map_err(|e| e.to_string())?;
                (&file).write_all(std::process::id().to_string().as_bytes()).map_err(|e| e.to_string())?;
                return Ok(Some(file));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                if UnixStream::connect(&paths.sock).is_ok() {
                    return Ok(None);
                }
                if Instant::now() > end {
                    return Err("the lock of the host stays taken, and its socket does not answer".into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e.to_string()),
        }
    }
}

impl Server {
    /// End the host when no client has been here for `idle`. The socket goes first, so nobody connects to a host that has gone.
    fn watch_idle(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if s.clients > 0 {
                s = self.changed.wait(s).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            let left = self.idle.saturating_sub(s.last_left.elapsed());
            if left.is_zero() {
                s.ending = true;
                let _ = std::fs::remove_file(&self.paths.sock);
                drop(s);
                std::process::exit(0);
            }
            s = self.changed.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    fn connection(self: Arc<Self>, conn: UnixStream) {
        if !bare_os::ipc::peer_uid(&conn).is_ok_and(|u| u == bare_os::ipc::euid()) {
            return;
        }
        let Ok(read) = conn.try_clone() else { return };
        let _ = conn.set_read_timeout(Some(Duration::from_secs(10)));
        let mut input = BufReader::new(read);
        let mut first = String::new();
        if input.read_line(&mut first).unwrap_or(0) == 0 {
            return;
        }
        let _ = conn.set_read_timeout(None);
        let mut out = &conn;
        let refuse = |out: &mut &UnixStream, why: String| {
            let _ = writeln!(out, "{}", json!({"ok": false, "error": why}));
        };
        let Ok(hello) = serde_json::from_str::<Value>(&first) else { return refuse(&mut out, "the first line is not JSON".into()) };
        if hello["protocol"] != hostmode::PROTOCOL {
            return refuse(&mut out, format!("the host speaks protocol {}, the client {}", hostmode::PROTOCOL, hello["protocol"]));
        }
        match hello["control"].as_str() {
            Some("status") => return self.status(&conn),
            Some("stop") => return self.stop(&conn),
            Some(other) => return refuse(&mut out, format!("unknown control {other:?}")),
            None => {}
        }
        // Count the client before anything is answered, under the lock that decides the end.
        let n = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if s.ending {
                return;
            }
            s.clients += 1;
            let n = s.next;
            s.next += 1;
            if let Ok(c) = conn.try_clone() {
                s.conns.insert(n, c);
            }
            n
        };
        self.serve_one(conn, input, &hello, n);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.clients -= 1;
        s.conns.remove(&n);
        s.last_left = Instant::now();
        self.changed.notify_all();
    }

    fn serve_one(&self, conn: UnixStream, input: BufReader<UnixStream>, hello: &Value, n: u32) {
        let mut out = &conn;
        let refuse = |out: &mut &UnixStream, why: String| {
            let _ = writeln!(out, "{}", json!({"ok": false, "error": why}));
        };
        // The time zone is process-wide. A client with another one gets an own process, where its `TZ` is the zone.
        if hello["tz"].as_str() != std::env::var("TZ").ok().as_deref() {
            return refuse(&mut out, "the time zone (TZ) of this client is not the one of the host".into());
        }
        let cwd = hello["cwd"].as_str().map(std::path::PathBuf::from);
        if let Some(c) = &cwd
            && !c.is_dir()
        {
            return refuse(&mut out, format!("the working folder {} is not a folder for the host", c.display()));
        }
        let opts = ClientOpts {
            tag: format!("{n}-"),
            cwd,
            all_tools: hello["tools"] == "all",
            snapshot_all: hello["snapshot_mode"] == "all",
            framed: true,
            wayland: hello["wayland"].as_str().map(str::to_string),
            host_note: None,
            lost: hello["lost"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        };
        let ok = json!({"ok": true, "protocol": hostmode::PROTOCOL, "version": env!("CARGO_PKG_VERSION"), "pid": std::process::id(), "client": n});
        if writeln!(out, "{ok}").and_then(|_| out.flush()).is_err() {
            return;
        }
        client::serve(self.host.clone(), input, conn, opts);
    }

    /// `--host-status`: one text, then the end of the connection. It is no client: it does not keep the host alive.
    fn status(&self, conn: &UnixStream) {
        let clients = self.state.lock().unwrap_or_else(|e| e.into_inner()).clients;
        let kib = |key: &str, file: &str| std::fs::read_to_string(file).unwrap_or_default().lines().find_map(|l| l.strip_prefix(key)?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()).unwrap_or(0);
        let text = format!(
            "version: {}\npid: {}\nclients: {clients}\nmemory: {} MiB in use, {} MiB available\nstarted: {}",
            env!("CARGO_PKG_VERSION"),
            std::process::id(),
            kib("VmRSS:", "/proc/self/status") >> 10,
            bare_os::metrics::available_kib() >> 10,
            std::env::var("BARE_MCP_HOST_START").unwrap_or_else(|_| "by hand".into()),
        );
        let _ = writeln!(&*conn, "{}", json!({"ok": true, "text": text}));
    }

    /// `--host-stop`: no new client, tell the thin clients, end every connection, wait until the clients have closed their pages (each profile
    /// is written when its last page closes), then end the process. The answer goes out before the process ends.
    fn stop(&self, conn: &UnixStream) {
        let conns: Vec<UnixStream> = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.ending = true;
            let _ = std::fs::remove_file(&self.paths.sock);
            s.conns.values().filter_map(|c| c.try_clone().ok()).collect()
        };
        for c in &conns {
            let _ = writeln!(&mut &*c, "!stop\t{{}}");
            let _ = c.shutdown(std::net::Shutdown::Both);
        }
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let end = Instant::now() + Duration::from_secs(20);
        while s.clients > 0 && Instant::now() < end {
            s = self.changed.wait_timeout(s, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
        let left = s.clients;
        drop(s);
        let _ = writeln!(&*conn, "{}", json!({"ok": left == 0, "text": if left == 0 { "the host ended".to_string() } else { format!("{left} clients did not end in 20 s") }}));
        std::process::exit(0);
    }
}
