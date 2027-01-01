//! New `@font-face` rules while a font file is on its way: the download goes on.
use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, serve};
use bare_css::font_set::State;
use std::time::Duration;

const WOFF2: &[u8] = include_bytes!("../testdata/fonts/noto-sans-ab.woff2");

/// Open a page with the rule `face`, ask for it, run `script` while the file is on its way, and wait for the end.
/// Gives the states of the faces and the hits on the file.
fn run(face: &'static str, script: &'static str) -> (Vec<&'static str>, usize) {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let server = serve(move |path| match path {
                "/" => Reply::new(200, Some("text/html"), format!("<!doctype html><head><style id=s>{face}</style></head><p>hello</p>")),
                "/a.woff2" => {
                    std::thread::sleep(Duration::from_millis(300));
                    Reply::new(200, Some("font/woff2"), WOFF2)
                }
                _ => Reply::new(404, Some("text/plain"), "no"),
            });
            let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (200, 100)).unwrap();
            let _ = p.wait_load(Duration::from_secs(5));
            p.frame_now();
            p.font_request(0);
            for _ in 0..200 {
                p.tick();
                if server.hits("/a.woff2") == 1 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(p.browser().unwrap().run_script(&format!("{script};getComputedStyle(document.body).color")).is_ok());
            p.tick();
            p.frame_now();
            for _ in 0..800 {
                p.tick();
                if !p.fonts.pending() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let set = p.fonts.set();
            let states = (0..set.len() as u16).map(|i| match set.face(i).unwrap().state {
                State::Unloaded => "unloaded",
                State::Loading => "loading",
                State::Loaded(_) | State::Installed(..) => "loaded",
                State::Failed => "failed",
            });
            (states.collect(), server.hits("/a.woff2"))
        })
        .unwrap()
        .join()
        .unwrap()
}

const F: &str = "@font-face{font-family:F;src:url(a.woff2)}";

#[test]
fn a_rule_before_it_moves_the_number_and_the_download_goes_on() {
    let got = run(F, "s.insertAdjacentHTML('beforebegin','<style>@font-face{font-family:G;src:url(g.woff2)}</style>')");
    assert_eq!(got, (vec!["unloaded", "loaded"], 1));
}

#[test]
fn the_same_rule_a_second_time_takes_the_same_download() {
    let got = run(F, "s.insertAdjacentHTML('afterend','<style>@font-face{font-family:F;src:url(a.woff2)}</style>')");
    assert_eq!(got, (vec!["loaded", "loaded"], 1));
}

#[test]
fn a_rule_that_changed_does_not_take_the_old_download() {
    let got = run(F, "s.textContent='@font-face{font-family:G;src:url(a.woff2)}'");
    assert_eq!(got.0, ["unloaded"]);
}

#[test]
fn a_loaded_face_keeps_its_file_when_a_sheet_goes() {
    let got = run(
        "</style><style id=b>p{color:red}</style><style>@font-face{font-family:F;src:url(a.woff2)}",
        "s.remove();b.remove();document.head.insertAdjacentHTML('beforeend','<style>p{margin:0}</style>')",
    );
    assert_eq!(got, (vec!["loaded"], 1));
}
