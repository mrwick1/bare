//! `shot` on a page whose script runs on every look (an animation frame loop, a 16 ms interval, a 0 ms timeout loop): the page is ready
//! `IDLE_GRACE` after its last change, and 1 s after the first quiet look at the latest. A page that still loads something, or has no content yet, is waited for.

mod common;

use std::time::{Duration, Instant};

const RAF: &str = "function f(){requestAnimationFrame(f)}requestAnimationFrame(f)";

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let page = |s: String| (200, "text/html", format!("<!DOCTYPE html><title>t</title><body style=\"margin:0\">{s}</body>").into_bytes());
    match target {
        "/slow.png" => {
            std::thread::sleep(Duration::from_millis(700));
            (200, "image/png", vec![137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,1,0,0,0,1,8,2,0,0,0,144,119,83,222,0,0,0,12,73,68,65,84,120,156,99,248,207,192,0,0,3,1,1,0,201,254,146,239,0,0,0,0,73,69,78,68,174,66,96,130])
        }
        "/data" => {
            std::thread::sleep(Duration::from_millis(700));
            (200, "text/plain", b"x".to_vec())
        }
        "/interval" => page("<p>x</p><script>setInterval(function(){},16)</script>".into()),
        "/timeout" => page("<p>x</p><script>function f(){setTimeout(f,0)}f()</script>".into()),
        "/picture" => page(format!("<p>x</p><img src=/slow.png width=5 height=5><script>{RAF}</script>")),
        "/fetch" => page(format!("<p>x</p><div id=a></div><script>{RAF};fetch('/data').then(function(r){{return r.text()}}).then(function(){{var a=document.getElementById('a');a.style.background='#000';a.style.height='40px'}})</script>")),
        "/late" => page(format!("<script>{RAF};setTimeout(function(){{var a=document.createElement('div');a.style.background='#000';a.style.height='40px';a.textContent='hi';document.body.appendChild(a)}},500)</script>")),
        "/intro" => page("<p>x</p><div id=a style=\"background:#000;height:0\"></div><script>var a=document.getElementById('a'),t=performance.now();function f(){a.style.height=Math.min(40,(performance.now()-t)/15)+'px';requestAnimationFrame(f)}f()</script>".into()),
        "/counter" => page("<p id=a>0</p><script>var n=0;function f(){document.getElementById('a').textContent=++n;requestAnimationFrame(f)}f()</script>".into()),
        "/static" => page("<p>x</p>".into()),
        _ => page(format!("<p>x</p><script>{RAF}</script>")),
    }
}

/// Run `open`, `timeout 5000` and `shot x`. Gives the pixels of `x.png` (width, `0xRRGGBB`), the JSON and the time.
fn run(path: &str) -> (usize, Vec<u32>, String, Duration) {
    let dir = std::env::temp_dir().join(format!("bare-drive-shot-settle-{}-{}", std::process::id(), path.replace('/', "_")));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("steps");
    std::fs::write(&file, format!("open {}{path}\ntimeout 5000\nshot x\n", common::serve_route(route))).unwrap();
    let out = dir.join("out");
    let start = Instant::now();
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_bare-drive")).args(["--quiet", "--size", "300x120", "--out", out.to_str().unwrap()]).arg(&file).output().unwrap();
    let took = start.elapsed();
    let json = String::from_utf8_lossy(&run.stdout).to_string();
    assert_eq!(run.status.code(), Some(0), "{json} {}", String::from_utf8_lossy(&run.stderr));
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(out.join("x.png")).unwrap())).read_info().unwrap();
    let mut buf = vec![0u8; r.output_buffer_size().unwrap()];
    let f = r.next_frame(&mut buf).unwrap();
    let px = buf[..f.buffer_size()].chunks_exact(3).map(|p| u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])).collect();
    std::fs::remove_dir_all(dir).unwrap();
    (f.width as usize, px, json, took)
}

fn fast(path: &str) {
    let (_, _, json, took) = run(path);
    assert!(took < Duration::from_millis(2500), "{path} took {took:?}: {json}");
    assert!(!json.contains("not ready"), "{path}: {json}");
}

#[test]
fn a_frame_loop_ends_the_shot_after_the_grace() {
    fast("/");
}

#[test]
fn a_16_ms_interval_ends_the_shot_after_the_grace() {
    fast("/interval");
}

#[test]
fn a_0_ms_timeout_loop_ends_the_shot_after_the_grace() {
    fast("/timeout");
}

#[test]
fn a_counter_that_never_stops_ends_the_shot() {
    fast("/counter");
}

#[test]
fn an_entrance_animation_of_600_ms_is_done_in_the_picture() {
    let (w, px, json, _) = run("/intro");
    // The box starts under the paragraph and is 40 px high at the end.
    assert_eq!((0..120).filter(|y| px[y * w + 150] == 0).count(), 40, "{json}");
}

#[test]
fn a_static_page_is_not_slower() {
    fast("/static");
}

#[test]
fn a_picture_that_loads_under_a_frame_loop_is_waited_for() {
    let (_, _, json, took) = run("/picture");
    assert!(took >= Duration::from_millis(650), "took {took:?}: {json}");
    assert!(!json.contains("not ready"), "{json}");
}

#[test]
fn a_slow_fetch_under_a_frame_loop_is_in_the_picture() {
    let (w, px, json, _) = run("/fetch");
    // The box starts under the paragraph (at about 50) and is 40 px high.
    assert_eq!(px[70 * w + 5], 0, "{json}");
}

#[test]
fn content_added_after_500_ms_under_a_frame_loop_is_in_the_picture() {
    let (w, px, json, _) = run("/late");
    assert_eq!(px[30 * w + 150], 0, "{json}");
    assert!(!json.contains("body empty"), "{json}");
}
