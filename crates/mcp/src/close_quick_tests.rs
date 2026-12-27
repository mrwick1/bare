//! `close`, and an `open` that replaces a session, do not wait for the `load` of the old page or for the replies to its beacons: the receipt
//! comes at once and the page ends in the background (`Session::close_later`). What the page saves and what it sends stays: each beacon reaches the
//! server, a `pagehide` handler of a loaded page runs before the receipt, and the end of input waits for the pages that still close.
//! One loopback server gives the pages. `/b` is the beacon: it waits `ms` before it replies and records the time that it got the request.

use crate::client::ClientOpts;
use crate::client_tests::Client;
use crate::host::Host;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Site {
    origin: String,
    /// The target of each beacon that the server got, and when.
    beacons: Arc<Mutex<Vec<(String, Instant)>>>,
}

impl Site {
    fn start() -> Site {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let beacons = Arc::new(Mutex::new(Vec::new()));
        let seen = beacons.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let seen = seen.clone();
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut line = String::new();
                    let mut r = BufReader::new(s.try_clone().unwrap());
                    if r.read_line(&mut line).is_err() {
                        return;
                    }
                    let target = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                    // The request is read to its end: the headers, and a body of `sendBeacon`.
                    let mut len = 0usize;
                    loop {
                        let mut h = String::new();
                        if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                            break;
                        }
                        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                            len = v.trim().parse().unwrap_or(0);
                        }
                    }
                    let _ = std::io::Read::read_exact(&mut r, &mut vec![0u8; len]);
                    let ms = |t: &str| t.split("ms=").nth(1).and_then(|v| v.split('&').next()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                    let (kind, body) = match target.split('?').next().unwrap() {
                        "/hang" => ("text/html", "<!doctype html><title>h</title><script>addEventListener('pagehide', () => navigator.sendBeacon('/b?ms=0', 'x'))</script><script src=/hang.js></script><p>hung</p>".to_string()),
                        "/hang.js" => {
                            std::thread::sleep(Duration::from_secs(8));
                            ("text/javascript", String::new())
                        }
                        // A beacon in `pagehide`, and a key in `localStorage`.
                        "/page" => ("text/html", format!("<!doctype html><title>p</title><p>page</p><script>addEventListener('pagehide', () => {{ localStorage.setItem('bye', '1'); navigator.sendBeacon('/b?ms={}&n=' + Date.now(), 'x') }})</script>", ms(&target))),
                        "/b" => {
                            seen.lock().unwrap().push((target.clone(), Instant::now()));
                            std::thread::sleep(Duration::from_millis(ms(&target)));
                            ("text/plain", String::new())
                        }
                        _ => ("text/html", "<!doctype html><title>t</title><p>plain</p>".to_string()),
                    };
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
                });
            }
        });
        Site { origin, beacons }
    }

    fn beacons(&self) -> usize {
        self.beacons.lock().unwrap().len()
    }

    /// Wait up to `limit` until the server got `n` beacons.
    fn wait_for(&self, n: usize, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        while self.beacons() < n && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.beacons() >= n
    }
}

fn client() -> Client {
    Client::start(&Host::new(), ClientOpts::default())
}

fn open(c: &mut Client, id: u64, url: &str, extra: serde_json::Value) -> String {
    let mut args = json!({"url": url, "profile_mode": "memory", "timeout_ms": 3000});
    for (k, v) in extra.as_object().unwrap() {
        args[k] = v.clone();
    }
    let (r, err) = c.call(id, "open", args);
    assert!(!err, "{r}");
    r
}

#[test]
fn close_gives_the_receipt_at_once_when_a_script_never_replies() {
    let site = Site::start();
    let mut c = client();
    open(&mut c, 1, &format!("{}/hang", site.origin), json!({}));
    let t = Instant::now();
    let (r, err) = c.call(2, "close", json!({}));
    let took = t.elapsed();
    assert!(!err, "{r}");
    assert_eq!(r, "closed main (0 cookies set this session, profile memory (nothing saved))");
    assert!(took < Duration::from_secs(2), "close took {took:?}");
    let (r, err) = c.call(3, "close", json!({}));
    assert!(err && r.contains("no live session main"), "{r}");
    c.end();
}

#[test]
fn close_gives_the_receipt_before_the_reply_to_a_beacon_and_the_beacon_arrives() {
    let site = Site::start();
    let mut c = client();
    open(&mut c, 1, &format!("{}/page?ms=1500", site.origin), json!({}));
    let t = Instant::now();
    let (r, err) = c.call(2, "close", json!({}));
    let took = t.elapsed();
    assert!(!err && r.starts_with("closed main ("), "{r}");
    assert!(took < Duration::from_millis(1000), "close took {took:?}");
    assert!(site.wait_for(1, Duration::from_secs(3)), "the server got no beacon");
    c.end();
}

#[test]
fn the_end_of_input_waits_for_a_page_that_still_closes() {
    let site = Site::start();
    let mut c = client();
    open(&mut c, 1, &format!("{}/hang", site.origin), json!({}));
    let (r, err) = c.call(2, "close", json!({}));
    assert!(!err, "{r}");
    assert_eq!(site.beacons(), 0, "the page is not hidden before its `load`");
    // The client ends at once: its server ends the page (the wait for `load`, then `pagehide`) before it exits.
    c.end();
    assert_eq!(site.beacons(), 1, "the server got no beacon");
}

#[test]
fn an_open_that_replaces_a_session_does_not_wait_for_the_old_page() {
    let site = Site::start();
    let mut c = client();
    open(&mut c, 1, &format!("{}/hang", site.origin), json!({}));
    let t = Instant::now();
    let r = open(&mut c, 2, &format!("{}/plain", site.origin), json!({}));
    let took = t.elapsed();
    assert!(took < Duration::from_secs(2), "the open took {took:?}: {r}");
    let (r, err) = c.call(3, "eval", json!({"js": "document.title"}));
    assert!(!err && r.contains('t'), "{r}");
    c.end();
}

#[test]
fn a_page_that_replaces_another_sends_its_beacon_too() {
    let site = Site::start();
    let mut c = client();
    open(&mut c, 1, &format!("{}/page?ms=1000", site.origin), json!({}));
    open(&mut c, 2, &format!("{}/plain", site.origin), json!({}));
    assert!(site.wait_for(1, Duration::from_secs(3)), "the server got no beacon");
    c.end();
}

#[test]
fn what_pagehide_saves_in_a_disk_profile_is_there_for_the_next_session() {
    let site = Site::start();
    let dir = std::env::temp_dir().join(format!("bare-mcp-close-quick-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let profile = dir.join("p").display().to_string();
    let mut c = client();
    let disk = json!({"profile_mode": "disk", "profile": profile});
    open(&mut c, 1, &format!("{}/page?ms=0", site.origin), disk.clone());
    let (r, err) = c.call(2, "close", json!({}));
    assert!(!err, "{r}");
    // A session of another name starts at once on the same profile.
    let mut other = disk.clone();
    other["session"] = json!("two");
    open(&mut c, 3, &format!("{}/plain", site.origin), other);
    let (r, err) = c.call(4, "eval", json!({"js": "localStorage.getItem('bye')", "session": "two"}));
    assert!(!err && r.contains('1'), "the next session sees {r}");
    let (_, err) = c.call(5, "close", json!({"session": "two"}));
    assert!(!err);
    c.end();
    // The files hold it after the end.
    let files = std::fs::read_dir(dir.join("p")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
    assert!(files.iter().any(|f| f == "local.bin"), "{files:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another process may open the profile after the receipt of `close`: its lock is free, also when an earlier page of the profile never loaded.
#[test]
fn the_lock_of_a_disk_profile_is_free_after_close() {
    let site = Site::start();
    let dir = std::env::temp_dir().join(format!("bare-mcp-close-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let disk = json!({"profile_mode": "disk", "profile": dir.join("p").display().to_string()});
    let mut c = client();
    open(&mut c, 1, &format!("{}/hang", site.origin), disk.clone());
    let t = Instant::now();
    open(&mut c, 2, &format!("{}/page?ms=0", site.origin), disk);
    assert!(t.elapsed() < Duration::from_secs(2), "the open waited for the old page");
    let lock = std::fs::OpenOptions::new().read(true).write(true).open(dir.join("p/profile.lock")).unwrap();
    assert!(lock.try_lock().is_err(), "a live session holds the lock");
    let (r, err) = c.call(3, "close", json!({}));
    assert!(!err, "{r}");
    lock.try_lock().expect("the lock is free after the receipt");
    drop(lock);
    c.end();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn twenty_sessions_that_close_at_once_end_with_their_beacons() {
    let site = Site::start();
    let mut c = client();
    for i in 0..20u64 {
        open(&mut c, 10 + i, &format!("{}/page?ms=200", site.origin), json!({"session": format!("s{i}")}));
    }
    let t = Instant::now();
    for i in 0..20u64 {
        let (r, err) = c.call(100 + i, "close", json!({"session": format!("s{i}")}));
        assert!(!err, "{r}");
    }
    assert!(t.elapsed() < Duration::from_secs(5), "20 closes took {:?}", t.elapsed());
    c.end();
    assert_eq!(site.beacons(), 20);
}
