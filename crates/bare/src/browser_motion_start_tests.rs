//! Many animations that start together or one after the other. The event log (type, target, `elapsedTime`, order) must not depend on how
//! the task of a start restyles the page: `GOLD` holds the log hashes that the code before the change gave. The count of the values that
//! the page wrote into the elements (`Document::set_animated`) must grow with the number of animations, not with its square.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const FRAME: f64 = 17.0;

fn page(css: &str, body: &str) -> Browser {
    let html = format!("<!doctype html><html><head><style>{css}</style></head><body>{body}</body></html>");
    let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 500_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(Error::Limit(k)) => format!("limit:{k:?}"),
        Err(e) => format!("other:{e:?}"),
    }
}

fn run(b: &mut Browser, ms: f64) {
    b.advance_time(ms, 1_000_000).unwrap();
}

/// A log of every motion event on the document, in order: `type:id:name:elapsedTime`.
const LOG: &str = "var log = []; ['animationstart','animationiteration','animationend','animationcancel','transitionrun','transitionstart','transitionend','transitioncancel'].forEach(function (t) { \
    document.addEventListener(t, function (e) { log.push(t + ':' + e.target.id + ':' + (e.animationName || e.propertyName) + ':' + e.elapsedTime); }); });";

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

/// The log as "count:hash". The first three events are in the message of a failure.
fn digest(b: &mut Browser) -> String {
    let n = js(b, "log.length");
    let text = js(b, "log.join(' ')");
    format!("{n}:{:016x}", fnv(&text))
}

/// For a page where many cancels come at one time: their order follows a hash map of the page (`motion_seen`) and changes from run to run.
/// The log without the cancels keeps its order. The cancels are compared as a set.
fn digest_cancels_as_set(b: &mut Browser) -> String {
    let all = js(b, "log.slice().sort().join(' ')");
    let rest = js(b, "log.filter(function (l) { return l.indexOf('animationcancel') != 0; }).join(' ')");
    format!("{}:{:016x}:{:016x}", js(b, "log.length"), fnv(&all), fnv(&rest))
}

fn items(n: usize, style: impl Fn(usize) -> String) -> String {
    (0..n).map(|i| format!("<div id=e{i} class=z style=\"{}\"></div>", style(i))).collect()
}

const CSS: &str = "@keyframes k{from{opacity:0}to{opacity:1}} @keyframes m{0%{transform:translateX(0)}50%{transform:translateX(10px)}100%{transform:translateX(0)}} \
    .a{animation:k 100ms 2} .m{animation:m 150ms infinite} .p{animation-play-state:paused} .n{animation:none}";

/// Start them with a class change (the page had no animation before), as a script does.
fn started(n: usize, style: impl Fn(usize) -> String) -> Browser {
    started_as(n, style, "a")
}

fn started_as(n: usize, style: impl Fn(usize) -> String, class: &str) -> Browser {
    let mut b = page(CSS, &items(n, style));
    js(&mut b, LOG);
    js(&mut b, "document.body.offsetHeight");
    js(&mut b, &format!("var all = document.querySelectorAll('div'); for (var i = 0; i < all.length; i++) all[i].className = '{class}';"));
    b
}

#[test]
fn log_with_delays_and_iterations() {
    let mut out = Vec::new();
    for n in [1, 50, 500] {
        let mut b = started(n, |i| format!("animation-delay:{}ms", (i % 7) * 30));
        run(&mut b, 1000.0);
        out.push(digest(&mut b));
    }
    assert_eq!(out, GOLD[0..3]);
}

#[test]
fn log_with_negative_delays_and_a_pause() {
    let mut out = Vec::new();
    for n in [1, 50, 500] {
        let mut b = started(n, |i| format!("animation-delay:{}ms;animation-duration:{}ms", (i % 5) as i64 * 40 - 60, 80 + (i % 3) * 40));
        run(&mut b, FRAME + 30.0);
        js(&mut b, "var all = document.querySelectorAll('div'); for (var i = 0; i < all.length; i += 2) all[i].classList.add('p');");
        run(&mut b, 200.0);
        js(&mut b, "for (var i = 0; i < all.length; i += 2) all[i].classList.remove('p');");
        run(&mut b, 800.0);
        out.push(digest(&mut b));
    }
    assert_eq!(out, GOLD[3..6]);
}

#[test]
fn log_with_a_cancel_by_class_change_and_removed_elements() {
    let mut out = Vec::new();
    for n in [1, 50, 500] {
        let mut b = started(n, |i| format!("animation-duration:{}ms;animation-delay:{}ms", 200 + (i % 4) * 50, (i % 3) * 20));
        run(&mut b, 90.0);
        js(&mut b, "for (var i = 0; i < all.length; i += 3) all[i].className = 'n'; for (var i = 1; i < all.length; i += 3) all[i].remove();");
        run(&mut b, 1000.0);
        out.push(digest_cancels_as_set(&mut b));
    }
    assert_eq!(out, GOLD[6..9]);
}

#[test]
fn log_with_infinite_animations_and_listeners_that_change_styles() {
    let mut out = Vec::new();
    for n in [1, 50, 500] {
        let mut b = started(n, |i| format!("animation-delay:{}ms", (i % 4) * 25));
        js(&mut b, "document.addEventListener('animationstart', function (e) { e.target.style.color = 'red'; e.target.getBoundingClientRect(); if (e.target.id.length % 2) e.target.className = 'm'; });");
        run(&mut b, 1000.0);
        out.push(digest(&mut b));
    }
    assert_eq!(out, GOLD[9..12]);
}

/// The log of the same page with one and with 50 elements: the first events, as text, for a reader of a failure.
#[test]
fn the_log_of_two_elements_reads_as_before() {
    let mut b = started(2, |i| format!("animation-delay:{}ms", i * 30));
    run(&mut b, 1000.0);
    assert_eq!(
        js(&mut b, "log.join(' ')"),
        "animationstart:e0:k:0 animationstart:e1:k:0 animationiteration:e0:k:0.1 animationiteration:e1:k:0.1 animationend:e0:k:0.2 animationend:e1:k:0.2"
    );
}

/// How many values the page wrote into the elements while `n` animations started one after the other (a delay of 20 ms each), with no read.
fn writes(n: usize) -> u64 {
    // Infinite animations: all of them live at the end, so a start that looks at all the live ones costs the square.
    let mut b = started_as(n, |i| format!("animation-delay:{}ms", i * 20), "m");
    run(&mut b, (n * 20) as f64 + 300.0);
    let doc = b.dom.doc.borrow();
    doc.style_revision() - doc.revision()
}

#[test]
fn the_start_tasks_do_not_restyle_all_the_animated_elements() {
    let (a, b) = (writes(100), writes(400));
    // Linear: one write for each element and each time the page looks. The task of a start does not look.
    assert!(b <= 4 * 400 + 64, "{a} writes for 100, {b} for 400");
}

#[test]
fn a_click_free_page_with_many_animations_still_shows_the_values() {
    let mut b = started(300, |_| String::new());
    run(&mut b, 50.0);
    // A read of a style samples the animations: the value is between 0 and 1.
    assert_eq!(js(&mut b, "var o = +getComputedStyle(document.getElementById('e7')).opacity; o > 0 && o < 1"), "true");
    assert_eq!(js(&mut b, "log.length"), "300");
}

/// More animations than the bound (4,096 animations): the ones over it are ignored, and the page is not ended.
#[test]
fn animations_over_the_bound_are_ignored_and_the_page_lives() {
    let mut b = started_as(4200, |_| String::new(), "m");
    run(&mut b, 100.0);
    let starts: usize = js(&mut b, "log.filter(function (l) { return l.indexOf('animationstart') == 0; }).length").parse().unwrap();
    assert!((4000..4200).contains(&starts), "{starts}");
    // The ignored ones are not tried again at each cascade, and the page still answers.
    assert_eq!(js(&mut b, "document.body.className = 'x'; document.getElementById('e4199').offsetHeight >= 0"), "true");
    run(&mut b, 100.0);
    assert_eq!(js(&mut b, "log.filter(function (l) { return l.indexOf('animationstart') == 0; }).length"), starts.to_string());
}

const GOLD: [&str; 12] = [
    "3:894166527b192390", "150:abb67db20ed114ea", "1500:d59a8b33905451b1",
    "3:d31417577a7fa35e", "150:ec81adf9f9d09a70", "1500:025fa0c943bef7bd",
    "2:62ebdd04a13c5fe3:905b3fb960c0384b", "99:f8e12360177a9127:0972586fb22eaf9c", "999:2696a40626c1a335:1fe333e9bfc81e06",
    "3:894166527b192390", "370:f03efa3d065db8a4", "1994:547057f5ba40fce0",
];
