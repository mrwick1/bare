//! The `poster` of a `<video>` that has no frame is drawn in its box (`tools/fixtures/img/poster.html`), as an `<img>` of the same picture is.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;

/// Serve `tools/fixtures/img` on a free port. Gives the origin.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_string();
                let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/fixtures/img").join(&path);
                let (status, kind, body) = match std::fs::read(&file) {
                    Ok(b) if !path.contains("..") => (200, if path.ends_with(".html") { "text/html" } else { "image/png" }, b),
                    _ => (404, "text/plain", b"no".to_vec()),
                };
                let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes()).and_then(|_| s.write_all(&body));
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn the_poster_of_a_video_with_no_frame_is_drawn() {
    let dir = std::env::temp_dir().join(format!("bare-drive-poster-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let steps = dir.join("steps");
    std::fs::write(&steps, format!("open {}/poster.html\nexpect css=\"#v\" visible\nshot s\n", serve())).unwrap();
    let out = dir.join("out");
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_bare-drive")).args(["--quiet", "--size", "300x120", "--out", out.to_str().unwrap()]).arg(&steps).output().unwrap();
    assert_eq!(run.status.code(), Some(0), "{} {}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(out.join("s.png")).unwrap())).read_info().unwrap();
    let mut buf = vec![0u8; r.output_buffer_size().unwrap()];
    let f = r.next_frame(&mut buf).unwrap();
    let at = |x: usize, y: usize| buf[(y * f.width as usize + x) * 3..][..3].to_vec();
    std::fs::remove_dir_all(dir).unwrap();
    // The 20 by 10 red picture covers the 100 by 50 box; the page under it is white.
    assert_eq!(at(50, 25), [255, 0, 0], "the poster is not drawn");
    assert_eq!(at(2, 2), [255, 0, 0]);
    assert_eq!(at(50, 80), [255, 255, 255]);
}
