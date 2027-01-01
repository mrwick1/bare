//! A plain request goes out while the revocation check of the certificate still runs (`client::connect_early`). No byte of the reply is used
//! before the check passes, and every other request waits for it. The servers are loopback `openssl s_server`s. The leaf comes from an
//! intermediate certificate and names a CRL on a loopback HTTP server, which answers only when the test says so.
//! These tests skip (and say so) when `openssl` is not installed.
//! The harness keeps its keys in /dev/shm, so these tests run on Linux only.
#![cfg(target_os = "linux")]

#[path = "../../../tools/crypto/openssl_harness.rs"]
mod harness;

use bare_net::http::{Client, Request};
use bare_tls::trust_store;
use bare_url::Url;
use harness::{Pki, Server, openssl_available, watch_client};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

macro_rules! need_openssl {
    () => {
        if !openssl_available() {
            eprintln!("skipped: openssl is not installed");
            return;
        }
    };
}

const HEAD_END: &[u8] = b"\r\n\r\n";
const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// Long enough to see that the client sends nothing. The check waits 3 seconds at most.
const QUIET: u64 = 400;
type Got = Result<(u16, Vec<u8>), String>;

struct Site {
    pki: Pki,
    srv: Server,
    client: Client,
    /// The client asked for the CRL.
    asked: Receiver<()>,
    /// Let the CRL server answer.
    answer: Sender<()>,
}

fn openssl(pki: &Pki, args: &[&str]) {
    let out = Command::new("openssl").args(args).current_dir(&pki.dir).output().expect("openssl");
    assert!(out.status.success(), "openssl {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// An intermediate, a leaf for `localhost` that names a CRL, and the CRL. `status`: 200 with the list, or a failure.
fn site(revoked: bool, status: u16, alpn: &str) -> Site {
    let pki = Pki::new();
    let crl = TcpListener::bind("127.0.0.1:0").unwrap();
    let list = format!("http://127.0.0.1:{}/list.crl", crl.local_addr().unwrap().port());
    let file = |name: &str, text: &str| std::fs::write(pki.dir.join(name), text).unwrap();
    file("mid.ext", "basicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid\n");
    file("good.ext", &format!("subjectAltName=DNS:localhost\nbasicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=serverAuth\nauthorityKeyIdentifier=keyid\ncrlDistributionPoints=URI:{list}\n"));
    for (name, ca, serial) in [("mid", "root", "0x1001"), ("good", "mid", "0x1002")] {
        let [key, csr, pem, ext] = ["key", "csr", "pem", "ext"].map(|e| format!("{name}.{e}"));
        openssl(&pki, &["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", &key]);
        openssl(&pki, &["req", "-new", "-key", &key, "-subj", &format!("/CN=Bare {name}"), "-out", &csr]);
        openssl(&pki, &["x509", "-req", "-in", &csr, "-CA", &format!("{ca}.pem"), "-CAkey", &format!("{ca}.key"), "-set_serial", serial, "-sha256", "-extfile", &ext, "-days", "1", "-out", &pem]);
    }
    let serial = if revoked { "1002" } else { "1003" };
    file("index.txt", &format!("R\t491231235959Z\t250101000000Z\t{serial}\tunknown\t/CN=Bare good\n"));
    file("ca.cnf", "[ca]\ndefault_ca=d\n[d]\ndatabase=index.txt\ndefault_md=sha256\ndefault_crl_days=1\n");
    openssl(&pki, &["ca", "-gencrl", "-config", "ca.cnf", "-keyfile", "mid.key", "-cert", "mid.pem", "-out", "list.pem"]);
    openssl(&pki, &["crl", "-in", "list.pem", "-outform", "DER", "-out", "list.crl"]);
    let body = std::fs::read(pki.dir.join("list.crl")).unwrap();
    let (tell, asked) = channel();
    let (answer, go) = channel();
    std::thread::spawn(move || {
        // One fetch for each list: a second one would find nobody.
        let (mut c, _) = crl.accept().unwrap();
        let _ = c.read(&mut [0; 4096]);
        let _ = tell.send(());
        let _ = go.recv();
        let _ = c.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
        let _ = c.write_all(&body);
    });
    let srv = Server::start(&pki, "good", &["-cert_chain", "mid.pem", "-alpn", alpn], true);
    let client = Client::with_roots(trust_store::decode_pem(&pki.root_pem()).unwrap());
    // `with_roots` is for tests and sets no check.
    let _ = Client::new();
    Site { pki, srv, client, asked, answer }
}

impl Site {
    fn url(&self, path: &str) -> Url {
        Url::parse(&format!("https://localhost:{}{path}", self.srv.port)).unwrap()
    }

    fn asked(&self) {
        self.asked.recv_timeout(Duration::from_secs(10)).expect("the client did not ask for the CRL");
    }

    fn get(&self, path: &str) -> JoinHandle<Got> {
        self.send(path, |u| Request::get(u))
    }

    /// Send a request on a thread, with a fork of the client.
    fn send(&self, path: &str, make: impl for<'a> FnOnce(&'a Url) -> Request<'a> + Send + 'static) -> JoinHandle<Got> {
        let (mut c, u, note) = (self.client.fork(), self.url(path), watch_client());
        std::thread::spawn(move || {
            let r = c.send(&make(&u)).map(|r| (r.status, r.body.clone())).map_err(|e| e.to_string());
            *note.lock().unwrap() = Some(harness::client_result(&r));
            r
        })
    }

    /// A plain HTTP server on the same host, which cookies share. Gives the request that it got.
    fn plain_http(&self, extra: &str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let u = Url::parse(&format!("http://localhost:{}/", l.local_addr().unwrap().port())).unwrap();
        let mut c = self.client.fork();
        let t = std::thread::spawn(move || c.get(&u).map(|r| r.status).map_err(|e| e.to_string()));
        let (mut s, _) = l.accept().unwrap();
        let mut head = vec![0; 4096];
        let n = s.read(&mut head).unwrap();
        s.write_all(format!("HTTP/1.1 200 OK\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        assert_eq!(t.join().unwrap(), Ok(200));
        String::from_utf8(head[..n].to_vec()).unwrap()
    }
}

const REPLY: &[u8] = b"HTTP/1.1 200 OK\r\nSet-Cookie: from=reply\r\nContent-Length: 5\r\n\r\nhello";

#[test]
fn a_plain_request_goes_out_during_the_check_and_its_reply_waits() {
    need_openssl!();
    let mut s = site(false, 200, "http/1.1");
    let t = s.get("/page");
    s.asked();
    let head = String::from_utf8(s.srv.expect(HEAD_END)).unwrap();
    assert!(head.starts_with("GET /page HTTP/1.1"), "{head}");
    s.srv.send(REPLY);
    std::thread::sleep(Duration::from_millis(QUIET));
    assert!(!t.is_finished(), "the reply was used before the check ended");
    s.answer.send(()).unwrap();
    assert_eq!(t.join().unwrap(), Ok((200, b"hello".to_vec())));
    assert!(s.plain_http("").contains("from=reply"));
}

#[test]
fn a_revoked_certificate_fails_the_page_and_nothing_of_the_reply_is_used() {
    need_openssl!();
    let mut s = site(true, 200, "http/1.1");
    let t = s.get("/page");
    s.asked();
    s.srv.expect(HEAD_END);
    s.srv.send(REPLY);
    s.answer.send(()).unwrap();
    let e = t.join().unwrap().unwrap_err();
    assert!(e.starts_with("certificate rejected: the certificate is revoked (http://127.0.0.1:"), "{e}");
    assert!(!s.plain_http("").contains("from="), "the cookie of a revoked site was kept");
    // The list is in memory now: the next request fails in the handshake.
    s.srv.reset();
    let e = s.get("/again").join().unwrap().unwrap_err();
    assert!(e.contains("the certificate is revoked"), "{e}");
    assert_eq!(String::from_utf8_lossy(&s.srv.collect(QUIET)), "");
}

/// The request reaches the server only after the check. `revoked`: never.
fn waits(s: &mut Site, t: JoinHandle<Got>, revoked: bool) {
    s.asked();
    let early = s.srv.collect(QUIET);
    assert_eq!(String::from_utf8_lossy(&early), "", "sent before the check ended");
    s.answer.send(()).unwrap();
    if revoked {
        let e = t.join().unwrap().unwrap_err();
        assert!(e.contains("the certificate is revoked"), "{e}");
        assert_eq!(String::from_utf8_lossy(&s.srv.collect(QUIET)), "");
    } else {
        s.srv.expect(HEAD_END);
        s.srv.send(REPLY);
        assert_eq!(t.join().unwrap(), Ok((200, b"hello".to_vec())));
    }
}

#[test]
fn a_request_with_a_cookie_waits_for_the_check() {
    need_openssl!();
    for revoked in [false, true] {
        let mut s = site(revoked, 200, "http/1.1");
        s.plain_http("Set-Cookie: id=7\r\n");
        let t = s.get("/page");
        waits(&mut s, t, revoked);
    }
}

#[test]
fn a_request_with_a_login_a_body_a_query_or_a_header_of_the_page_waits_for_the_check() {
    need_openssl!();
    type Make = for<'a> fn(&'a Url) -> Request<'a>;
    let cases: [(&str, Make); 5] = [
        ("/page", |u| Request { headers: &[("Authorization", "Bearer x")], ..Request::get(u) }),
        ("/page", |u| Request::post(u, &[], b"name=me")),
        ("/page", |u| Request::post(u, &[], b"")),
        ("/page?token=1", |u| Request::get(u)),
        ("/page", |u| Request { headers: &[("X-Token", "1")], ..Request::get(u) }),
    ];
    for (path, make) in cases {
        for revoked in [false, true] {
            let mut s = site(revoked, 200, "http/1.1");
            let t = s.send(path, make);
            waits(&mut s, t, revoked);
        }
    }
}

#[test]
fn a_query_string_in_the_referer_waits_for_the_check() {
    need_openssl!();
    let mut s = site(false, 200, "http/1.1");
    let t = s.send("/page", |u| Request { headers: &[("Referer", "https://a.test/?q=1")], ..Request::get(u) });
    waits(&mut s, t, false);
}

#[test]
fn a_failed_or_a_late_list_lets_the_page_load_as_before() {
    need_openssl!();
    let mut s = site(true, 500, "http/1.1");
    let t = s.get("/page");
    s.asked();
    s.srv.expect(HEAD_END);
    s.srv.send(REPLY);
    s.answer.send(()).unwrap();
    assert_eq!(t.join().unwrap(), Ok((200, b"hello".to_vec())));
    // The list never comes: the wait ends after 3 seconds.
    let mut s = site(true, 200, "http/1.1");
    let (t, start) = (s.get("/page"), Instant::now());
    s.asked();
    s.srv.expect(HEAD_END);
    s.srv.send(REPLY);
    assert_eq!(t.join().unwrap(), Ok((200, b"hello".to_vec())));
    assert!(start.elapsed() >= Duration::from_secs(3), "{:?}", start.elapsed());
}

fn frame(ty: u8, flags: u8, id: u8, payload: &[u8]) -> Vec<u8> {
    [&[0, 0, payload.len() as u8, ty, flags, 0, 0, 0, id], payload].concat()
}

/// The streams of the HEADERS frames in these bytes.
fn requests(mut bytes: &[u8]) -> Vec<u8> {
    let mut ids = Vec::new();
    while bytes.len() >= 9 {
        if bytes[3] == 1 {
            ids.push(bytes[8]);
        }
        bytes = &bytes[9 + usize::from(bytes[1]) * 256 + usize::from(bytes[2])..];
    }
    ids
}

/// The bodies of stream 1 and 3: `:status 200`, then "hello".
fn h2_reply(id: u8) -> Vec<u8> {
    [frame(1, 4, id, &[0x88]), frame(0, 1, id, b"hello")].concat()
}

#[test]
fn over_h2_only_the_plain_requests_go_out_during_the_check() {
    need_openssl!();
    let mut s = site(false, 200, "h2");
    let first = s.get("/page");
    s.asked();
    s.srv.expect(PREFACE);
    s.srv.send(&[frame(4, 0, 0, &[]), h2_reply(1)].concat());
    assert_eq!(requests(&s.srv.collect(QUIET)), [1]);
    // The same connection takes the next requests.
    let login = s.send("/login", |u| Request { headers: &[("Authorization", "Bearer x")], ..Request::get(u) });
    assert_eq!(requests(&s.srv.collect(QUIET)), [0u8; 0]);
    let plain = s.get("/style.css");
    assert_eq!(requests(&s.srv.collect(QUIET)), [3]);
    s.srv.send(&h2_reply(3));
    assert!(!first.is_finished() && !plain.is_finished() && !login.is_finished());
    s.answer.send(()).unwrap();
    for t in [first, plain] {
        assert_eq!(t.join().unwrap(), Ok((200, b"hello".to_vec())));
    }
    assert_eq!(requests(&s.srv.collect(QUIET)), [5]);
    s.srv.send(&h2_reply(5));
    assert_eq!(login.join().unwrap(), Ok((200, b"hello".to_vec())));
}

#[test]
fn over_h2_a_revoked_certificate_fails_every_request() {
    need_openssl!();
    let mut s = site(true, 200, "h2");
    let first = s.get("/page");
    s.asked();
    s.srv.expect(PREFACE);
    s.srv.send(&[frame(4, 0, 0, &[]), h2_reply(1)].concat());
    assert_eq!(requests(&s.srv.collect(QUIET)), [1]);
    let login = s.send("/login", |u| Request { headers: &[("Authorization", "Bearer x")], ..Request::get(u) });
    assert_eq!(requests(&s.srv.collect(QUIET)), [0u8; 0]);
    s.answer.send(()).unwrap();
    for t in [first, login] {
        let e = t.join().unwrap().unwrap_err();
        assert!(e.contains("the certificate is revoked"), "{e}");
    }
    assert_eq!(requests(&s.srv.collect(QUIET)), [0u8; 0]);
    assert!(s.pki.dir.exists());
}
