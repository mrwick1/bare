//! `screenshot` and `<img loading="lazy">`: a picture of the window does not ask for the far pictures. A picture of the whole page, or of an element far
//! down, asks for the ones that it shows and waits for them.

mod common;

use bare_drive::run::{Options, Redactor, Session};
use bare_drive::snap::Mode;
use std::time::Duration;

const RED: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='100' height='50'><rect width='100' height='50' fill='#f00'/></svg>";

fn route(_: &str, target: &str, _: &str, _: Option<&str>) -> (u16, &'static str, Vec<u8>) {
    match target {
        "/" => (
            200,
            "text/html",
            b"<!doctype html><title>t</title><body style='margin:0'><p style='margin:0;height:20px'>top</p><img src=/near.svg loading=lazy style='display:block'>\
              <div style='height:4000px'></div><main aria-label=far><img src=/far.svg loading=lazy style='display:block'></main>\
              <div style='height:9000px'></div><img src=/end.svg loading=lazy>"
                .to_vec(),
        ),
        _ => {
            std::thread::sleep(Duration::from_millis(200));
            (200, "image/svg+xml", RED.as_bytes().to_vec())
        }
    }
}

/// The pixel at `(10, y)` of the PNG, and its height.
fn pixel(path: &std::path::Path, y: usize) -> (u32, u32) {
    let mut r = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap())).read_info().unwrap();
    let mut buf = vec![0u8; r.output_buffer_size().unwrap()];
    let f = r.next_frame(&mut buf).unwrap();
    let at = (y * f.width as usize + 10) * 3;
    (u32::from(buf[at]) << 16 | u32::from(buf[at + 1]) << 8 | u32::from(buf[at + 2]), f.height)
}

const LOADED: &str = "[...document.images].map(i => i.naturalWidth).join()";

fn session(name: &str) -> (Session, std::path::PathBuf) {
    let opt = Options { size: (300, 200), timeout: Duration::from_secs(10), out: None, window: false, progress: false };
    let mut s = Session::new(&opt);
    let steps = bare_drive::steps::parse(&format!("open {}/\n", common::serve_route(route)), &Default::default()).unwrap();
    assert!(s.step(&steps[0], &opt, &mut Redactor::default()));
    (s, std::env::temp_dir().join(format!("bare-shot-lazy-{}-{name}.png", std::process::id())))
}

#[test]
fn a_shot_of_the_window_leaves_the_far_pictures() {
    let (mut s, path) = session("window");
    s.screenshot(path.clone(), None, false, &Redactor::default()).unwrap();
    assert_eq!(pixel(&path, 30), (0xff0000, 200));
    assert_eq!(s.eval(LOADED.into()).unwrap(), "100,0,0");
}

#[test]
fn a_shot_of_the_whole_page_shows_the_far_pictures() {
    let (mut s, path) = session("full");
    s.screenshot(path.clone(), None, true, &Redactor::default()).unwrap();
    // The last picture is below the largest height of a shot.
    assert_eq!(s.eval(LOADED.into()).unwrap(), "100,100,0");
    assert_eq!((pixel(&path, 30).0, pixel(&path, 4080)), (0xff0000, (0xff0000, 8000)));
}

#[test]
fn a_shot_of_a_far_element_shows_its_pictures() {
    let (mut s, path) = session("element");
    let tree = s.with_refs(|p, refs| bare_drive::snap::snapshot(p, refs, Mode::All, None, 0, 9999, false).unwrap()).unwrap();
    let r = tree.lines().find(|l| l.contains("\"far\"")).and_then(|l| l.split("[e").nth(1)?.split(']').next()?.parse().ok()).unwrap_or_else(|| panic!("{tree}"));
    s.screenshot(path.clone(), Some(r), false, &Redactor::default()).unwrap();
    assert_eq!(pixel(&path, 10).0, 0xff0000);
    assert_eq!(s.eval(LOADED.into()).unwrap(), "100,100,0");
}
