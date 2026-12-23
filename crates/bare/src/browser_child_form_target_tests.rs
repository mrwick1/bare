//! A form whose `target` names an iframe of the page loads its reply in that iframe, and the page stays. Teams posts the token of a
//! file preview this way (`form.submit()` with `target` set to the name of its preview iframe).

use crate::browser_loader::*;
use crate::browser_session::*;
use crate::js_limits::EvalLimits;
use crate::resources::test_server::{Reply, serve};
use std::time::Duration;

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
    recs.iter().map(|r| b.format_console_record(r).unwrap()).map(|l| l.rsplit_once(": ").map_or(l.clone(), |p| p.1.to_string())).collect()
}

fn run(method: &str) -> Vec<String> {
    run_with(method, " src=/empty")
}

fn run_with(method: &str, src: &str) -> Vec<String> {
    let page = format!(
        "<iframe name=preview{src}></iframe><form method={method} target=preview action=/sink><input name=token value=t1></form>
         <script>onload = function () {{ document.forms[0].submit(); setTimeout(function () {{ console.log('top ' + location.pathname) }}, 50) }}</script>"
    );
    let srv = serve(move |path| match path.split('?').next().unwrap() {
        "/" => Reply::new(200, Some("text/html"), page.clone()),
        "/empty" => Reply::new(200, Some("text/html"), "<p>empty"),
        "/sink" => Reply::new(200, Some("text/html"), "<script>console.log('sink ' + (window === top) + ' ' + location.search)</script>"),
        _ => Reply::new(404, Some("text/plain"), "no"),
    });
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || lines(srv.url("/"))).unwrap().join().unwrap()
}

#[test]
fn a_post_to_a_named_iframe_loads_in_the_iframe() {
    assert_eq!(run("post"), ["sink false ", "top /"].map(String::from).to_vec());
}

#[test]
fn a_get_to_a_named_iframe_loads_in_the_iframe() {
    assert_eq!(run("get"), ["sink false ?token=t1", "top /"].map(String::from).to_vec());
}

#[test]
fn a_post_to_a_blank_named_iframe_loads_in_the_iframe() {
    assert_eq!(run_with("post", ""), ["sink false ", "top /"].map(String::from).to_vec());
}
