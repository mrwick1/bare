//! A page that opens another page of its site keeps the compiled scripts for it (`Page::keep_codes`). A page of another site gets none.

mod common;

use bare::eng_new::Peek;
use bare::page::Page;
use bare_vex::code_cache;
use std::time::{Duration, Instant};

const PAGE: &str = "<!DOCTYPE html><title>t</title><p id=o></p><script src=/app.js></script>";

fn origin() -> String {
    common::serve_route(|_, target, _, _| match target {
        "/app.js" => (200, "text/javascript", format!("function show(x) {{ o.textContent = x + location.pathname; }} show('at ');/*{}*/", "-".repeat(600)).into_bytes()),
        _ => (200, "text/html", PAGE.as_bytes().to_vec()),
    })
}

fn on_a_page(f: impl FnOnce(String) + Send + 'static) {
    let origin = origin();
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || f(origin)).unwrap().join().unwrap();
}

/// Wait until the page shows `want`, and give how many texts came out of the code cache so far.
fn hits(p: &mut Page, want: &str) -> u64 {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        p.tick();
        if let Some(b) = p.browser() {
            let v = b.run_script("o.textContent").unwrap();
            if b.it.display(v) == want {
                break;
            }
        }
        assert!(Instant::now() < end, "the page does not show {want:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    code_cache::counts().hits
}

#[test]
fn the_next_page_of_the_site_takes_the_code() {
    on_a_page(|origin| {
        let mut p = Page::open(&format!("{origin}/a"), (800, 600)).unwrap();
        assert_eq!(hits(&mut p, "at /a"), 0);
        p.navigate(Some(&format!("{origin}/b"))).unwrap();
        assert_eq!(hits(&mut p, "at /b"), 1, "an address");
        p.browser().unwrap().run_script("location.href = '/c'").unwrap();
        assert_eq!(hits(&mut p, "at /c"), 2, "a navigation of the page");
        p.navigate(None).unwrap();
        assert_eq!(hits(&mut p, "at /c"), 3, "a reload");
    });
}

#[test]
fn a_page_of_another_site_takes_none() {
    on_a_page(|origin| {
        let mut p = Page::open(&format!("{origin}/a"), (800, 600)).unwrap();
        assert_eq!(hits(&mut p, "at /a"), 0);
        p.navigate(Some(&format!("{}/b", origin.replace("127.0.0.1", "localhost")))).unwrap();
        assert_eq!(hits(&mut p, "at /b"), 0);
    });
}

#[test]
fn a_second_open_step_and_a_session_that_ends_keep_the_code() {
    use bare_drive::run::{Options, Session};
    on_a_page(|origin| {
        let opt = || Options { size: (800, 600), timeout: Duration::from_secs(5), out: None, window: false, progress: false };
        let run = |s: &mut Session, page: &str| {
            let src = format!("open {origin}/{page}\nexpect js \"o.textContent === 'at /{page}'\"");
            for step in &bare_drive::steps::parse(&src, &Default::default()).unwrap() {
                assert!(s.step(step, &opt(), &mut Default::default()), "{page}");
            }
            code_cache::counts().hits
        };
        let mut s = Session::new(&opt());
        assert_eq!(run(&mut s, "a"), 0);
        assert_eq!(run(&mut s, "b"), 1);
        s.keep_codes(&format!("{origin}/c"));
        drop(s);
        assert_eq!(run(&mut Session::new(&opt()), "c"), 2);
    });
}
