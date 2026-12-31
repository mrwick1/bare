//! Tests of the times of transitions and animations: `calc()` in a time or a count, and a transition that turns back more than once.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(css: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>{css}</style></head><body><div id=d></div></body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    js(&mut b, "var d = document.getElementById('d'); function g(p) { return getComputedStyle(d)[p] } g('width')");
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

#[test]
fn a_calc_time_runs_the_transition_and_the_animation() {
    for css in [
        "#d{width:0;transition:width calc(.2s * 5) linear} #d.go{width:200px}",
        "#d{width:0;transition:width linear;transition-duration:min(1s, 3000ms)} #d.go{width:200px}",
        "@keyframes k{to{width:200px}} #d{width:0} #d.go{animation:k calc(1200ms - .2s) linear}",
        "@keyframes k{to{width:200px}} #d{width:0} #d.go{animation:k 1s linear;animation-iteration-count:calc(1 * 2)}",
        ":root{--t:.5s} @keyframes k{to{width:200px}} #d{width:0} #d.go{animation:k calc(var(--t) * 2) linear}",
    ] {
        let mut b = page(css);
        js(&mut b, "d.className = 'go'; g('width')");
        run(&mut b, 500.0);
        assert_eq!(js(&mut b, "g('width')"), "100px", "{css}");
    }
}

#[test]
fn the_computed_text_of_a_calc_time_is_a_plain_time() {
    let mut b = page("#d{transition-duration:calc(.2s * 2), calc(1ms - 1s);transition-delay:calc(1ms - 1s);animation-iteration-count:calc(1.5 * 2)}");
    assert_eq!(js(&mut b, "[g('transitionDuration'), g('transitionDelay'), g('animationIterationCount')].join('|')"), "0.4s, 0s|-0.999s|3");
    // A length is no time, and a time is no count.
    let mut b = page("#d{transition-duration:calc(2px * 2);animation-iteration-count:calc(1s * 2)}");
    assert_eq!(js(&mut b, "[g('transitionDuration'), g('animationIterationCount')].join('|')"), "0s|1");
}

/// CSS Transitions 1, "reversing shortening factor". A turn at 50% takes half of the time. A second turn at 20% of that way back takes
/// 0.2 * 0.5 + 0.5 = 0.6 of the time.
#[test]
fn a_second_turn_of_a_transition_is_shortened_too() {
    let mut b = page("#d{width:0;transition:width 1000ms linear} #d.go{width:100px}");
    js(&mut b, "var end = []; d.addEventListener('transitionend', function (e) { end.push(e.elapsedTime) }); d.className = 'go'; g('width')");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "d.className = ''; g('width')"), "50px");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "d.className = 'go'; g('width')"), "40px");
    run(&mut b, 300.0);
    assert_eq!(js(&mut b, "g('width')"), "70px");
    run(&mut b, 301.0);
    assert_eq!(js(&mut b, "g('width') + ' ' + end.join()"), "100px 0.6");
}
