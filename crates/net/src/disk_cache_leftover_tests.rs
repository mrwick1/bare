//! A folder that a killed writer left, and a folder that cannot be written. Each acts as a miss and never fails a request.
use super::*;
use crate::http::Client;
use std::net::TcpListener;

/// A server that gives `n` public replies, one for each connection. Gives its URL.
fn serve(n: usize) -> bare_url::Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = bare_url::Url::parse(&format!("http://{}/x", listener.local_addr().unwrap())).unwrap();
    thread::spawn(move || {
        for _ in 0..n {
            let (mut socket, _) = listener.accept().unwrap();
            let mut seen = [0u8; 4096];
            let _ = socket.read(&mut seen);
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: public, max-age=60\r\nContent-Length: 2\r\n\r\nok");
        }
    });
    url
}

fn folder(tag: &str) -> PathBuf {
    let mut suffix = [0; 8];
    bare_os::random::fill(&mut suffix).unwrap();
    let dir = std::env::temp_dir().join(format!("bare-http-{tag}-{:016x}", u64::from_ne_bytes(suffix)));
    fs::create_dir(&dir).unwrap();
    dir
}

/// Wait until the writer of the client has committed `n` entries.
fn committed(dir: &Path, n: usize) {
    for _ in 0..100 {
        if scan(dir).map_or(0, |s| s.1.len()) == n {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("the writer did not commit {n} entries");
}

#[test]
fn the_leftovers_of_a_killed_writer_are_ignored_and_replaced() {
    let dir = folder("left");
    // A half-written temporary file, and a size file that a killed writer left in a state that no writer can have made.
    fs::write(dir.join(".pending"), b"BAREHTTP half").unwrap();
    fs::write(dir.join(".size"), b"torn").unwrap();
    let url = serve(1);
    assert_eq!(Client::new().with_disk_cache(Some(dir.clone())).get(&url).unwrap().body, b"ok");
    committed(&dir, 1);
    // The server is gone: the second client reads the entry that the first one wrote past the leftovers.
    assert_eq!(Client::new().with_disk_cache(Some(dir.clone())).get(&url).unwrap().body, b"ok");
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_written_is_a_miss() {
    use std::os::unix::fs::PermissionsExt;
    let dir = folder("ro");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    let url = serve(2);
    for _ in 0..2 {
        assert_eq!(Client::new().with_disk_cache(Some(dir.clone())).get(&url).unwrap().body, b"ok");
    }
    thread::sleep(Duration::from_millis(100));
    assert!(scan(&dir).unwrap().1.is_empty());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
