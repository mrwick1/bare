//! Tests of `element.animate()` and `Animation` (`shims/animation.js`, `browser_motion_script.rs`): what the page shows and when it ends.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(css: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>#d{{width:10px;height:10px}}{css}</style></head><body><div id=d></div><p id=p></p></body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    js(&mut b, "var d = document.getElementById('d'), log = []; function g(p) { return getComputedStyle(d)[p] } function x() { return Math.round(d.getBoundingClientRect().left - 8) } 0");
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

/// The text of the error that `src` throws.
fn throws(b: &mut Browser, src: &str) -> String {
    js(b, &format!("try {{ {src}; 'no error' }} catch (e) {{ e.name }}"))
}

#[test]
fn it_moves_and_ends() {
    let mut b = page("");
    js(&mut b, "var a = d.animate([{ transform: 'translateX(0)' }, { transform: 'translateX(100px)' }], 1000); a.onfinish = function (e) { log.push('finish' + e.currentTime + (e.target === a) + a.playState) }; a.finished.then(function (r) { log.push('promise' + (r === a)) }); 0");
    assert_eq!(js(&mut b, "[x(), a.playState, a.currentTime].join()"), "0,running,0");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "[x(), a.currentTime, d.getAttribute('style')].join()"), "25,250,");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "[x(), log.length, d.getAnimations().length].join()"), "75,0,1");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "[x(), log.join(), a.playState, a.currentTime, d.getAnimations().length].join('|')"), "0|promisetrue,finish1000truefinished|finished|1000|0");
}

#[test]
fn the_options_shape_the_time() {
    for (options, at) in [
        ("{ duration: 1000, delay: 200 }", [(100, "10px"), (700, "60px"), (1300, "10px")]),
        ("{ duration: 1000, delay: 200, fill: 'both' }", [(100, "0px"), (700, "60px"), (1300, "120px")]),
        ("{ duration: 200, iterations: 2, direction: 'alternate', fill: 'forwards' }", [(50, "30px"), (250, "90px"), (500, "0px")]),
        ("{ duration: 200, iterations: 1.5, fill: 'forwards' }", [(50, "30px"), (250, "30px"), (500, "60px")]),
        ("{ duration: 200, iterationStart: 0.5, fill: 'forwards' }", [(50, "90px"), (150, "30px"), (500, "60px")]),
        ("{ duration: 200, iterations: Infinity, direction: 'reverse' }", [(50, "90px"), (250, "90px"), (450, "90px")]),
        ("{ duration: 200, delay: -100 }", [(0, "60px"), (50, "90px"), (100, "10px")]),
        ("{ duration: 1000, easing: 'steps(2)' }", [(100, "0px"), (600, "60px"), (1000, "10px")]),
        ("{ duration: 1000, easing: 'linear(0, 1.5 50%, 1)' }", [(500, "180px"), (750, "150px"), (1000, "10px")]),
        ("{ fill: 'forwards' }", [(0, "120px"), (1, "120px"), (2, "120px")]),
    ] {
        let mut b = page("");
        js(&mut b, &format!("d.animate({{ width: ['0px', '120px'] }}, {options}); 0"));
        let mut t = 0;
        for (ms, want) in at {
            run(&mut b, f64::from(ms - t));
            t = ms;
            assert_eq!(js(&mut b, "g('width')"), want, "{options} at {ms}");
        }
    }
}

#[test]
fn the_keyframes_have_both_forms_places_and_easings() {
    for (frames, at, want) in [
        ("{ width: ['0px', '100px', '0px'] }", 250, "50px"),
        ("{ width: ['0px', '100px', '0px'], offset: [0, 0.2] }", 200, "100px"),
        ("[{ width: '0px' }, { width: '100px', offset: 0.8 }, { width: '0px' }]", 400, "50px"),
        ("[{ width: '0px', easing: 'steps(1)' }, { width: '100px' }]", 900, "0px"),
        ("{ width: ['0px', '100px'], easing: 'step-start' }", 100, "100px"),
        // The start is the value of the element.
        ("{ width: '110px' }", 500, "60px"),
        ("[{ width: '5em' }, { width: '10em' }]", 500, "120px"),
        ("[{ width: 0, composite: 'add' }, { width: '100px', composite: 'add' }]", 500, "60px"),
        // A value that is not good, and one that would end its declaration.
        ("{ width: ['nope', '110px'] }", 500, "60px"),
        ("[{ width: '20px' }, { width: '30px;width:900px' }, { width: '40px' }]", 500, "30px"),
        ("null", 500, "10px"),
    ] {
        let mut b = page("#d{font-size:16px}");
        js(&mut b, &format!("d.animate({frames}, 1000); 0"));
        run(&mut b, f64::from(at));
        assert_eq!(js(&mut b, "g('width')"), want, "{frames}");
    }
    let mut b = page("");
    assert_eq!(js(&mut b, "JSON.stringify(d.animate({ marginTop: [1, 2], opacity: 0.5 }, 5).effect.getKeyframes())"), r#"[{"offset":null,"computedOffset":0,"easing":"linear","composite":"auto","marginTop":"1"},{"offset":null,"computedOffset":1,"easing":"linear","composite":"auto","marginTop":"2","opacity":"0.5"}]"#);
}

#[test]
fn a_bad_argument_throws() {
    let mut b = page("");
    for bad in ["d.animate()", "d.animate(5)", "d.animate([{ offset: 2 }])", "d.animate([{ offset: 1 }, { offset: 0 }])", "d.animate(null, { duration: -1 })", "d.animate(null, { duration: 'x' })", "d.animate(null, { easing: 'x' })", "d.animate([{ easing: 'x' }])", "d.animate(null, { fill: 'x' })", "d.animate(null, { iterations: -1 })", "d.animate(null, { delay: NaN })", "Animation()", "new AnimationEffect()", "new Animation(5)", "d.animate({ opacity: 0 }, 9).currentTime = null", "Animation.prototype.play.call({})"] {
        assert_eq!(throws(&mut b, bad), "TypeError", "{bad}");
    }
    assert_eq!(throws(&mut b, "d.animate(null, { duration: 1, iterations: Infinity }).finish()"), "InvalidStateError");
    assert_eq!(throws(&mut b, "d.animate(null, { duration: 1, iterations: Infinity }).reverse()"), "InvalidStateError");
}

#[test]
fn it_stops_moves_and_turns() {
    let mut b = page("");
    js(&mut b, "var a = d.animate({ width: ['0px', '100px'] }, 1000); a.onfinish = function () { log.push('end') }; 0");
    run(&mut b, 300.0);
    js(&mut b, "a.pause(); 0");
    run(&mut b, 5000.0);
    assert_eq!(js(&mut b, "[g('width'), a.playState, a.startTime, log.length].join()"), "30px,paused,,0");
    assert_eq!(js(&mut b, "a.currentTime = 600; g('width')"), "60px");
    js(&mut b, "a.play(); 0");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "[g('width'), a.playState].join()"), "70px,running");
    js(&mut b, "a.reverse(); 0");
    run(&mut b, 200.0);
    assert_eq!(js(&mut b, "[g('width'), a.playbackRate].join()"), "50px,-1");
    js(&mut b, "a.playbackRate = 2; 0");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "g('width')"), "70px");
    run(&mut b, 149.0);
    assert_eq!(js(&mut b, "log.length"), "0");
    run(&mut b, 2.0);
    assert_eq!(js(&mut b, "[log.join(), g('width')].join()"), "end,10px");
    // From the end it plays again, and `finish` ends it now.
    js(&mut b, "a.playbackRate = 1; a.play(); 0");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "g('width')"), "10px");
    js(&mut b, "a.finish(); 0");
    run(&mut b, 0.0);
    assert_eq!(js(&mut b, "[log.join(), a.playState, a.currentTime].join()"), "end,end,finished,1000");
    // A turn runs to the start.
    js(&mut b, "a.reverse(); 0");
    run(&mut b, 250.0);
    assert_eq!(js(&mut b, "g('width')"), "75px");
    run(&mut b, 751.0);
    assert_eq!(js(&mut b, "[log.length, a.currentTime, g('width')].join()"), "3,0,10px");
}

#[test]
fn a_cancel_rejects_and_shows_the_page_again() {
    let mut b = page("");
    js(&mut b, "var a = d.animate({ width: ['0px', '100px'] }, { duration: 1000, fill: 'both' }); a.finished.catch(function (e) { log.push(e.name) }); a.addEventListener('cancel', function (e) { log.push(e.type + e.currentTime) }); 0");
    run(&mut b, 300.0);
    js(&mut b, "a.cancel(); 0");
    run(&mut b, 0.0);
    assert_eq!(js(&mut b, "[log.join(), g('width'), a.playState, a.currentTime, d.getAnimations().length].join('|')"), "AbortError,cancelnull|10px|idle||0");
    // No task of it is left.
    assert_eq!(b.settle_blocker(b.now() + 20.0), None);
    run(&mut b, 2000.0);
    assert_eq!(js(&mut b, "log.length"), "2");
}

#[test]
fn commit_styles_writes_the_attribute() {
    let mut b = page("");
    js(&mut b, "var a = d.animate({ width: ['0px', '100px'], marginLeft: ['0px', '10px'] }, { duration: 1000, fill: 'forwards' }); 0");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "a.commitStyles(); a.cancel(); [d.style.width, d.style.marginLeft, g('width')].join()"), "50px,5px,50px");
}

#[test]
fn it_wins_over_a_transition_and_a_css_animation_but_not_over_important() {
    let mut b = page("@keyframes k{from{width:500px}to{width:500px}} #d{animation:k 9s} ");
    js(&mut b, "g('width'); d.animate({ width: ['0px', '100px'] }, 1000); 0");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "g('width')"), "50px");
    let mut b = page("#d{transition:width 1s linear, height 1s linear} #d.go{width:210px;height:110px}");
    js(&mut b, "g('width'); d.className = 'go'; g('width'); d.animate({ width: ['0px', '100px'] }, 1000); 0");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "[g('width'), g('height')].join()"), "50px,60px");
    let mut b = page("#d{width:7px !important}");
    js(&mut b, "d.animate({ width: ['0px', '100px'] }, 1000); 0");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "g('width')"), "7px");
}

#[test]
fn the_later_one_wins_and_the_one_under_it_goes() {
    let mut b = page("");
    js(&mut b, "for (var i = 0; i < 3000; i++) d.animate({ width: ['0px', i + 'px'] }, { duration: 10, fill: 'forwards' }).onremove = function () { log.push(1) }; 0");
    run(&mut b, 20.0);
    assert_eq!(js(&mut b, "[g('width'), d.getAnimations().length, log.length].join()"), "2999px,1,2999");
}

#[test]
fn an_endless_one_does_not_hold_the_page_and_a_finite_one_does() {
    let mut b = page("");
    js(&mut b, "d.animate({ opacity: [0, 1] }, { duration: 100, iterations: Infinity }); 0");
    run(&mut b, 500.0);
    assert_eq!(b.settle_blocker(b.now() + 20.0), None);
    js(&mut b, "d.animate({ opacity: [0, 1] }, 100); 0");
    assert!(b.settle_blocker(b.now() + 200.0).is_some());
}

#[test]
fn the_lists_the_timeline_and_the_constructors() {
    let mut b = page("");
    js(&mut b, "var p = document.getElementById('p'), a = d.animate({ opacity: 0 }, { duration: 100, id: 'one' }), c = p.animate({ opacity: 0 }, 100); 0");
    assert_eq!(js(&mut b, "[d.getAnimations()[0] === a, document.getAnimations().length, document.body.getAnimations().length, document.body.getAnimations({ subtree: true })[1] === c, a.id].join()"), "true,2,0,true,one");
    run(&mut b, 40.0);
    assert_eq!(js(&mut b, "[a.effect.target === d, a.effect.getComputedTiming().progress, a.effect.getTiming().duration, document.timeline.currentTime - a.startTime, a.timeline === document.timeline].join()"), "true,0.4,100,40,true");
    assert_eq!(js(&mut b, "a.effect.updateTiming({ duration: 80 }); a.effect.getComputedTiming().progress"), "0.5");
    js(&mut b, "var m = new Animation(new KeyframeEffect(d, { width: ['0px', '100px'] }, 1000)); var idle = m.playState; m.play(); 0");
    run(&mut b, 500.0);
    assert_eq!(js(&mut b, "[idle, g('width'), m instanceof EventTarget].join()"), "idle,50px,true");
    assert_eq!(js(&mut b, "m.effect.setKeyframes({ width: ['0px', '10px'] }); g('width')"), "5px");
}

/// All the animations that start between two looks use one cascade of the page.
#[test]
fn many_starts_and_a_removed_element() {
    let mut b = page("");
    js(&mut b, "for (var i = 0; i < 1000; i++) { var e = document.createElement('i'); document.body.append(e); e.animate({ opacity: [0, 1] }, { duration: 100, iterations: Infinity }); if (i > 9) e.remove() } 0");
    run(&mut b, 50.0);
    assert_eq!(js(&mut b, "getComputedStyle(document.querySelector('i')).opacity + ' ' + document.getAnimations().length"), "0.5 10");
}

/// A library asks for the own property before it reads the name (Motion does).
#[test]
fn a_check_of_the_own_property_finds_the_lazy_name() {
    let mut b = page("");
    assert_eq!(js(&mut b, "[Object.hasOwnProperty.call(Element.prototype, 'animate'), Object.hasOwn(Element.prototype, 'nope'), typeof Object.getOwnPropertyDescriptor(Element.prototype, 'ariaBusy'), d.hasOwnProperty('ariaLabel')].join()"), "true,false,object,false");
}

#[test]
fn the_time_stands_still_in_a_frame() {
    let html = "<!doctype html><body><div id=d></div></body>";
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    assert_eq!(js(&mut b, "var a = document.getElementById('d').animate({ width: ['0px', '9000px'] }, 9000), t = document.timeline.currentTime, p = performance.now(); while (performance.now() - p < 2); [document.timeline.currentTime === t, a.startTime === t].join()"), "true,true");
}

#[test]
fn an_effect_with_no_element_has_a_time_and_a_pseudo_element_is_checked() {
    let mut b = page("");
    js(&mut b, "new KeyframeEffect(null, null, 9); var a = new Animation(new KeyframeEffect(null, { width: '5px' }, 100)); a.onfinish = function () { log.push('end') }; a.play(); 0");
    run(&mut b, 99.0);
    assert_eq!(js(&mut b, "log.length"), "0");
    run(&mut b, 1.0);
    assert_eq!(js(&mut b, "log.join() + document.getAnimations().length"), "end0");
    assert_eq!(throws(&mut b, "d.animate(null, { pseudoElement: 'before' })"), "SyntaxError");
    assert_eq!(js(&mut b, "d.animate(null, { duration: 9, pseudoElement: ':before' }).effect.pseudoElement + d.getAnimations().length"), "::before0");
}

/// A start on a page that did not change looks at its own element only, and gives the same values as a look at the whole page.
#[test]
fn a_start_on_a_page_that_did_not_change() {
    for change in ["", "p.className = 'x';"] {
        let mut b = page("#p{width:50%;font-size:20px} body{width:400px;margin:0} .x{color:red}");
        js(&mut b, "var p = document.getElementById('p'); g('width'); d.animate({ height: ['0px', '40px'] }, 100); g('height'); 0");
        run(&mut b, 50.0);
        assert_eq!(js(&mut b, "g('height')"), "20px");
        js(&mut b, &format!("{change} p.animate({{ width: '10em', opacity: 0 }}, 100); 0"));
        assert_eq!(js(&mut b, "getComputedStyle(p).opacity + g('height')"), "120px");
        run(&mut b, 25.0);
        assert_eq!(js(&mut b, "[getComputedStyle(p).width, getComputedStyle(p).opacity, g('height')].join()"), "200px,0.75,30px", "{change}");
        // One more on an element that shows an animation.
        js(&mut b, "p.animate({ width: '0px' }, { duration: 100, composite: 'replace' }); 0");
        run(&mut b, 75.0);
        assert_eq!(js(&mut b, "[getComputedStyle(p).width, getComputedStyle(p).opacity, g('height')].join()"), "50px,1,10px", "{change}");
    }
}
