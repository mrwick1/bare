//! The workers of a client are shared by its forks. A fork without the disk tier must not write through a worker that a fork
//! with the tier started.
use super::*;
use crate::http::Client;
use std::net::TcpListener;

/// A server that gives one public reply to one request. Gives its URL.
fn once(path: &str) -> bare_url::Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = bare_url::Url::parse(&format!("http://{}/{path}", listener.local_addr().unwrap())).unwrap();
    thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut seen = [0u8; 4096];
        let _ = socket.read(&mut seen);
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nCache-Control: public, max-age=60\r\nContent-Length: 2\r\n\r\nok");
    });
    url
}

#[test]
fn a_fork_with_memory_only_does_not_write_through_a_shared_worker() {
    let mut suffix = [0; 16];
    bare_os::random::fill(&mut suffix).unwrap();
    let dir = std::env::temp_dir().join(format!("bare-http-fork-{:032x}", u128::from_ne_bytes(suffix)));
    fs::create_dir(&dir).unwrap();
    let disk = Client::new().with_disk_cache(Some(dir.clone()));
    let mut memory = disk.fork();
    memory.disk = None;
    let (first, second) = (once("a"), once("b"));
    // The worker is made for `disk`, then it runs a job of `memory`.
    assert_eq!(disk.spawn(move |c| c.get(&first).unwrap().body.len()).wait().unwrap(), 2);
    assert_eq!(memory.spawn(move |c| c.get(&second).unwrap().body.len()).wait().unwrap(), 2);
    // The write of the first reply is asynchronous: wait for it, then for a write of the second that must not come.
    for _ in 0..100 {
        if scan(&dir).unwrap().1.len() == 1 {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(300));
    assert_eq!(scan(&dir).unwrap().1.len(), 1);
    fs::remove_dir_all(&dir).unwrap();
}
