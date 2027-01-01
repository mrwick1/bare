//! A page that nobody uses (`Page::rest`) draws its animation loop at 4 frames per second. It still counts as moving, so the next capture does
//! not wait for it again, and the loop is at full speed at once.

mod common;

use bare::eng_new::Peek;
use bare::page::Page;
use std::time::{Duration, Instant};

const BODY: &str = "<!DOCTYPE html><title>t</title><p id=o>0</p><script>var n=0;(function f(){o.textContent=++n;requestAnimationFrame(f)})()</script>";

fn frames(p: &mut Page) -> i32 {
    let b = p.browser().unwrap();
    let v = b.run_script("n").unwrap();
    b.it.display(v).parse().unwrap()
}

fn ticks(p: &mut Page, ms: u64) -> i32 {
    let (n, end) = (frames(p), Instant::now() + Duration::from_millis(ms));
    while Instant::now() < end {
        p.tick();
        std::thread::sleep(Duration::from_millis(2));
    }
    frames(p) - n
}

#[test]
fn a_page_that_rests_draws_less_and_still_moves() {
    let origin = common::serve_route(|_, _, _, _| (200, "text/html", BODY.as_bytes().to_vec()));
    let run = move || {
        let mut p = Page::open(&format!("{origin}/"), (800, 600)).unwrap();
        let _ = p.wait_load(Duration::from_secs(5));
        let used = ticks(&mut p, 1000);
        let since = p.moving_since().expect("it moves");
        p.rest(true);
        let rested = ticks(&mut p, 2000);
        assert!(rested <= 9 && used > 2 * rested, "{used} frames in 1 s, then {rested} in 2 s");
        assert_eq!(p.moving_since(), Some(since));
        p.rest(false);
        assert_eq!(p.moving_since(), Some(since));
        assert!(ticks(&mut p, 1000) > 2 * rested);
        assert_eq!(p.moving_since(), Some(since));
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(run).unwrap().join().unwrap();
}
