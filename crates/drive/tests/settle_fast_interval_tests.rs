//! An interval faster than a frame holds the settle until its runs changed nothing for 300 ms. Then it is a poll, and an action does not
//! wait for it.

mod common;

use bare::page::Page;
use std::time::{Duration, Instant};

/// An interval of 10 ms that does nothing. One button makes it type four letters, one for each run. The other button adds an element at once.
const BODY: &str = "<!DOCTYPE html><title>t</title><p id=o></p><button onclick='n=4'>type</button><button onclick='other()'>other</button>\
<script>var n=0,o=document.getElementById('o');function other(){document.body.appendChild(document.createElement('i'))}\
setInterval(function(){if(n>0){n--;o.textContent+='x'}},10)</script>";

fn with_page(f: impl FnOnce(&mut Page) + Send + 'static) {
    let origin = common::serve_route(|_, _, _, _| (200, "text/html", BODY.as_bytes().to_vec()));
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let mut p = Page::open(&format!("{origin}/"), (800, 600)).unwrap();
            let _ = p.wait_load(Duration::from_secs(5));
            time(&mut p);
            // The interval has its 300 ms.
            let end = Instant::now() + Duration::from_millis(500);
            while Instant::now() < end {
                p.tick();
                std::thread::sleep(Duration::from_millis(2));
            }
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

fn click(p: &mut Page, n: usize) {
    let h = p.query_all("button").unwrap()[n];
    p.click(h).unwrap();
}

#[test]
fn an_action_does_not_wait_for_an_interval_that_changes_nothing() {
    with_page(|p| {
        for _ in 0..3 {
            click(p, 1);
            let t = time(p);
            assert!(t < Duration::from_millis(150), "{t:?}");
        }
    });
}

#[test]
fn an_interval_that_works_again_is_waited_for() {
    use bare::eng_new::Peek;
    with_page(|p| {
        click(p, 0);
        time(p);
        let b = p.browser().unwrap();
        let v = b.run_script("o.textContent").unwrap();
        assert_eq!(b.it.display(v), "xxxx");
    });
}
