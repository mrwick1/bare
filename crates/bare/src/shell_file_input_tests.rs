//! A click on `<input type=file>` in the window asks the desktop for files (`design-profile-daily.md`, part 4). The tests put a
//! fake picker in place of the portal.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use bare_net::http::Client;
use bare_os::portal::Pick;
use bare_window::{App, Control, Event, Mods};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const LIMIT: Duration = Duration::from_secs(10);

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// A page with a file input at the top left, and a button at the right that calls `click()` on a hidden input.
fn site() -> Server {
    serve(|_| {
        Reply::new(200, Some("text/html"), r#"<!DOCTYPE html><title>none</title><body style="margin:0">
<input type=file id=f accept="image/*,.pdf" multiple style="position:absolute;left:0;top:0;width:200px;height:40px"
  onchange="document.title=[...this.files].map(f=>f.name).join(',')">
<input type=file id=h hidden onchange="document.title='hidden:'+this.files[0].name">
<button style="position:absolute;left:300px;top:0;width:100px;height:40px" onclick="h.click()">Upload</button>"#)
    })
}

fn shell(server: &Server) -> Shell {
    let mut p = Page::open_cfg(SessionConfig::new(&server.url("/")), (800, 600)).unwrap();
    p.wait_load(LIMIT).unwrap();
    let mut s = Shell::new(p, &server.url("/"), Client::new(), (800, 600));
    s.resize(800, 600);
    s
}

fn click(s: &mut Shell, x: f64, y: f64) {
    let mut ctl = Control::default();
    for pressed in [true, false] {
        s.event(Event::PointerButton { x, y, button: 0, buttons: 0, pressed, mods: NO }, &mut ctl);
    }
}

fn until_title(s: &mut Shell, want: &str) {
    let limit = Instant::now() + LIMIT;
    while s.page().title() != want {
        assert!(Instant::now() < limit, "the title is {:?}, not {want:?}", s.page().title());
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn files(dir: &str, names: &[&str]) -> Vec<PathBuf> {
    let d = std::env::temp_dir().join(format!("bare-file-input-{}-{dir}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    names.iter().map(|n| {
        let p = d.join(n);
        std::fs::write(&p, b"data").unwrap();
        p
    }).collect()
}

static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn two_files(p: &Pick) -> Result<Vec<PathBuf>, String> {
    ASKED.lock().unwrap().push(format!("{} {:?}", p.multiple, p.filters));
    Ok(files("two", &["a.png", "b.pdf"]))
}

#[test]
fn a_click_on_a_file_input_gives_it_the_chosen_files() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        s.set_picker(two_files);
        click(&mut s, 50.0, 20.0);
        until_title(&mut s, "a.png,b.pdf");
        let asked = ASKED.lock().unwrap().clone();
        assert_eq!(asked, vec![r#"true [("Accepted files", [(1, "image/*"), (0, "*.pdf")])]"#.to_string()]);
    });
}

fn one_file(_: &Pick) -> Result<Vec<PathBuf>, String> {
    Ok(files("one", &["c.txt"]))
}

#[test]
fn a_script_click_on_a_hidden_input_asks_too() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        s.set_picker(one_file);
        click(&mut s, 350.0, 20.0);
        until_title(&mut s, "hidden:c.txt");
    });
}

fn cancel(_: &Pick) -> Result<Vec<PathBuf>, String> {
    Ok(Vec::new())
}

#[test]
fn a_cancel_changes_nothing() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        s.set_picker(cancel);
        click(&mut s, 50.0, 20.0);
        let end = Instant::now() + Duration::from_millis(300);
        while Instant::now() < end {
            s.tick(&mut Control::default());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(s.page().title(), "none");
    });
}
