//! Raster pictures are kept as their file and decode when something reads their pixels (`images.rs`). The load reads the size only: a file that
//! is cut or damaged after its header loads and draws nothing, as in Chrome. A page of large photos loads all of them.

use crate::browser_doc_file_tests::{shared_root, url_of};
use crate::browser_fetch_tests::big;
use crate::browser_session::*;
use crate::eng_new::Peek;
use crate::images::load;
use crate::page::Page;
use bare_html::dom::Pixels;
use bare_window::App;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const FIXTURES: [&str; 11] = ["red.png", "half.png", "photo.png", "blue.jpg", "gray.jpg", "progressive.jpg", "green.webp", "photo.webp", "yellow.gif", "photo.gif", "offset.gif"];

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/fixtures/img").join(name)).unwrap()
}

/// The answer of `load` for the bytes `b` (as a `blob:` URL gives them), and what it left in the budget when its picture went.
fn loads(b: &[u8], used: &Arc<AtomicUsize>) -> bool {
    load(&mut bare_net::http::Client::new(), "blob:x", Some(b), used, None, false).is_some()
}

#[test]
fn a_cut_or_damaged_file_loads_when_it_has_a_size_and_its_pixels_never_panic() {
    let used = Arc::<AtomicUsize>::default();
    for name in FIXTURES {
        let file = fixture(name);
        let check = |b: &[u8], how: &str| {
            let got = load(&mut bare_net::http::Client::new(), "blob:x", Some(b), &used, None, false);
            assert_eq!(got.is_some(), bare_image::size(b).is_ok(), "{name} {how}");
            let Some((w, h, px)) = got else { return };
            assert!(!px.is_ready(), "{name} {how}: the load decodes nothing");
            // All of the pixels or none, and the same again.
            let n = px.read().len();
            assert!(n == 0 || n == w as usize * h as usize, "{name} {how}");
            assert_eq!(px.read().len(), n);
        };
        for n in (0..file.len()).step_by(3).chain([file.len() - 1, file.len()]) {
            check(&file[..n], &format!("cut at {n}"));
        }
        let mut c = file.clone();
        for at in (0..file.len()).step_by(5) {
            c[at] ^= 0x10;
            check(&c, &format!("byte {at} damaged"));
            c[at] ^= 0x10;
        }
        assert!(loads(&file, &used), "{name} is a good file");
    }
    // No picture is alive: the budget is whole again.
    assert_eq!(used.load(Ordering::Relaxed), 0);
}

#[test]
fn a_window_page_decodes_at_the_load_and_any_other_page_at_the_first_read() {
    let file = fixture("photo.png");
    for early in [false, true] {
        let used = Arc::<AtomicUsize>::default();
        let (_, _, px) = load(&mut bare_net::http::Client::new(), "blob:x", Some(&file), &used, None, early).unwrap();
        assert_eq!(px.is_ready(), early);
        assert_eq!(px.shared()[..], bare_image::decode(&file).unwrap().pixels[..]);
    }
}

#[test]
fn a_picture_holds_its_file_in_the_budget_until_it_goes() {
    let used = Arc::<AtomicUsize>::default();
    let file = fixture("photo.png");
    let (w, h, px) = load(&mut bare_net::http::Client::new(), "blob:x", Some(&file), &used, None, false).expect("a picture");
    assert_eq!((w, h, used.load(Ordering::Relaxed)), (40, 30, file.len()));
    let clone = px.clone();
    drop(px);
    assert_eq!(used.load(Ordering::Relaxed), file.len());
    assert_eq!((clone.shared().len(), clone.shared()[0] >> 24), (1200, 255));
    drop(clone);
    assert_eq!(used.load(Ordering::Relaxed), 0);
}

#[test]
fn files_over_the_budget_fail_as_before_and_give_nothing_back() {
    let file = fixture("photo.png");
    let used = Arc::new(AtomicUsize::new(crate::images::BUDGET - file.len() + 1));
    assert!(!loads(&file, &used));
    assert_eq!(used.load(Ordering::Relaxed), crate::images::BUDGET - file.len() + 1);
    let used = Arc::new(AtomicUsize::new(crate::images::BUDGET - file.len()));
    let kept = load(&mut bare_net::http::Client::new(), "blob:x", Some(&file), &used, None, false);
    assert!(kept.is_some() && used.load(Ordering::Relaxed) == crate::images::BUDGET);
}

/// A PNG of `w` by `h`, one color, as small as zlib makes it.
pub(crate) fn png_of(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let row: Vec<u8> = std::iter::once(0).chain(rgb.iter().copied().cycle().take(w as usize * 3)).collect();
    let mut raw = Vec::with_capacity(row.len() * h as usize);
    for _ in 0..h {
        raw.extend_from_slice(&row);
    }
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc = crc32fast::Hasher::new();
        crc.update(kind);
        crc.update(data);
        out.extend_from_slice(&crc.finalize().to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend_from_slice(&w.to_be_bytes());
    head.extend_from_slice(&h.to_be_bytes());
    head.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&raw, 1));
    chunk(b"IEND", &[]);
    out
}

pub(crate) fn open(name: &str, files: &[(String, Vec<u8>)], html: &str) -> Page {
    let dir = shared_root().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for (f, body) in files {
        std::fs::write(dir.join(f), body).unwrap();
    }
    std::fs::write(dir.join("index.html"), html).unwrap();
    let mut p = Page::open_cfg(SessionConfig::new(&url_of(&dir.join("index.html"))), (400, 300)).unwrap();
    let _ = p.wait_load(std::time::Duration::from_secs(10));
    for _ in 0..8 {
        p.settle_images();
        p.tick();
    }
    p
}

pub(crate) fn eval(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(src).unwrap();
    b.it.display(v)
}

#[test]
fn a_page_of_large_photos_shows_all_of_them_and_keeps_a_bounded_amount_of_pixels() {
    big(|| {
        // 40 photos of 2000 by 1500, each of its own color. Decoded at full size they are 480 MB: the old budget (64 MiB) kept 5.
        let files: Vec<_> = (0..40u8).map(|i| (format!("p{i}.png"), png_of(2000, 1500, [i * 6, 255 - i * 6, i]))).collect();
        let html: String = (0..40).map(|i| format!("<img src=p{i}.png width=200>")).collect();
        let mut p = open("lazy-gallery", &files, &html);
        assert_eq!((p.images.done, p.images.failed), (40, 0));
        assert_eq!(eval(&mut p, "[...document.images].filter(i => i.complete && i.naturalWidth == 2000 && i.naturalHeight == 1500).length"), "40");
        // Paint: the pictures in the window show their own colors, and the pixels that stay are bounded.
        let shot = p.capture();
        let at = |x: usize, y: usize| shot.pixels[y * 400 + x] & 0x00ff_ffff;
        // The body has a margin of 8 pixels. The first photo is (0, 255, 0).
        assert_eq!((at(10, 10), at(150, 100)), (0x00ff00, 0x00ff00));
        assert!(Pixels::kept_bytes() <= bare_html::dom::KEPT);
    });
}

#[test]
fn two_elements_with_one_url_share_one_picture() {
    big(|| {
        let files = vec![("one.png".to_string(), png_of(300, 200, [255, 0, 0]))];
        let mut p = open("lazy-twice", &files, "<img id=a src=one.png width=30><img id=b src=one.png width=60>");
        assert_eq!((p.images.done, p.images.failed), (1, 0));
        assert_eq!(eval(&mut p, "[a.naturalWidth, b.naturalWidth, a.complete, b.complete, a.naturalHeight].join()"), "300,300,true,true,200");
        let shot = p.capture();
        let at = |x: usize, y: usize| shot.pixels[y * 400 + x] & 0x00ff_ffff;
        // The body has a margin of 8 pixels: `a` is at 8..38 and `b` at 38..98, both sit on the baseline.
        assert_eq!((at(12, 40), at(50, 40), at(120, 40)), (0xff0000, 0xff0000, 0xffffff));
    });
}

#[test]
fn a_damaged_picture_sends_load_and_a_file_that_is_no_picture_sends_error() {
    big(|| {
        let good = png_of(100, 80, [0, 0, 255]);
        let cut = good[..good.len() - 20].to_vec();
        let files = vec![("good.png".to_string(), good), ("cut.png".to_string(), cut), ("junk.png".to_string(), b"not a picture at all".to_vec())];
        let html = "<script>var log = [];</script>\
            <img src=good.png onload=\"log.push('good:load')\" onerror=\"log.push('good:error')\">\
            <img src=cut.png onload=\"log.push('cut:load')\" onerror=\"log.push('cut:error')\">\
            <img src=junk.png onload=\"log.push('junk:load')\" onerror=\"log.push('junk:error')\">";
        let mut p = open("lazy-events", &files, html);
        assert_eq!((p.images.done, p.images.failed), (2, 1));
        let mut seen: Vec<String> = eval(&mut p, "log.join()").split(',').map(String::from).collect();
        seen.sort();
        assert_eq!(seen, ["cut:load", "good:load", "junk:error"]);
        assert_eq!(eval(&mut p, "[...document.images].map(i => i.complete + ':' + i.naturalWidth).join()"), "true:100,true:100,true:0");
    });
}

pub(crate) fn settle(p: &mut Page) {
    for _ in 0..8 {
        p.settle_images();
        p.tick();
    }
}

/// The color (`0xRRGGBB`) of the window at `(x, y)` now.
fn color(p: &mut Page, x: usize, y: usize) -> u32 {
    p.capture().pixels[y * 400 + x] & 0x00ff_ffff
}

#[test]
fn a_scroll_a_resize_and_a_new_src_repaint_with_the_right_pictures() {
    big(|| {
        let files: Vec<_> = [("a.png", [255, 0, 0]), ("b.png", [0, 255, 0]), ("c.png", [0, 0, 255])].iter().map(|&(n, c)| (n.to_string(), png_of(800, 600, c))).collect();
        let html = "<body style='margin:0'><img id=a src=a.png style='display:block;width:200px;height:150px'><img id=b src=b.png style='display:block;width:200px;height:150px'><div style='height:600px'></div>";
        let mut p = open("lazy-repaint", &files, html);
        assert_eq!((color(&mut p, 10, 10), color(&mut p, 10, 160)), (0xff0000, 0x00ff00));
        // Again: the same frame from what the painter kept.
        assert_eq!((color(&mut p, 10, 10), color(&mut p, 10, 160)), (0xff0000, 0x00ff00));
        // A scroll: the second picture is at the top.
        eval(&mut p, "window.scrollTo(0, 150); 0");
        p.touched();
        settle(&mut p);
        assert_eq!((color(&mut p, 10, 10), color(&mut p, 10, 160)), (0x00ff00, 0xffffff));
        // A resize of the box: a new size of the same picture.
        eval(&mut p, "b.style.width = '100px'; 0");
        p.touched();
        settle(&mut p);
        assert_eq!((color(&mut p, 50, 10), color(&mut p, 150, 10)), (0x00ff00, 0xffffff));
        // A new src: the box shows the other picture, and the element knows its size.
        eval(&mut p, "b.src = 'c.png'; 0");
        p.touched();
        settle(&mut p);
        assert_eq!((color(&mut p, 50, 10), eval(&mut p, "[b.complete, b.naturalWidth, b.naturalHeight].join()")), (0x0000ff, "true,800,600".to_string()));
        // The window gets larger: the same pictures, at their sizes.
        p.resize(400, 400);
        p.touched();
        settle(&mut p);
        assert_eq!(color(&mut p, 50, 10), 0x0000ff);
    });
}

#[test]
fn a_canvas_reads_a_picture_whose_pixels_the_painter_let_go_of() {
    big(|| {
        let files = vec![("a.png".to_string(), png_of(800, 600, [255, 0, 0]))];
        let mut p = open("lazy-canvas", &files, "<body style='margin:0'><img id=a src=a.png width=100><canvas id=c width=4 height=4>");
        // The paint draws the picture at 100 by 75 and keeps only that.
        assert_eq!(color(&mut p, 10, 10), 0xff0000);
        assert!(Pixels::kept_bytes() <= bare_html::dom::KEPT);
        // The canvas, `getImageData`, `naturalWidth` and `decode()` read the picture at its true size.
        let got = eval(&mut p, "var x = c.getContext('2d'); x.drawImage(a, 0, 0, 4, 4); Array.from(x.getImageData(1, 1, 1, 1).data).join() + '|' + a.naturalWidth + 'x' + a.naturalHeight");
        assert_eq!(got, "255,0,0,255|800x600");
        eval(&mut p, "var r = []; a.decode().then(function () { r.push('ok') }, function (e) { r.push(e.name) }); createImageBitmap(a).then(function (b) { r.push(b.width + 'x' + b.height) }); 0");
        settle(&mut p);
        let mut got: Vec<String> = eval(&mut p, "r.join()").split(',').map(String::from).collect();
        got.sort();
        assert_eq!(got, ["800x600", "ok"]);
        // The picture is still drawn after the reads.
        assert_eq!(color(&mut p, 10, 10), 0xff0000);
    });
}

#[test]
fn a_broken_file_and_an_animated_gif_are_what_they_were() {
    big(|| {
        let good = png_of(100, 80, [0, 0, 255]);
        let files = vec![
            ("cut.png".to_string(), good[..good.len() - 40].to_vec()),
            ("anim.gif".to_string(), fixture("animated.gif")),
        ];
        let mut p = open("lazy-broken", &files, "<body style='margin:0'><img id=a src=cut.png width=50><img id=g src=anim.gif width=64>");
        assert_eq!((p.images.done, p.images.failed), (2, 0));
        assert_eq!(eval(&mut p, "[a.complete, a.naturalWidth, g.complete, g.naturalWidth, g.naturalHeight].join()"), "true,100,true,16,12");
        // The broken file draws nothing. The GIF draws what the decoder gives (its picture is 16 by 12, drawn at 64 by 48).
        let want = bare_image::decode(&fixture("animated.gif")).unwrap().pixels;
        assert_eq!(color(&mut p, 10, 10), 0xffffff);
        assert_eq!(color(&mut p, 80, 10), want[2 * 16 + 7] & 0x00ff_ffff);
    });
}
