//! A page that closes (`Browser::hide`) runs until the requests of its handlers are done. Nobody sees it, so it has no more rendering steps.

use crate::browser_layout_damage_tests::{js, page};

const PAGE: &str = "<!doctype html><style>@keyframes k { to { transform: translateX(90px) } } #a { width: 9px; height: 9px; animation: k 1s infinite }</style><div id=a></div>";

const SCRIPT: &str = "var n = 0, sized = 0, timers = 0;
(function step() { n++; a.style.height = 9 + n % 7 + 'px'; requestAnimationFrame(step) })();
new ResizeObserver(function () { sized++ }).observe(a);
setInterval(function () { timers++ }, 20);
addEventListener('pagehide', function () { requestAnimationFrame(function () { n += 1000 }) });";

#[test]
fn a_closing_page_runs_its_timers_and_no_frames() {
    let mut p = page(PAGE);
    let b = p.browser().unwrap();
    b.use_virtual_clock();
    b.run_script(SCRIPT).expect("script");
    b.advance_time(200.0, 1000).expect("run");
    let state = "[n, sized, timers].join()";
    let read = |s: String| s.split(',').map(|x| x.parse::<u32>().unwrap()).collect::<Vec<_>>();
    let before = read(js(&mut p, state));
    assert!(before.iter().all(|&x| x > 5), "{before:?}");
    p.browser().unwrap().hide().expect("hide");
    p.browser().unwrap().advance_time(200.0, 1000).expect("run");
    let after = read(js(&mut p, state));
    assert_eq!(after[..2], before[..2], "a frame ran");
    assert_eq!(after[2], before[2] + 10, "the timers go on");
}
