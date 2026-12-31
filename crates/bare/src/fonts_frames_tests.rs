//! A driver that waits for the faces of a page lays it out once for all of them, and not once for each one.
use crate::browser_session::SessionConfig;
use crate::images_lazy_tests::eval;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};

const WOFF2: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.woff2");

fn run(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// Wait as `shot` does. Gives how many frames were made.
fn quiet(p: &mut Page) -> u64 {
    let from = p.epoch;
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut calm = 0;
    while calm < 3 {
        assert!(std::time::Instant::now() < end, "the page does not end its loads");
        let ran = p.tick().0;
        calm = if ran || p.images_pending() || p.fonts_pending() { 0 } else { calm + 1 };
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    p.epoch - from
}

#[test]
fn one_frame_for_all_the_faces_that_load() {
    run(|| {
        let css: String = (0..5).map(|i| format!("@font-face{{font-family:F{i};src:url(f{i})}}#p{i}{{font:20px F{i}}}")).collect();
        let html = format!("<!doctype html><style>{css}</style><p><b id=p0>ab</b><b id=p1>ab</b><b id=p2>ab</b><b id=p3>ab</b><b id=p4>ab</b><script>p0.offsetWidth</script>");
        let server = serve(move |path| match path.strip_prefix("/f") {
            Some(i) => {
                std::thread::sleep(std::time::Duration::from_millis(60 * i.parse::<u64>().unwrap()));
                Reply::new(200, Some("font/woff2"), WOFF2)
            }
            None => Reply::new(200, Some("text/html"), html.clone()),
        });
        let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (300, 100)).unwrap();
        let _ = p.wait_load(std::time::Duration::from_secs(5));
        let frames = quiet(&mut p);
        assert!((1..=2).contains(&frames), "{frames} frames for 5 faces");
        // The last frame has the last face: all five have the same width.
        assert!(!p.fonts.pending());
        let w = |p: &mut Page, i: u32| eval(p, &format!("p{i}.getBoundingClientRect().width"));
        let first = w(&mut p, 0);
        assert!((1..5).all(|i| w(&mut p, i) == first), "{first}");
        assert_eq!(quiet(&mut p), 0, "nothing changed");
    });
}
