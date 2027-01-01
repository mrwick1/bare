//! `snap::settle` waits once for an animation frame loop that changes much in a frame. After an action it waits two frames for it, and
//! longer while the loop changes more than it did before.

mod common;

use bare::page::Page;
use std::time::{Duration, Instant};

/// A loop that sets 20 attributes in each frame. A click sets `n`, and the loop answers it: `go` in the next frame, `build` with 40 new
/// elements in each of six frames, `timer` with a chain of short timers.
const BODY: &str = "<!DOCTYPE html><title>t</title><p id=o>x</p><div id=c></div><div id=l></div><button onclick='n=1'>go</button>\
<button onclick='n=7'>build</button><button onclick='chain(1)'>timer</button><script>var n=0,k=0,c=document.getElementById('c'),\
l=document.getElementById('l'),o=document.getElementById('o');for(var i=0;i<20;i++)l.appendChild(document.createElement('b'));\
function chain(i){c.appendChild(document.createElement('i'));if(i<5)setTimeout(function(){chain(i+1)},15)}\
function f(){k++;for(var i=0;i<20;i++)l.children[i].setAttribute('a',k);if(n==1){n=0;o.textContent='done'}\
if(n>1){n--;for(var i=0;i<40;i++)c.appendChild(document.createElement('u'))}requestAnimationFrame(f)}requestAnimationFrame(f)</script>";

fn with_page(f: impl FnOnce(&mut Page) + Send + 'static) {
    let origin = common::serve_route(|_, _, _, _| (200, "text/html", BODY.as_bytes().to_vec()));
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut p = Page::open(&format!("{origin}/"), (800, 600)).unwrap();
            let _ = p.wait_load(Duration::from_secs(5));
            assert!(time(&mut p) >= Duration::from_millis(250), "the first settle waits for the loop");
            f(&mut p);
        })
        .unwrap()
        .join()
        .unwrap();
}

fn time(p: &mut Page) -> Duration {
    let t = Instant::now();
    bare_drive::snap::settle(p);
    t.elapsed()
}

fn script(p: &mut Page, js: &str) -> String {
    use bare::eng_new::Peek;
    let b = p.browser().unwrap();
    let v = b.run_script(js).unwrap();
    b.it.display(v)
}

fn click(p: &mut Page, n: usize) {
    let h = p.query_all("button").unwrap()[n];
    p.click(h).unwrap();
}

#[test]
fn an_action_waits_two_frames_for_a_known_loop_and_sees_its_answer() {
    with_page(|p| {
        for _ in 0..3 {
            script(p, "o.textContent='x'; 1");
            click(p, 0);
            let t = time(p);
            assert!(t >= Duration::from_millis(16) && t < Duration::from_millis(200), "after the action {t:?}");
            assert_eq!(script(p, "o.textContent"), "done");
            let t = time(p);
            assert!(t < Duration::from_millis(100), "a second read {t:?}");
        }
    });
}

#[test]
fn a_loop_that_builds_the_answer_is_waited_for() {
    with_page(|p| {
        click(p, 1);
        time(p);
        assert_eq!(script(p, "c.children.length"), "240");
    });
}

#[test]
fn a_chain_of_timers_beside_a_known_loop_is_waited_for() {
    with_page(|p| {
        click(p, 2);
        time(p);
        assert_eq!(script(p, "c.children.length"), "5");
    });
}
