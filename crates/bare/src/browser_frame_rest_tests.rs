//! A page that nobody looks at (`Browser::rest_frames`) runs its animation loop at 4 frames per second, and is at full speed at once when it is used.
use crate::browser::Browser;
use crate::eng_new::Peek;

fn page(script: &str) -> Browser {
    let mut b = Browser::new(bare_html::tree::parse("<!doctype html><body><div id=a></div><div id=box></div></body>"), Default::default(), Default::default(), Default::default()).unwrap();
    b.use_virtual_clock();
    run(&mut b, script);
    b
}

fn run(b: &mut Browser, source: &str) -> String {
    let v = b.run_script(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    b.it.display(v)
}

/// The frames that run in `ms`.
fn frames(b: &mut Browser, ms: f64) -> i32 {
    let n: i32 = run(b, "n").parse().unwrap();
    b.advance_time(ms, 100_000).unwrap();
    run(b, "n").parse::<i32>().unwrap() - n
}

const LOOP: &str = "var n = 0, last = 0; (function f(t) { n++; last = t; a.style.opacity = n % 2; requestAnimationFrame(f); })(0)";

#[test]
fn a_loop_runs_at_4_frames_per_second_while_the_page_rests() {
    let mut b = page(LOOP);
    assert!((59..=61).contains(&frames(&mut b, 1000.0)));
    b.rest_frames(true);
    let n = frames(&mut b, 2000.0);
    assert!((7..=9).contains(&n), "{n}");
    b.rest_frames(false);
    assert_eq!(frames(&mut b, 17.0), 1, "the late frame comes at once");
    assert!((59..=61).contains(&frames(&mut b, 1000.0)));
}

#[test]
fn the_time_of_a_late_frame_is_the_real_time() {
    let mut b = page(LOOP);
    b.rest_frames(true);
    b.advance_time(3000.0, 100_000).unwrap();
    assert_eq!(run(&mut b, "performance.now() - last < 251"), "true");
}

#[test]
fn a_frame_that_is_work_or_that_another_task_asks_for_is_not_late() {
    // Each frame queues a task: not a loop that only draws.
    let mut b = page("var n = 0; (function f() { n++; setTimeout(function () {}, 0); requestAnimationFrame(f); })()");
    b.rest_frames(true);
    assert!((59..=61).contains(&frames(&mut b, 1000.0)));
    // A timer asks for a frame while the loop has a late one.
    let mut b = page(&format!("{LOOP}; var asked, got; setTimeout(function () {{ asked = performance.now(); requestAnimationFrame(function (t) {{ got = t; }}); }}, 1100)"));
    b.rest_frames(true);
    b.advance_time(1500.0, 100_000).unwrap();
    assert_eq!(run(&mut b, "got - asked < 18"), "true");
}

#[test]
fn timers_keep_their_time() {
    let mut b = page(&format!("{LOOP}; var k = 0; setInterval(function () {{ k++; }}, 20)"));
    b.rest_frames(true);
    b.advance_time(1000.0, 100_000).unwrap();
    assert_eq!(run(&mut b, "k"), "50");
}
