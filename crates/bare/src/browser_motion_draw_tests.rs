//! Tests of `browser_motion_draw`: what `getComputedStyle` and the boxes show in the middle of a transition or an animation.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(css: &str, body: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>{css}</style></head><body>{body}</body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    js(&mut b, "var d = document.getElementById('d'); function g(p) { return getComputedStyle(d)[p] } d.getBoundingClientRect(); 0");
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{src}: {e:?}"),
    }
}

fn run(b: &mut Browser, ms: f64) {
    b.advance_time(ms, 1000).unwrap();
}

fn num(b: &mut Browser, src: &str) -> f64 {
    let t = js(b, src);
    t.trim_end_matches("px").parse().unwrap_or_else(|_| panic!("{src} = {t}"))
}

#[track_caller]
fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by, "{a} is not near {b}");
}

/// The style is read at once, so the transition starts at 1000 and the times are exact.
#[test]
fn a_transition_shows_the_values_between() {
    let mut b = page("#d{width:100px;height:10px;opacity:1;color:rgb(0,0,0);transition:all 1000ms linear}", "<div id=d></div>");
    js(&mut b, "d.style.width = '200px'; d.style.opacity = '0'; d.style.color = 'rgb(200,100,0)'; g('width')");
    assert_eq!(js(&mut b, "g('width') + g('opacity')"), "100px1");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "g('width') + ' ' + g('opacity') + ' ' + g('color')"), "125px 0.75 rgb(50, 25, 0)");
    assert_eq!(js(&mut b, "d.getBoundingClientRect().width"), "125");
    run(&mut b, 800.0);
    assert_eq!(js(&mut b, "g('width') + ' ' + g('opacity') + ' ' + g('color')"), "200px 0 rgb(200, 100, 0)");
    assert_eq!(js(&mut b, "d.getAttribute('style')"), "width: 200px; opacity: 0; color: rgb(200,100,0);");
}

#[test]
fn a_transition_that_turns_back_goes_on_from_its_value_and_takes_less_time() {
    let mut b = page("#d{width:100px;transition:width 1000ms linear}", "<div id=d></div>");
    js(&mut b, "d.style.width = '200px'; g('width')");
    run(&mut b, 400.0);
    js(&mut b, "d.style.width = '100px'; g('width')");
    assert_eq!(js(&mut b, "g('width')"), "140px");
    run(&mut b, 200.0);
    near(num(&mut b, "g('width')"), 120.0, 0.1);
    run(&mut b, 210.0);
    assert_eq!(js(&mut b, "g('width')"), "100px");
}

#[test]
fn children_inherit_the_value_between() {
    let mut b = page("#d{font-size:10px;transition:font-size 1000ms linear} #c{width:2em}", "<div id=d><p id=c></p></div>");
    js(&mut b, "d.style.fontSize = '20px'; g('fontSize')");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "getComputedStyle(document.getElementById('c')).width"), "30px");
}

#[test]
fn an_animation_runs_its_steps_with_direction_and_count() {
    let mut b = page("@keyframes k{from{width:0px}50%{width:100px}to{width:300px}} #d{width:7px;animation:k 1000ms linear 2 alternate}", "<div id=d></div>");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "g('width')"), "50px");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "g('width')"), "200px");
    // The second iteration runs backwards: 1250 ms is the place 0.75.
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "g('width')"), "200px");
    run(&mut b, 800.0);
    assert_eq!(js(&mut b, "g('width')"), "7px");
}

#[test]
fn fill_modes_show_the_ends() {
    let mut b = page("@keyframes k{from{width:10px}to{width:50px}} #d{width:7px;animation:k 100ms 100ms linear both}", "<div id=d></div>");
    assert_eq!(js(&mut b, "g('width')"), "10px");
    run(&mut b, 5000.0);
    assert_eq!(js(&mut b, "g('width')"), "50px");
    js(&mut b, "d.style.animation = 'none'");
    assert_eq!(js(&mut b, "g('width')"), "7px");
}

#[test]
fn a_missing_step_is_the_value_of_the_element_and_important_wins() {
    let mut b = page("@keyframes k{to{width:200px;height:200px}} #d{width:100px;height:10px!important;animation:k 1000ms linear}", "<div id=d></div>");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "g('width') + ' ' + g('height')"), "150px 10px");
}

#[test]
fn steps_read_variables_shorthands_and_their_own_timing() {
    let mut b = page(
        "@keyframes k{from{margin:0px;animation-timing-function:steps(2,end)}to{margin:var(--m)}} #d{--m:40px;animation:k 1000ms}",
        "<div id=d></div>",
    );
    run(&mut b, 400.0);
    assert_eq!(js(&mut b, "g('marginLeft')"), "0px");
    run(&mut b, 200.0);
    assert_eq!(js(&mut b, "g('marginLeft') + g('marginTop')"), "20px20px");
}

#[test]
fn a_spinner_turns_through_the_whole_circle() {
    let mut b = page("@keyframes k{to{transform:rotate(360deg)}} #d{width:10px;height:10px;animation:k 1000ms linear infinite}", "<div id=d></div>");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "g('transform')"), "matrix(0, 1, -1, 0, 0, 0)");
    run(&mut b, 10_000.0);
    assert_eq!(js(&mut b, "g('transform')"), "matrix(0, 1, -1, 0, 0, 0)");
}

#[test]
fn a_paused_animation_stands_still_and_goes_on() {
    let mut b = page("@keyframes k{from{width:0px}to{width:100px}} #d{animation:k 1000ms linear}", "<div id=d></div>");
    js(&mut b, "var ends = 0; d.addEventListener('animationend', function () { ends++ }); 0");
    run(&mut b, 200.0);
    js(&mut b, "d.style.animationPlayState = 'paused'; g('width')");
    run(&mut b, 3000.0);
    assert_eq!(js(&mut b, "g('width') + ends"), "20px0");
    js(&mut b, "d.style.animationPlayState = 'running'; g('width')");
    run(&mut b, 300.0);
    assert_eq!(js(&mut b, "g('width') + ends"), "50px0");
    run(&mut b, 600.0);
    assert_eq!(js(&mut b, "ends"), "1");
}

#[test]
fn composition_adds_to_the_value_of_the_element() {
    let mut b = page("@keyframes k{from{width:0px}to{width:100px}} #d{width:50px;animation:k 1000ms linear;animation-composition:add}", "<div id=d></div>");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "g('width')"), "100px");
}

#[test]
fn a_change_of_the_page_does_not_start_the_animation_again() {
    let mut b = page("@keyframes k{from{width:0px}to{width:100px}} #d{animation:k 1000ms linear}", "<div id=d></div><p id=p></p>");
    run(&mut b, 300.0);
    js(&mut b, "document.getElementById('p').className = 'x'; g('width')");
    run(&mut b, 200.0);
    assert_eq!(js(&mut b, "g('width')"), "50px");
}

/// Reading the page again and again while an animation runs, or after it, must not make work: a driver waits until the page is quiet.
#[test]
fn a_read_of_the_page_queues_no_task() {
    for css in ["1000ms linear infinite", "100ms linear both", "100ms linear", "1000ms linear paused"] {
        let mut b = page(&format!("@keyframes k{{from{{width:0px}}to{{width:100px}}}} #d{{animation:k {css}}}"), "<div id=d>text</div>");
        run(&mut b, 200.0);
        for _ in 0..5 {
            run(&mut b, 20.0);
            js(&mut b, "document.body.innerText");
            assert_eq!(b.settle_blocker(b.now() + 20.0), None, "{css}");
            let ran = b.advance_time(0.0, 1000).unwrap().ran;
            assert_eq!((ran, b.settle_blocker(b.now() + 20.0)), (0, None), "{css}");
        }
    }
}
