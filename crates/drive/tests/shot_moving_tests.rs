//! A `shot` of a page that its scripts always change waits 1 s once, not at each picture. An action starts the wait again: the picture
//! shows the end of what the action moves.

mod common;

use std::time::{Duration, Instant};

/// A counter that changes in each frame. The button makes a black box grow to 60 px in 600 ms.
const PAGE: &str = "<!DOCTYPE html><title>t</title><body style='margin:0'><p id=a style='margin:0;height:20px;overflow:hidden'>0</p>\
<button style='height:20px;display:block' onclick='t=performance.now()'>go</button><div id=b style='background:#000;height:0;width:50px'></div>\
<script>var n=0,t=0,b=document.getElementById('b');function f(){document.getElementById('a').textContent=++n;\
if(t)b.style.height=Math.min(60,(performance.now()-t)/10)+'px';requestAnimationFrame(f)}f()</script>";

fn run(name: &str, steps: &str) -> (std::path::PathBuf, Duration) {
    let dir = std::env::temp_dir().join(format!("bare-drive-shot-moving-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("steps");
    let origin = common::serve_route(|_, _, _, _| (200, "text/html", PAGE.as_bytes().to_vec()));
    std::fs::write(&file, format!("open {origin}/\ntimeout 5000\n{steps}")).unwrap();
    let start = Instant::now();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_bare-drive")).args(["--quiet", "--size", "300x120", "--out"]).arg(dir.join("out")).arg(&file).output().unwrap();
    assert_eq!(run.status.code(), Some(0), "{} {}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    (dir, start.elapsed())
}

/// The black rows at x = 25, from y = 40.
fn black(dir: &std::path::Path, name: &str) -> usize {
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(dir.join("out").join(name)).unwrap())).read_info().unwrap();
    let mut buf = vec![0u8; r.output_buffer_size().unwrap()];
    let f = r.next_frame(&mut buf).unwrap();
    let n = f.buffer_size() / (f.width * f.height) as usize;
    (40..f.height as usize).filter(|y| buf[(y * f.width as usize + 25) * n..][..3] == [0, 0, 0]).count()
}

#[test]
fn a_page_that_always_moves_is_waited_for_once() {
    let (dir, took) = run("once", "shot a\nshot b\nshot c\nshot d\nshot e\nshot f\n");
    assert!(took >= Duration::from_secs(1) && took < Duration::from_millis(2800), "six pictures took {took:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_picture_after_an_action_shows_the_end_of_its_movement() {
    let (dir, _) = run("action", "shot a\nclick css=\"button\"\nshot b\n");
    assert_eq!((black(&dir, "a.png"), black(&dir, "b.png")), (0, 60));
    std::fs::remove_dir_all(dir).unwrap();
}
