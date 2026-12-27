//! The font loader, through `Page::font_request` (layout will call it in build step 4): sources in order, `format()` and `local()`,
//! CORS, bad files and the limits. The pages run against loopback servers. The font is the fixture of `testdata/fonts`.
use crate::browser_session::SessionConfig;
use crate::eng_new::Peek;
use crate::fonts::{MAX_FETCHED, MAX_FILE};
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, Shape, serve};
use bare_css::font_set::State;

const TTF: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.ttf");
const WOFF2: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.woff2");

/// A server for the files `/a.woff2`, `/a.ttf`, `/junk.woff2`, and `/slow.ttf` (a length that is too big); the page is `html`.
fn font_server(html: String, cors: impl Fn() -> Option<String> + Send + Sync + 'static) -> Server {
    serve(move |path| {
        let path = path.split('?').next().unwrap_or("");
        let r = match path {
            "/" => return Reply::new(200, Some("text/html"), html.clone()),
            "/a.woff2" => Reply::new(200, Some("font/woff2"), WOFF2),
            "/a.ttf" => Reply::new(200, Some("font/ttf"), TTF),
            "/junk.woff2" => Reply::new(200, Some("font/woff2"), b"wOF2 this is not a font".to_vec()),
            "/huge.ttf" => Reply::new(200, Some("font/ttf"), vec![0; 8]).shaped(Shape::Declared(MAX_FILE as u64 + 1)),
            _ => return Reply::new(404, Some("text/plain"), "no"),
        };
        match cors() {
            Some(v) => r.header("Access-Control-Allow-Origin", &v),
            None => r,
        }
    })
}

fn page(server: &Server) -> Page {
    let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (200, 100)).unwrap();
    let _ = p.wait_load(std::time::Duration::from_secs(5));
    // The rules are built by the first frame.
    p.frame_now();
    p
}

fn faces(srcs: &[&str]) -> String {
    let rules: String = srcs.iter().enumerate().map(|(i, s)| format!("@font-face{{font-family:F{i};src:{s}}}")).collect();
    format!("<!doctype html><style>{rules}</style><p>hello</p>")
}

/// Let the faces on their way end.
fn settle(p: &mut Page) {
    for _ in 0..800 {
        p.tick();
        if !p.fonts.pending() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the faces did not end");
}

fn state(p: &Page, i: u16) -> &'static str {
    match p.fonts.set().face(i).map(|w| &w.state) {
        Some(State::Unloaded) => "unloaded",
        Some(State::Loading) => "loading",
        Some(State::Loaded(_) | State::Installed(..)) => "loaded",
        Some(State::Failed) => "failed",
        None => "none",
    }
}

fn run(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

#[test]
fn nothing_is_fetched_until_a_face_is_asked_for() {
    run(|| {
        let server = font_server(faces(&["url(a.woff2)", "url(a.ttf)"]), || None);
        let mut p = page(&server);
        for _ in 0..5 {
            p.tick();
        }
        assert_eq!(server.hits("/a.woff2") + server.hits("/a.ttf"), 0);
        // The set is known only after a request: ask for one face, and the other stays unloaded.
        p.font_request(0);
        settle(&mut p);
        assert_eq!((state(&p, 0), state(&p, 1)), ("loaded", "unloaded"));
        assert_eq!((server.hits("/a.woff2"), server.hits("/a.ttf")), (1, 0));
    });
}

#[test]
fn a_face_loads_and_the_version_moves() {
    run(|| {
        let server = font_server(faces(&["url(a.woff2) format(\"woff2\")"]), || None);
        let mut p = page(&server);
        p.font_request(0);
        assert_eq!(state(&p, 0), "loading");
        // `fonts_pending` takes a finished job first, and a fast one has ended by now.
        assert!(p.fonts.pending());
        settle(&mut p);
        assert!(!p.fonts_pending());
        let set = p.fonts.set();
        let State::Loaded(bytes) = &set.face(0).unwrap().state else { panic!("loaded") };
        assert!(ttf_parser::Face::parse(&bytes[..], 0).unwrap().glyph_index('a').is_some());
        assert_eq!(p.fonts.set().version, 2, "one for the new set, one for the face");
        // A second request for the same face does nothing.
        p.font_request(0);
        settle(&mut p);
        assert_eq!(server.hits("/a.woff2"), 1);
    });
}

#[test]
fn sources_are_tried_in_order_and_the_unsupported_ones_cost_no_request() {
    run(|| {
        let css = "url(gone.woff2), url(x.eot) format(\"embedded-opentype\"), url(c.otf) tech(color-colrv1), local(Arial), url(junk.woff2), url(a.ttf)";
        let server = font_server(faces(&[css]), || None);
        let mut p = page(&server);
        p.font_request(0);
        settle(&mut p);
        assert_eq!(state(&p, 0), "loaded");
        assert_eq!((server.hits("/gone.woff2"), server.hits("/junk.woff2"), server.hits("/a.ttf")), (1, 1, 1));
        assert_eq!((server.hits("/x.eot"), server.hits("/c.otf")), (0, 0));
    });
}

#[test]
fn local_never_works() {
    run(|| {
        let server = font_server(faces(&["local(Arial), local(\"Noto Sans\")"]), || None);
        let mut p = page(&server);
        p.font_request(0);
        settle(&mut p);
        assert_eq!(state(&p, 0), "failed");
        assert_eq!(server.total(), 1, "only the page");
    });
}

#[test]
fn a_data_url_loads_with_no_request() {
    run(|| {
        let b64: String = {
            const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut o = String::new();
            for c in TTF.chunks(3) {
                let n = c.iter().enumerate().fold(0u32, |a, (i, &b)| a | u32::from(b) << (16 - 8 * i));
                for k in 0..=c.len() {
                    o.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
                }
            }
            o
        };
        let server = font_server(faces(&[&format!("url(data:font/ttf;base64,{b64})")]), || None);
        let mut p = page(&server);
        p.font_request(0);
        settle(&mut p);
        assert_eq!(state(&p, 0), "loaded");
        assert_eq!(server.total(), 1);
    });
}

#[test]
fn a_broken_file_fails_one_face_and_not_the_page() {
    run(|| {
        let server = font_server(faces(&["url(junk.woff2)", "url(a.ttf)"]), || None);
        let mut p = page(&server);
        p.font_request(0);
        p.font_request(1);
        settle(&mut p);
        assert_eq!((state(&p, 0), state(&p, 1)), ("failed", "loaded"));
        let b = p.browser().unwrap();
        let v = b.run_script("document.querySelector('p').textContent").unwrap();
        assert_eq!(b.it.display(v), "hello");
    });
}

#[test]
fn a_file_that_says_it_is_over_the_limit_fails_with_no_body_read() {
    run(|| {
        let server = font_server(faces(&["url(huge.ttf)"]), || None);
        let mut p = page(&server);
        p.font_request(0);
        settle(&mut p);
        assert_eq!(state(&p, 0), "failed");
    });
}

#[test]
fn a_font_from_another_origin_needs_cors() {
    run(|| {
        // The page is on one port, and each font server is another origin. `exact` allows the origin of the page, which is known last.
        let page_origin = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let seen = page_origin.clone();
        let none = font_server(String::new(), || None);
        let any = font_server(String::new(), || Some("*".into()));
        let exact = font_server(String::new(), move || Some(seen.lock().unwrap().clone()));
        let other = font_server(String::new(), || Some("http://example.com".into()));
        let urls: Vec<String> = [&none, &any, &exact, &other].iter().map(|s| format!("url({})", s.url("/a.ttf"))).collect();
        let html = faces(&urls.iter().map(String::as_str).collect::<Vec<_>>());
        let page_server = serve(move |_| Reply::new(200, Some("text/html"), html.clone()));
        *page_origin.lock().unwrap() = format!("http://127.0.0.1:{}", page_server.port);
        let mut p = page(&page_server);
        for i in 0..4 {
            p.font_request(i);
        }
        settle(&mut p);
        assert_eq!([0, 1, 2, 3].map(|i| state(&p, i)), ["failed", "loaded", "loaded", "failed"]);
        // The request carried the origin of the page.
        let heads = none.heads.lock().unwrap().clone();
        assert!(heads.iter().any(|h| h.contains(&format!("\norigin: http://127.0.0.1:{}\r", page_server.port))), "{heads:?}");
    });
}

#[test]
fn the_same_origin_needs_no_cors_header() {
    run(|| {
        let server = font_server(faces(&["url(a.ttf)"]), || None);
        let mut p = page(&server);
        p.font_request(0);
        settle(&mut p);
        assert_eq!(state(&p, 0), "loaded");
        assert!(server.heads.lock().unwrap().iter().all(|h| !h.contains("\norigin:")));
    });
}

#[test]
fn a_page_fetches_at_most_the_limit_of_faces() {
    run(|| {
        let srcs: Vec<String> = (0..MAX_FETCHED + 2).map(|i| format!("url(a.ttf?{i})")).collect();
        let refs: Vec<&str> = srcs.iter().map(String::as_str).collect();
        let server = font_server(faces(&refs), || None);
        let mut p = page(&server);
        for i in 0..(MAX_FETCHED + 2) as u16 {
            p.font_request(i);
        }
        settle(&mut p);
        let loaded = (0..(MAX_FETCHED + 2) as u16).filter(|&i| state(&p, i) == "loaded").count();
        assert_eq!((loaded, state(&p, MAX_FETCHED as u16), state(&p, MAX_FETCHED as u16 + 1)), (MAX_FETCHED, "failed", "failed"));
        assert_eq!(server.total(), 1 + MAX_FETCHED);
    });
}

#[test]
fn the_budget_of_decoded_bytes_fails_a_face() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let decoded = crate::fonts::decode(WOFF2).unwrap().len();
    let cands = [crate::fonts::Cand::Blob(WOFF2.into())];
    let used = AtomicUsize::new(crate::fonts::BUDGET - decoded + 1);
    assert!(crate::fonts::load(&mut bare_net::http::Client::new(), &cands, None, "null", &used).is_none());
    assert_eq!(used.load(Ordering::Relaxed), crate::fonts::BUDGET - decoded + 1, "a face over the budget gives its bytes back");
    let used = AtomicUsize::new(crate::fonts::BUDGET - decoded);
    assert!(crate::fonts::load(&mut bare_net::http::Client::new(), &cands, None, "null", &used).is_some());
    assert_eq!(used.load(Ordering::Relaxed), crate::fonts::BUDGET);
}

#[test]
fn the_size_of_the_types() {
    eprintln!("Fonts {} FontSet {}", std::mem::size_of::<crate::fonts::Fonts>(), std::mem::size_of::<bare_css::font_set::FontSet>());
}
