//! Pictures that `innerHTML` adds after the load, through `bare-drive` (`tools/fixtures/img/added.html`): they are drawn, and a picture that the page
//! had already is not downloaded again.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static RED: AtomicUsize = AtomicUsize::new(0);

#[test]
fn a_page_that_is_built_again_shows_its_pictures() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_string();
            RED.fetch_add(usize::from(path == "red.png"), Ordering::Relaxed);
            let body = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/fixtures/img").join(&path)).unwrap_or_default();
            let kind = if path.ends_with("html") { "text/html" } else { "image/png" };
            let head = format!("HTTP/1.1 200 X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(head.as_bytes()).and_then(|()| s.write_all(&body));
        }
    });
    let dir = std::env::temp_dir().join(format!("bare-drive-added-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let steps = dir.join("steps");
    std::fs::write(&steps, format!("open http://127.0.0.1:{port}/added.html\nexpect css=\"#r\" text=\"both true\"\n")).unwrap();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_bare-drive")).args(["--quiet", "--size", "300x120", "--out", dir.to_str().unwrap()]).arg(&steps).output().unwrap();
    assert_eq!(run.status.code(), Some(0), "{} {}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    assert_eq!(RED.load(Ordering::Relaxed), 1, "the second red picture comes from the first");
    std::fs::remove_dir_all(dir).unwrap();
}
