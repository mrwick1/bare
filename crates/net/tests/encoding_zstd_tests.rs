//! `Content-Encoding: zstd`: Chrome offers it over https, and a site may answer with it. The body is decoded as it is read.

use bare_net::http::Client;
use bare_url::Url;
use std::io::{Read, Write};
use std::net::TcpListener;

/// A server on this machine that answers one request with `Content-Encoding: zstd` and `body`.
fn serve(body: Vec<u8>) -> Url {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let (mut head, mut byte) = (Vec::new(), [0u8; 1]);
        while !head.ends_with(b"\r\n\r\n") {
            if s.read(&mut byte).unwrap_or(0) == 0 {
                return;
            }
            head.push(byte[0]);
        }
        let mut reply = format!("HTTP/1.1 200 OK\r\nContent-Encoding: zstd\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        reply.extend_from_slice(&body);
        let _ = s.write_all(&reply);
        let _ = s.read(&mut byte);
    });
    Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap()
}

#[test]
fn decodes_a_zstd_body() {
    let text = "bare zstd test body, hello hello hello. ".repeat(200);
    let packed = ruzstd::encoding::compress_to_vec(text.as_bytes(), ruzstd::encoding::CompressionLevel::Fastest);
    assert!(packed.len() < text.len());
    let response = Client::new().get(&serve(packed)).unwrap();
    assert!(!response.encoded());
    assert_eq!(response.body, text.as_bytes());
}

#[test]
fn a_bad_zstd_body_is_an_error_not_a_body() {
    let mut packed = ruzstd::encoding::compress_to_vec(&b"abcdefgh".repeat(500)[..], ruzstd::encoding::CompressionLevel::Fastest);
    let cut = packed.len() / 2;
    packed.truncate(cut);
    assert!(Client::new().get(&serve(packed)).is_err());
}
