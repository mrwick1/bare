//! A page with `@font-face`: layout asks for the face that its text needs, the page lays out again when the face has loaded, and the text
//! has the width of the web font. Pages run against a loopback server. The font is a fixture of `bare-layout`.
use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::page::Page;
use crate::resources::test_server::{serve, Reply, Server};
use bare_layout::fragment::Kind;

const LATO: &[u8] = include_bytes!("../../layout/tests/fonts/Lato-Regular-subset.ttf");

fn server(html: &'static str) -> Server {
    serve(move |path| match path.split('?').next().unwrap_or("") {
        "/" => Reply::new(200, Some("text/html"), html),
        "/l.ttf" => Reply::new(200, Some("font/ttf"), LATO),
        _ => Reply::new(404, Some("text/plain"), "no"),
    })
}

fn run(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// The width of the first piece of text.
fn text_width(p: &mut Page) -> f32 {
    let f = p.frame_now().expect("a frame");
    f.layout.fragments.iter().find(|f| matches!(f.kind, Kind::Text { .. })).expect("text").rect.w
}

fn open(s: &Server) -> Page {
    let mut p = Page::open_cfg(SessionConfig::new(&s.url("/")), (400, 100)).unwrap();
    let _ = p.wait_load(std::time::Duration::from_secs(5));
    p
}

fn settle(p: &mut Page) {
    for _ in 0..800 {
        p.tick();
        if !p.fonts.pending() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the face did not end");
}

const PAGE: &str = "<!doctype html><style>@font-face{font-family:L;src:url(l.ttf)} body{margin:0;font:20px L,sans-serif}</style><p>Wilfred</p>";

#[test]
fn text_is_laid_out_again_with_the_face_when_it_loads() {
    run(|| {
        let s = server(PAGE);
        let mut p = open(&s);
        let fallback = text_width(&mut p);
        assert!(p.fonts.pending(), "the layout asked for the face");
        settle(&mut p);
        assert_eq!(s.hits("/l.ttf"), 1);
        let loaded = text_width(&mut p);
        let t = bare_layout::face_tables::FaceTables::new(std::sync::Arc::from(LATO), &[]).unwrap();
        let want = t.unit_width("Wilfred", 0..7) as f32 * 20.0 / (1000 * bare_layout::font::FINE) as f32;
        assert!((loaded - want).abs() < 0.02, "{loaded} against {want}");
        assert!((loaded - fallback).abs() > 0.5, "the width moved: {fallback} then {loaded}");
    });
}

#[test]
fn a_page_with_no_face_asks_for_nothing() {
    run(|| {
        let s = server("<!doctype html><style>body{font:20px Verdana,sans-serif}</style><p>Wilfred</p>");
        let mut p = open(&s);
        text_width(&mut p);
        assert_eq!(s.hits("/l.ttf"), 0);
        assert!(!p.fonts.pending());
    });
}

#[test]
fn a_face_that_the_text_does_not_use_is_not_fetched() {
    run(|| {
        let s = server("<!doctype html><style>@font-face{font-family:L;src:url(l.ttf)} body{font:20px sans-serif}</style><p>Wilfred</p>");
        let mut p = open(&s);
        text_width(&mut p);
        assert_eq!(s.hits("/l.ttf"), 0);
    });
}

fn script(p: &mut Page, src: &str) -> String {
    let b = p.browser().expect("a document");
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

/// What a script reads as the width of `#t`.
fn read_width(p: &mut Page) -> f64 {
    script(p, "String(document.getElementById('t').offsetWidth)").parse().unwrap()
}

const READ: &str = "<!doctype html><style>@font-face{font-family:L;src:url(l.ttf)} body{margin:0;font:40px L,sans-serif}</style><span id=t style='display:inline-block'>Wilfred AVATAR</span>";

#[test]
fn a_script_reads_the_new_size_after_a_face_loads() {
    run(|| {
        let s = server(READ);
        let mut p = open(&s);
        p.frame_now();
        let before = read_width(&mut p);
        settle(&mut p);
        // No frame between the load and the read, and nothing in the document changed.
        let after = read_width(&mut p);
        assert_ne!(before, after);
        assert_eq!(after, f64::from(text_width(&mut p).round()));
    });
}

#[test]
fn two_pages_on_one_thread_keep_their_own_faces() {
    run(|| {
        let s = server(READ);
        let other = server("<!doctype html><style>body{margin:0;font:40px L,sans-serif}</style><span id=t style='display:inline-block'>Wilfred AVATAR</span>");
        let mut a = open(&s);
        a.frame_now();
        settle(&mut a);
        a.frame_now();
        let web = read_width(&mut a);
        // The other page names the family and has no rule for it.
        let mut b = open(&other);
        let plain = read_width(&mut b);
        assert_ne!(web, plain);
        b.frame_now();
        // The first page again, with a layout made now: its own face.
        script(&mut a, "document.getElementById('t').style.paddingLeft = '10px'");
        assert_eq!(read_width(&mut a), web + 10.0);
        script(&mut b, "document.getElementById('t').style.paddingLeft = '10px'");
        assert_eq!(read_width(&mut b), plain + 10.0);
    });
}

#[test]
fn a_new_sheet_with_the_same_faces_loads_nothing_again() {
    run(|| {
        let s = server(READ);
        let mut p = open(&s);
        p.frame_now();
        settle(&mut p);
        let width = text_width(&mut p);
        let version = p.fonts.set().version;
        script(&mut p, "const e = document.createElement('style'); e.textContent = '#t { color: red }'; document.head.append(e); ''");
        p.touched();
        assert_eq!(text_width(&mut p), width);
        assert_eq!((p.fonts.set().version, s.hits("/l.ttf")), (version, 1));
    });
}
