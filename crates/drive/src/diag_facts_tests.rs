//! The `facts:` section of `Session::diagnose`: what the page loaded, what layout waits for, and no query string in a URL.

use crate::run::{Options, Redactor, Session};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

/// A server for the pages of the tests. `/never` takes the request and never answers.
fn serve() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for mut s in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
            let body = match path.split('?').next().unwrap_or("") {
                "/never" => {
                    held.push(s);
                    continue;
                }
                "/reload" => "<!doctype html><p>hi</p><script>if(!sessionStorage.getItem('r')){sessionStorage.setItem('r','1');location.reload();}</script>",
                "/late" => "<!doctype html><p>hi</p><script>var l=document.createElement('link');l.rel='stylesheet';l.media='screen';l.href='/never?k=1';document.head.appendChild(l)</script>",
                "/sheet" => "<!doctype html><link rel=stylesheet href='/never?k=1'><p>hi</p>",
                _ => "<!doctype html><title>t</title><p>x</p>",
            };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        }
    });
    format!("http://127.0.0.1:{port}")
}

/// Open `url`, then give the `facts:` lines of `diagnose`.
fn facts(url: String) -> String {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let opt = Options { size: (800, 600), timeout: Duration::from_secs(3), out: None, window: false, progress: false };
            let mut red = Redactor::default();
            let mut s = Session::new(&opt);
            let step = crate::steps::parse(&format!("open {url}"), &Default::default()).unwrap().remove(0);
            s.step(&step, &opt, &mut red);
            let text = s.diagnose(&red, &crate::diag::Sections { facts: true, ..Default::default() }).unwrap();
            let at = text.find("facts:").unwrap_or_else(|| panic!("no facts section:\n{text}"));
            text[at..].lines().take_while(|l| l.starts_with("facts:") || l.starts_with("  ")).collect::<Vec<_>>().join("\n")
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_plain_page_is_one_document_and_renders() {
    let f = facts(format!("{}/plain?token=abc", serve()));
    assert!(f.contains("documents 1") && f.contains("render ok"), "{f}");
    assert!(f.contains("url http://127.0.0.1:") && f.contains("/plain\n") && !f.contains("token") && !f.contains("abc"), "{f}");
}

#[test]
fn a_page_that_reloads_itself_is_two_documents() {
    let f = facts(format!("{}/reload", serve()));
    assert!(f.contains("documents 2"), "{f}");
    assert!(f.contains("reload (location.reload"), "{f}");
}

#[test]
fn a_stylesheet_that_never_comes_shows_as_a_wait() {
    let f = facts(format!("{}/sheet", serve()));
    assert!(f.contains("render waiting for stylesheet"), "{f}");
    assert!(f.ends_with("stylesheet missing /never") && !f.contains("k=1"), "{f}");
}

/// A script added the sheet, so the page draws without it.
#[test]
fn a_late_stylesheet_that_never_comes_shows_as_missing() {
    let f = facts(format!("{}/late", serve()));
    assert!(f.contains("render ok") && f.contains("stylesheet missing /never\n") && !f.contains("k=1"), "{f}");
}
