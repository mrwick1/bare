//! A script that moves the focus from a field to another element (Teams opens a dialog and focuses its close button) keeps
//! INSERT: the typed letters go to the page, not to the shell keys. A script that blurs the field to the body still ends INSERT.

use crate::browser_session::SessionConfig;
use crate::page::Page;
use crate::resources::test_server::{Reply, Server, serve};
use crate::shell::Shell;
use crate::shell_keys::Mode;
use bare_net::http::Client;
use bare_window::{App, Control, Event, Mods};
use std::time::{Duration, Instant};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };
const LIMIT: Duration = Duration::from_secs(10);
const HOME: &str = "<!DOCTYPE html><title>Grab</title><style>body{margin:0} button,input{display:block;width:200px;height:24px}</style>\
<input id=i><button id=b>close</button><a id=l href='/second' style='display:block;height:20px'>go</a>";

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn shell(server: &Server) -> Shell {
    let url = server.url("/");
    let mut p = Page::open_cfg(SessionConfig::new(&url), (800, 600)).unwrap();
    p.wait_load(LIMIT).unwrap();
    let mut s = Shell::new(p, &url, Client::new(), (800, 600));
    s.resize(800, 600);
    s
}

fn key(s: &mut Shell, key: &str) {
    let mut ctl = Control::default();
    for pressed in [true, false] {
        let text = (pressed && key.chars().count() == 1).then(|| key.to_string());
        s.event(Event::Key { key: key.into(), code: "", pressed, repeat: false, text, mods: NO }, &mut ctl);
    }
}

fn js(s: &mut Shell, src: &str) -> String {
    use crate::eng_new::Peek;
    let b = s.page().browser().unwrap();
    let v = b.run_script(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    b.it.display(v)
}

fn settle(s: &mut Shell, what: &str, done: impl Fn(&mut Shell) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(s) {
        assert!(Instant::now() < end, "{what}");
        s.tick(&mut Control::default());
        std::thread::sleep(Duration::from_millis(5));
    }
    // A few more ticks: the shell follows the focus after a tick that ran the page.
    for _ in 0..5 {
        s.tick(&mut Control::default());
    }
}

fn site() -> Server {
    serve(|_| Reply::new(200, Some("text/html"), HOME))
}

#[test]
fn a_script_that_moves_the_focus_to_a_button_keeps_insert() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        key(&mut s, "i");
        assert_eq!(s.mode(), Mode::Insert);
        js(&mut s, "setTimeout(function(){ document.getElementById('b').focus() }, 0); 1");
        settle(&mut s, "focus on the button", |s| js(s, "document.activeElement.id") == "b");
        assert_eq!(s.mode(), Mode::Insert);
        // `f` is a NORMAL key (hints). In INSERT it goes to the page, so no hint mode starts.
        key(&mut s, "f");
        assert_eq!(s.mode(), Mode::Insert);
    });
}

#[test]
fn a_script_that_blurs_the_field_to_the_body_ends_insert() {
    big(|| {
        let server = site();
        let mut s = shell(&server);
        key(&mut s, "i");
        assert_eq!(s.mode(), Mode::Insert);
        js(&mut s, "setTimeout(function(){ document.getElementById('i').blur() }, 0); 1");
        settle(&mut s, "focus on the body", |s| js(s, "document.activeElement === document.body ? 'body' : 'x'") == "body");
        assert_eq!(s.mode(), Mode::Normal);
    });
}
