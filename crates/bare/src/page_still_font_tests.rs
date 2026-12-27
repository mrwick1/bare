//! A web font that arrives while a loop runs that changes nothing: the window asks for a frame, and the picture on screen is the one of the font.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use bare_css::font_set::State;
use bare_window::{App, Control};

const FONT: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.woff2");

#[test]
fn a_font_that_arrives_during_a_still_loop_shows() {
    let body = || {
        let server = serve(|path| match path {
            "/" => Reply::new(
                200,
                Some("text/html"),
                "<!doctype html><style>@font-face{font-family:F;src:url(a.woff2);size-adjust:200%} p{font:40px F}</style><p>abab</p><script>(function f() { setTimeout(f, 1) })()</script>",
            ),
            _ => Reply::new(200, Some("font/woff2"), FONT),
        });
        let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (200, 100)).unwrap();
        let _ = p.wait_load(std::time::Duration::from_secs(5));
        let show = |p: &mut Page| {
            let mut out = vec![0; 200 * 100];
            assert!(p.frame(&mut Control::default(), &mut out));
            out
        };
        // The face is taken in by a tick, so this frame has the fallback font. The built-in font has the same letters as the file, so `size-adjust` tells them apart.
        let first = show(&mut p);
        let (mut screen, mut frames, mut after) = (first.clone(), 0, 0);
        for _ in 0..4000 {
            let mut ctl = Control::default();
            App::tick(&mut p, &mut ctl);
            if format!("{ctl:?}").contains("redraw: true") {
                screen = show(&mut p);
                frames += 1;
            }
            after += u32::from(matches!(p.fonts.set().face(0).map(|w| &w.state), Some(State::Loaded(_))));
            if after > 20 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(after > 20, "the font did not load");
        assert!(screen != first, "the picture still has the fallback font");
        assert!(screen == p.paint_fresh().0, "the picture on screen is stale");
        assert!(frames < 10, "the loop changed nothing, but {frames} frames were asked for");
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(body).unwrap().join().unwrap();
}
