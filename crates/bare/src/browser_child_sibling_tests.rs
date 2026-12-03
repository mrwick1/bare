//! Tests of sibling frames: a child page finds another child of its parent by name (`parent.frames[name]`) and posts to it, and a
//! child page has the `name` of its iframe as `window.name`. A captcha widget uses this: its challenge frame finds its anchor frame by
//! name and sends it a `MessagePort`.

use crate::browser_loader::*;
use crate::browser_session::*;
use crate::js_limits::EvalLimits;
use crate::resources::test_server::{Reply, Server, serve};
use std::time::Duration;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn server(routes: impl Fn() -> Vec<(&'static str, String)> + Send + Sync + 'static) -> Server {
    serve(move |path| match routes().into_iter().find(|r| r.0 == path) {
        Some((_, body)) => Reply::new(200, Some("text/html; charset=utf-8"), body),
        None => Reply::new(404, Some("text/plain"), "no"),
    })
}

fn lines(url: String) -> Vec<String> {
    let mut c = SessionConfig::new(&url);
    c.virtual_clock = true;
    c.eval = EvalLimits { max_steps: 5_000_000, ..Default::default() };
    c.page.quiet = Duration::from_millis(100);
    let mut s = Session::new(c);
    let r = s.run();
    assert_eq!(r.stop, SessionStop::Page(Stop::Settled), "{r:?}");
    let b = s.browser().unwrap();
    let recs = b.take_console_records();
    // Each line of a child starts with its URL. Strip it so the test reads the same for any port.
    recs.iter().map(|r| b.format_console_record(r).unwrap()).map(|l| l.rsplit_once(": ").map_or(l.clone(), |p| p.1.to_string())).collect()
}

#[test]
fn a_child_has_the_iframe_name_and_finds_a_sibling_by_name_and_talks_to_it_over_a_port() {
    big(|| {
        let other = server(|| {
            vec![
                ("/anchor", "<script>addEventListener('message', function(e){ console.log('anchor got ' + e.data + ' ' + e.ports.length + ' ' + (e.source === parent.frames['c-1'])); e.ports[0].postMessage('pong') })</script>".to_string()),
                (
                    "/bframe",
                    "<script>console.log('name ' + window.name); var n = window.name.replace('c-', 'a-'); var mc = new MessageChannel(); mc.port1.onmessage = function(e){ console.log('bframe got ' + e.data) }; var a = parent.frames[n]; console.log('same ' + (a === parent.frames[n]) + ' ' + (n in parent) + ' ' + a.closed); a.postMessage('ping', '*', [mc.port2]); try { parent.frames['nope'] } catch (e) { console.log(e.name) }</script>".to_string(),
                ),
            ]
        });
        let (a, c) = (other.url("/anchor"), other.url("/bframe"));
        let srv = server(move || vec![("/", format!("<iframe name=a-1 src='{a}'></iframe><iframe name=c-1 src='{c}'></iframe>"))]);
        let l = lines(srv.url("/"));
        assert_eq!(l, ["name c-1", "same true true false", "SecurityError", "anchor got ping 1 true", "bframe got pong"].map(String::from).to_vec(), "{l:?}");
    });
}
