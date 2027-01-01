//! `shot` of a page whose script always moves something: what moves outside the window is not waited for, what moves in it is.

mod common;

use bare_drive::run::{Options, Redactor, Session};
use std::time::{Duration, Instant};

/// A script that moves the box `#far`, 3,000 px down, on each frame, for ever.
const FAR: &str = "<div style=\"position:absolute;top:3000px;left:0;width:9px;height:9px;background:red\" id=far></div><script>var n=0;function g(){far.style.left=(++n%200)+'px';requestAnimationFrame(g)}g()</script>";
const INTRO: &str = "<div id=a style=\"background:#000;height:0\"></div><script>var t=performance.now();function f(){a.style.height=Math.min(40,(performance.now()-t)/15)+'px';requestAnimationFrame(f)}f()</script>";

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    let page = |s: String| (200, "text/html", format!("<!DOCTYPE html><title>t</title><body style=\"margin:0\"><p>x</p>{s}</body>").into_bytes());
    match target {
        "/far" => page(FAR.into()),
        "/both" => page(format!("{INTRO}{FAR}")),
        "/data" => {
            std::thread::sleep(Duration::from_millis(700));
            (200, "text/plain", b"x".to_vec())
        }
        "/fetch" => page(format!("<div id=a></div>{FAR}<script>fetch('/data').then(r=>r.text()).then(()=>{{a.style.background='#000';a.style.height='40px'}})</script>")),
        // It moves in the window all the time: 1 px for each frame.
        _ => page("<div id=a style=\"background:#000;height:9px;width:9px;position:absolute\"></div><script>var n=0;function f(){a.style.left=++n+'px';requestAnimationFrame(f)}f()</script>".into()),
    }
}

#[test]
fn a_picture_of_the_whole_page_waits_for_what_moves_below_the_window() {
    let opt = Options { size: (300, 120), timeout: Duration::from_secs(5), out: None, window: false, progress: false };
    let mut s = Session::new(&opt);
    let steps = bare_drive::steps::parse(&format!("open {}/far\n", common::serve_route(route)), &Default::default()).unwrap();
    let start = Instant::now();
    assert!(s.step(&steps[0], &opt, &mut Redactor::default()));
    let path = std::env::temp_dir().join(format!("bare-shot-window-{}.png", std::process::id()));
    let mut time = |full| {
        let t = Instant::now();
        s.screenshot(path.clone(), None, full, &Redactor::default()).unwrap();
        t.elapsed()
    };
    let window = time(false);
    time(true);
    // The wait counts from the time when the box began to move.
    let whole = start.elapsed();
    std::fs::remove_file(&path).unwrap();
    assert!(window < Duration::from_millis(800) && whole >= Duration::from_secs(1), "{window:?} {whole:?}");
}

/// Run `open` and `shot x`. Gives the black pixels in the column 5 of `x.png`, the report and the time.
fn run(path: &str) -> (usize, String, Duration) {
    let dir = std::env::temp_dir().join(format!("bare-drive-shot-window-{}-{}", std::process::id(), path.replace('/', "_")));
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
    assert!(!json.contains("not ready"), "{path}: {json}");
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(out.join("x.png")).unwrap())).read_info().unwrap();
    let mut buf = vec![0u8; r.output_buffer_size().unwrap()];
    let f = r.next_frame(&mut buf).unwrap();
    let w = f.width as usize;
    let black = (50..120).filter(|y| buf[(y * w + 5) * 3..][..3] == [0, 0, 0]).count();
    std::fs::remove_dir_all(dir).unwrap();
    (black, json, took)
}

#[test]
fn what_moves_below_the_window_is_not_waited_for() {
    let (_, json, took) = run("/far");
    assert!(took < Duration::from_millis(800), "took {took:?}: {json}");
}

#[test]
fn an_entrance_in_the_window_ends_while_something_moves_below_it() {
    let (black, json, _) = run("/both");
    assert_eq!(black, 40, "{json}");
}

#[test]
fn a_fetch_is_waited_for_while_something_moves_below_the_window() {
    let (black, json, _) = run("/fetch");
    assert_eq!(black, 40, "{json}");
}

#[test]
fn what_moves_in_the_window_for_ever_still_gets_the_second() {
    let (_, json, took) = run("/move");
    assert!(took >= Duration::from_secs(1) && took < Duration::from_millis(2500), "took {took:?}: {json}");
}
