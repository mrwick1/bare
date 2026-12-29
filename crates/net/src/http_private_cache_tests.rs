//! What must never pass from one profile to another: through the disk tier (shared by all profiles and processes), or through the
//! memory tier (shared by the sessions of one server). A loopback server counts the requests that reach it.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A server that answers each request with `headers` and the number of the request as the body.
fn serve(headers: &'static str) -> (Url, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = Url::parse(&format!("http://{}/me.json", listener.local_addr().unwrap())).unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let count = hits.clone();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut seen = [0u8; 4096];
            let _ = s.read(&mut seen);
            let body = count.fetch_add(1, Ordering::SeqCst).to_string();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}", body.len());
        }
    });
    (url, hits)
}

fn folder() -> PathBuf {
    let mut suffix = [0; 16];
    bare_os::random::fill(&mut suffix).unwrap();
    let dir = std::env::temp_dir().join(format!("bare-http-private-{:032x}", u128::from_ne_bytes(suffix)));
    std::fs::create_dir(&dir).unwrap();
    dir
}

fn entries(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).unwrap().flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count()
}

/// A client of a new profile (its own cookie jar) with the disk tier. The writes are on disk when the client drops.
fn profile(dir: &std::path::Path, cookie: Option<(&Url, &str)>) -> Client {
    let mut c = Client::new().with_disk_cache(Some(dir.to_path_buf()));
    c.use_jar(jar(cookie));
    c
}

fn jar(cookie: Option<(&Url, &str)>) -> Arc<Mutex<Jar>> {
    let mut jar = Jar::default();
    if let Some((url, value)) = cookie {
        let now = jar.now();
        jar.set(&cookie::At::of(url), value, cookie::Via::Script, now);
    }
    Arc::new(Mutex::new(jar))
}

fn fetch(c: &mut Client, url: &Url, headers: &[(&str, &str)]) -> String {
    let req = Request { method: Method::Get, url, headers, body: b"", cookies: Cookies::default() };
    String::from_utf8(c.send_once_mode(&req, 1 << 20, |_| false, CacheMode::Default).unwrap().0.body.clone()).unwrap()
}

const PUBLIC: &str = "Cache-Control: public, max-age=3600\r\n";

/// The server wrongly calls the reply `public`, and it answers a token that the script sends in a header of its own.
#[test]
fn a_reply_to_a_token_header_stays_with_its_profile() {
    for header in ["X-Auth-Token", "X-Api-Key", "Authorization"] {
        let (url, hits) = serve(PUBLIC);
        let dir = folder();
        let mut a = profile(&dir, None);
        let mut b = a.fork();
        b.use_jar(jar(None));
        assert_eq!(fetch(&mut a, &url, &[("accept", "*/*"), (header, "secret")]), "0");
        // Another profile in the same process shares the memory cache.
        assert_eq!(fetch(&mut b, &url, &[("accept", "*/*")]), "1", "{header}: from memory");
        drop((a, b));
        // Another process: only the disk is shared. The plain reply of `b` may be there, the one of the token may not.
        let body = profile(&dir, None).get(&url).unwrap().body.clone();
        assert_ne!(body, b"0", "{header}: from disk");
        assert!(hits.load(Ordering::SeqCst) >= 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_private_reply_is_never_on_disk() {
    for headers in [
        "Cache-Control: no-store\r\n",
        "Cache-Control: public, max-age=3600, no-store\r\n",
        "Cache-Control: private, max-age=3600\r\n",
        "Cache-Control: PUBLIC, Private=\"x-a, x-b\", max-age=3600\r\n",
        "Cache-Control: public, max-age=3600\r\nCache-Control: private\r\n",
        "Cache-Control: max-age=3600\r\n",
        "Cache-Control: public, max-age=3600\r\nSet-Cookie: sid=1\r\n",
        "Cache-Control: public, max-age=3600\r\nVary: Cookie\r\n",
        "ETag: \"1\"\r\n",
    ] {
        let (url, _) = serve(headers);
        let dir = folder();
        let mut a = profile(&dir, None);
        a.get(&url).unwrap();
        fetch(&mut a, &url, &[]);
        drop(a);
        assert_eq!(entries(&dir), 0, "{headers}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// The reply says `public`, but the profile was logged in: it is not stored, and a logged-in profile does not read what another one stored.
#[test]
fn a_logged_in_profile_neither_writes_nor_reads_the_disk() {
    let (url, _) = serve(PUBLIC);
    let dir = folder();
    let body = |cookie| profile(&dir, cookie).get(&url).unwrap().body.clone();
    assert_eq!(body(Some((&url, "sid=1"))), b"0");
    assert_eq!(entries(&dir), 0);
    assert_eq!(body(None), b"1");
    assert_eq!(entries(&dir), 1);
    assert_eq!(body(Some((&url, "sid=2"))), b"2");
    // The control: the disk works, and a profile with no login reads it.
    assert_eq!(body(None), b"1");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_server_on_this_machine_stays_off_the_disk_of_an_agent() {
    let (url, _) = serve(PUBLIC);
    let dir = folder();
    let body = || Client::new().with_disk_cache_for(Some(dir.clone()), false).get(&url).unwrap().body.clone();
    assert_eq!((body(), body(), entries(&dir)), (b"0".to_vec(), b"1".to_vec(), 0));
    std::fs::remove_dir_all(&dir).unwrap();
}
