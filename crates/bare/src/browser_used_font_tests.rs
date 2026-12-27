//! A computed width shares the layout of `offsetWidth`. A web font that arrives between two reads changes no node and no style, so the shared
//! layout must not answer the second read. The page runs against a loopback server.
use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{serve, Reply};
use std::time::Duration;

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");
const PAGE: &str = "<!doctype html><style>@font-face{font-family:L;src:url(l.ttf)} body{margin:0;font:40px L,sans-serif}</style><span id=t style='display:inline-block'>Wilfred AVATAR</span>";

fn width(p: &mut Page, read: &str) -> f64 {
    let b = p.browser().expect("a document");
    let v = b.run_script(&format!("var t = document.getElementById('t'); String({read})")).expect("a value");
    b.it.display(v).parse().expect("a number")
}

#[test]
fn a_computed_width_follows_a_web_font_that_arrives_between_two_reads() {
    let test = || {
        let s = serve(|path| match path {
            "/" => Reply::new(200, Some("text/html"), PAGE),
            "/l.ttf" => Reply::new(200, Some("font/ttf"), LATO),
            _ => Reply::new(404, Some("text/plain"), "no"),
        });
        let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 100)).unwrap();
        let _ = p.wait_load(Duration::from_secs(5));
        p.frame_now();
        let computed = "parseFloat(getComputedStyle(t).width)";
        let before = width(&mut p, computed);
        for _ in 0..800 {
            p.tick();
            if !p.fonts.pending() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!p.fonts.pending(), "the face did not end");
        // No frame between the load and the read.
        let after = width(&mut p, computed);
        assert_ne!(before, after);
        assert_eq!(after.round(), width(&mut p, "t.offsetWidth"));
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(test).unwrap().join().unwrap();
}
