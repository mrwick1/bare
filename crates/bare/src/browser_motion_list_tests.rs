//! Tests of the CSS transitions and animations in `getAnimations()` (`browser_motion_list.rs`, `shims/animation.js`). The expected values are the ones
//! of Chrome on the same steps.

use crate::browser::*;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const CSS: &str = "@keyframes k { from { opacity: 0; margin-left: 0px } 50% { opacity: .5; animation-timing-function: steps(2) } to { opacity: 1; margin-left: 10px } }
@keyframes z { to { color: red } } @keyframes w { from { width: 0px } to { width: 100px } }
.a { animation: k 100ms 10ms 1 both ease-in, z 200ms } .w { animation: w 1000ms linear } .i { animation: w 1000ms linear infinite } .f { animation: w 100ms linear forwards }
#t { opacity: 1; transition: opacity 100ms linear } #t.o { opacity: 0 }";

fn page() -> Browser {
    let html = format!("<!doctype html><html><head><style>{CSS}</style></head><body><div id=t></div><div id=a></div><div id=b></div></body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    js(
        &mut b,
        "var t = document.getElementById('t'), a = document.getElementById('a'), log = [], x;
         function g(p, e) { return getComputedStyle(e || a)[p] } function out() { return log.splice(0).join() }
         function name(x) { return x.transitionProperty || x.animationName }
         function hear(x) { x.finished.then(function () { log.push('done') }, function (e) { log.push(e.name) }); x.onfinish = function () { log.push('finish') }; x.oncancel = function () { log.push('cancel') } }
         ['transitionend', 'transitioncancel', 'animationstart', 'animationend', 'animationcancel', 'animationiteration'].forEach(function (n) { document.addEventListener(n, function (e) { log.push(n + e.elapsedTime) }) });
         g('opacity', t); 0",
    );
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    use crate::eng_new::Peek;
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => panic!("{src}: {e:?}"),
    }
}

fn run(b: &mut Browser, ms: f64) {
    b.advance_time(ms, 1000).unwrap();
}

#[test]
fn the_list_has_the_css_ones_first() {
    let mut b = page();
    js(&mut b, "var s = document.getElementById('b').animate({ width: ['0px', '9px'] }, 50); a.className = 'a'; t.className = 'o'; var l = document.getAnimations(); 0");
    assert_eq!(js(&mut b, "l.map(function (x) { return x.constructor.name + ':' + (name(x) || '') + ':' + x.playState + x.currentTime }).join()"), "CSSTransition:opacity:running0,CSSAnimation:k:running0,CSSAnimation:z:running0,Animation::running0");
    assert_eq!(js(&mut b, "[document.getAnimations()[0] === l[0], t.getAnimations()[0] === l[0], a.getAnimations().length, document.body.getAnimations().length, document.body.getAnimations({ subtree: true }).length, l[1] instanceof Animation, String(l[1]), l[1].effect.target === a].join()"), "true,true,2,0,4,true,[object CSSAnimation],true");
    assert_eq!(js(&mut b, "try { new CSSAnimation() } catch (e) { e.message }"), "Failed to construct 'CSSAnimation': Illegal constructor");
}

#[test]
fn an_effect_has_the_values_and_the_timing() {
    let mut b = page();
    js(&mut b, "a.className = 'a'; t.className = 'o'; var l = document.getAnimations(); function k(x) { return x.effect.getKeyframes().map(function (f) { return [f.offset, f.easing, f.composite, f.opacity, f.marginLeft].join(' ') }).join() } function m(x) { x = x.effect.getTiming(); return [x.delay, x.duration, x.iterations, x.fill, x.easing].join() } 0");
    assert_eq!(js(&mut b, "k(l[0])"), "0 linear auto 1 ,1 linear auto 0 ");
    assert_eq!(js(&mut b, "k(l[1])"), "0 ease-in auto 0 0px,0.5 steps(2) auto 0.5 ,1 ease-in auto 1 10px");
    assert_eq!(js(&mut b, "[m(l[0]), m(l[1])].join('|')"), "0,100,1,backwards,linear|10,100,1,both,linear");
}

#[test]
fn the_end_settles_the_promise_before_the_css_event() {
    let mut b = page();
    js(&mut b, "t.className = 'o'; x = t.getAnimations()[0]; hear(x); 0");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "[out(), x.playState, x.currentTime, t.getAnimations().length].join('|')"), "done,transitionend0.1,finish|finished|100|0");
    js(&mut b, "a.className = 'f'; x = a.getAnimations()[0]; hear(x); 0");
    run(&mut b, 150.0);
    assert_eq!(js(&mut b, "[out(), x.playState, a.getAnimations().length, g('width')].join('|')"), "animationstart0,done,animationend0.1,finish|finished|1|100px");
    // The name goes: no CSS event, since the page heard of the end.
    js(&mut b, "a.className = ''; g('width'); 0");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "[out(), x.playState, x.currentTime].join('|')"), "cancel|idle|");
}

#[test]
fn a_script_stops_seeks_and_plays() {
    let mut b = page();
    js(&mut b, "a.className = 'w'; x = a.getAnimations()[0]; hear(x); x.pause(); x.currentTime = 250; 0");
    run(&mut b, 5000.0);
    assert_eq!(js(&mut b, "[out(), x.playState, x.startTime, g('width')].join('|')"), "animationstart0|paused||25px");
    // `animation-play-state` does not count after `pause()`.
    assert_eq!(js(&mut b, "a.style.animationPlayState = 'paused'; g('width'); a.style.animationPlayState = 'running'; g('width'); x.playState"), "paused");
    js(&mut b, "x.play(); x.playbackRate = 2; 0");
    run(&mut b, 125.0);
    assert_eq!(js(&mut b, "[x.currentTime, g('width')].join()"), "500,50px");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "[out(), x.playState, g('width') !== '100px'].join('|')"), "done,animationend1,finish|finished|true");
    // It plays again, with its events.
    js(&mut b, "x.playbackRate = 1; 0");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "[out(), x.playState].join('|')"), "|finished");
    js(&mut b, "x.play(); 0");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "[out(), g('width'), a.getAnimations()[0] === x].join('|')"), "animationstart1|10px|true");
    js(&mut b, "x.finish(); 0");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "out()"), "finish,animationend1");
}

#[test]
fn the_play_state_of_the_style_counts() {
    let mut b = page();
    js(&mut b, "a.className = 'w'; x = a.getAnimations()[0]; 0");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "a.style.animationPlayState = 'paused'; [x.playState, x.currentTime].join()"), "paused,100");
    run(&mut b, 300.0);
    assert_eq!(js(&mut b, "a.style.animationPlayState = 'running'; [x.playState, x.currentTime].join()"), "running,100");
}

#[test]
fn a_cancel_of_a_script_and_of_the_page() {
    let mut b = page();
    js(&mut b, "a.className = 'i'; x = a.getAnimations()[0]; x.pause(); 0");
    run(&mut b, 1.0);
    js(&mut b, "x.currentTime = 3000; 0");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "out()"), "animationstart0,animationiteration3");
    js(&mut b, "a.className = ''; g('width'); a.className = 'i'; x = a.getAnimations()[0]; 0");
    run(&mut b, 0.0);
    js(&mut b, "out(); hear(x); 0");
    run(&mut b, 1500.0);
    assert_eq!(js(&mut b, "x.cancel(); [x.playState, x.currentTime, a.getAnimations().length, g('width') !== '50px'].join()"), "idle,,0,true");
    run(&mut b, 50.0);
    assert_eq!(js(&mut b, "out()"), "animationiteration1,AbortError,cancel,animationcancel1");
    // It plays again with its events, and stops when the element drops the name.
    assert_eq!(js(&mut b, "x.play(); x.pause(); x.currentTime = 500; [g('width'), a.getAnimations().length].join()"), "50px,1");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "out()"), "animationstart0");
    js(&mut b, "x.cancel(); x.play(); 0");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "[out(), g('width')].join('|')"), "cancel,animationcancel0.5,animationstart0|10px");
    js(&mut b, "a.className = ''; g('width'); 0");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "[x.playState, g('width') !== '10px', a.getAnimations().length].join()"), "idle,true,0");
    // The page takes a running one away.
    js(&mut b, "out(); a.className = 'i'; x = a.getAnimations()[0]; hear(x); 0");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "a.className = ''; x.playState"), "idle");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "out()"), "animationstart0,AbortError,cancel,animationcancel0.25");
}

#[test]
fn a_transition_stops_turns_and_ends() {
    let mut b = page();
    js(&mut b, "t.className = 'o'; x = t.getAnimations()[0]; hear(x); x.pause(); x.currentTime = 25; 0");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "[out(), g('opacity', t)].join('|')"), "|0.75");
    js(&mut b, "x.reverse(); 0");
    run(&mut b, 24.0);
    assert_eq!(js(&mut b, "[g('opacity', t), x.playState].join()"), "0.99,running");
    run(&mut b, 2.0);
    assert_eq!(js(&mut b, "[out(), g('opacity', t), t.getAnimations().length].join('|')"), "done,transitionend0,finish|0|0");
    js(&mut b, "t.className = ''; x = t.getAnimations()[0]; hear(x); x.cancel(); 0");
    assert_eq!(js(&mut b, "[g('opacity', t), x.playState].join()"), "1,idle");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "out()"), "AbortError,cancel,transitioncancel0");
}

#[test]
fn a_new_timing_shows_and_goes_with_the_name() {
    let mut b = page();
    js(&mut b, "a.className = 'i'; x = a.getAnimations()[0]; x.pause(); x.currentTime = 100; x.effect.updateTiming({ duration: 200 }); 0");
    assert_eq!(js(&mut b, "[g('width'), x.currentTime, a.getAnimations()[0] === x].join()"), "50px,100,true");
    assert_eq!(js(&mut b, "a.className = ''; g('width'); [x.playState, a.getAnimations().length].join()"), "idle,0");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "g('width') !== '50px'"), "true");
}
