//! The HTTP disk cache in `bare-mcp`: a session with a disk profile uses it; a session that asks for memory only, a server with
//! profiles off, and `BARE_CACHE_DIR=` do not. Each test has its own cache and data folders.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A server: `/` (no-store) loads `/a.js` and `/?b` loads `/b.js` (public, 10 minutes). Counts the requests for the scripts.
fn serve() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = hits.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let seen = seen.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let (kind, cache, body) = if head.starts_with("GET /a.js") || head.starts_with("GET /b.js") {
                    seen.fetch_add(1, Ordering::SeqCst);
                    ("text/javascript", "public, max-age=600", "window.a = 1;".to_string())
                } else {
                    let script = if head.starts_with("GET /?b") { "b" } else { "a" };
                    ("text/html", "no-store", format!("<!doctype html><body><p>x</p><script src=/{script}.js></script></body>"))
                };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nCache-Control: {cache}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            });
        }
    });
    (url, hits)
}

struct Server { child: Child, input: ChildStdin, output: BufReader<ChildStdout>, id: u64 }
impl Server {
    /// `data` and `cache` are the values of `BARE_DATA_DIR` and `BARE_CACHE_DIR`: an empty path turns the folder off.
    fn start(data: &std::path::Path, cache: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_bare-mcp")).env("BARE_DATA_DIR", data).env("BARE_CACHE_DIR", cache).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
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
        let r = &reply["result"];
        (r["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["isError"] == true)
    }
    fn open(&mut self, url: &str, extra: Value) {
        let mut a = json!({"url": url, "timeout_ms": 3000});
        for (k, v) in extra.as_object().unwrap() {
            a[k] = v.clone();
        }
        let (r, err) = self.call("open", a);
        assert!(!err, "{r}");
        self.call("close", json!({}));
    }
}
impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

fn folder(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bare-mcp-cache-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The number of cache entries on disk (the files of the `http` folder, not the temporary ones).
fn entries(cache: &std::path::Path) -> usize {
    std::fs::read_dir(cache.join("http")).map_or(0, |d| d.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count())
}

/// One process for each `open`: the second can only use what the first left on disk.
fn visits(url: &str, data: &std::path::Path, cache: &std::path::Path, n: usize, extra: Value) {
    for _ in 0..n {
        Server::start(data, cache).open(url, extra.clone());
    }
}

#[test]
fn a_second_process_with_a_disk_profile_reads_the_cache() {
    let (url, hits) = serve();
    let (data, cache) = (folder("hit-d"), folder("hit-c"));
    visits(&url, &data, &cache, 3, json!({}));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(entries(&cache) >= 1);
    // A named profile is a disk profile too.
    visits(&url, &data, &cache, 1, json!({"profile": "work"}));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

#[test]
fn memory_mode_neither_reads_nor_writes_the_cache() {
    let (url, hits) = serve();
    let (data, cache) = (folder("mem-d"), folder("mem-c"));
    visits(&url, &data, &cache, 2, json!({"profile_mode": "memory"}));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(entries(&cache), 0);
    // A cache that a disk session filled stays unread by a memory session.
    visits(&url, &data, &cache, 1, json!({}));
    assert_eq!(entries(&cache), 1);
    let before = hits.load(Ordering::SeqCst);
    visits(&url, &data, &cache, 1, json!({"profile_mode": "memory"}));
    assert_eq!(hits.load(Ordering::SeqCst), before + 1);
}

#[test]
fn a_session_in_one_process_that_asks_for_memory_writes_nothing() {
    let (url, hits) = serve();
    let (data, cache) = (folder("mix-d"), folder("mix-c"));
    let mut s = Server::start(&data, &cache);
    s.open(&url, json!({"profile_mode": "memory"}));
    assert_eq!(entries(&cache), 0);
    s.open(&url, json!({"fresh": true}));
    assert_eq!(entries(&cache), 0);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    s.open(&url, json!({}));
    assert_eq!(hits.load(Ordering::SeqCst), 2, "the disk session reads the reply that the memory cache holds");
    drop(s);
    assert_eq!(entries(&cache), 0, "a reply that came from memory was not stored by this session");
}

#[test]
fn a_saved_state_with_no_profile_writes_nothing() {
    let (url, hits) = serve();
    let (data, cache) = (folder("state-d"), folder("state-c"));
    visits(&url, &data, &cache, 1, json!({}));
    let stored = entries(&cache);
    assert!(stored >= 1);
    // This process reads `/a.js` from disk, then a session of a saved state loads `/b.js`: it is not stored.
    let mut s = Server::start(&data, &cache);
    let (r, err) = s.call("open", json!({"url": url, "timeout_ms": 3000}));
    assert!(!err, "{r}");
    let (r, err) = s.call("save_state", json!({"name": "mark"}));
    assert!(!err, "{r}");
    s.open(&format!("{url}/?b"), json!({"state": "mark"}));
    drop(s);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(entries(&cache), stored, "the session of a saved state is in memory: it stores nothing");
}

#[test]
fn an_empty_cache_folder_or_no_profiles_turn_the_cache_off() {
    let (url, hits) = serve();
    let (data, cache) = (folder("off-d"), folder("off-c"));
    visits(&url, &data, std::path::Path::new(""), 2, json!({}));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    visits(&url, std::path::Path::new(""), &cache, 2, json!({}));
    assert_eq!(hits.load(Ordering::SeqCst), 4);
    assert_eq!(entries(&cache), 0);
}

#[test]
fn an_unusable_cache_folder_acts_as_a_miss() {
    let (url, hits) = serve();
    let (data, cache) = (folder("bad-d"), folder("bad-c"));
    // A file where the folder should be: no entry can be written, and the open still works.
    let file = cache.join("file");
    std::fs::write(&file, "x").unwrap();
    visits(&url, &data, &file, 2, json!({}));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}
