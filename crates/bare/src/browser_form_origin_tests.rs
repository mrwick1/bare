//! A form POST sends `Origin` and `Referer` as Chrome does. Django over HTTPS answers "CSRF Verification Failed" to a POST without them.

use crate::browser_fetch_tests::{Rec, reply, serve};
use crate::browser_session::{Session, SessionConfig};

const HTML: &[(&str, &str)] = &[("Content-Type", "text/html")];
const SUBMIT: &str = "<script>document.forms[0].submit()</script>";

fn hdr(recs: &[Rec], path: &str, name: &str) -> String {
    recs.iter().find(|r| r.path == path).unwrap_or_else(|| panic!("no request for {path}")).header(name).join(",")
}

fn run(url: String) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let mut c = SessionConfig::new(&url);
        c.virtual_clock = true;
        Session::new(c).run();
    }).unwrap().join().unwrap();
}

/// A page at `/login?a=1` with a form (`method`, `action`); `inner` is the form page of a frame test (the top page then holds an iframe).
fn page(method: &str, action: &str, frame: bool) -> String {
    let form = format!("<form method={method} action='{action}'><input name=k value=v></form>{SUBMIT}");
    if frame { "<iframe src=/form></iframe>".into() } else { form }
}

fn form_of(method: &str, action: &str) -> String {
    format!("<form method={method} action='{action}'><input name=k value=v></form>{SUBMIT}")
}

fn same_origin(frame: bool) {
    let form = form_of("post", "/sink");
    let top = if frame { page("post", "/sink", true) } else { form.clone() };
    let srv = serve(move |r| match r.path.as_str() {
        "/login?a=1" => reply(200, HTML, top.as_bytes()),
        "/form" => reply(200, HTML, form.as_bytes()),
        _ => reply(200, HTML, b"<p>done</p>"),
    });
    let origin = format!("http://127.0.0.1:{}", srv.port);
    run(format!("{origin}/login?a=1#frag"));
    let recs = srv.recs();
    assert_eq!(hdr(&recs, "/sink", "origin"), origin);
    assert_eq!(hdr(&recs, "/sink", "referer"), if frame { format!("{origin}/form") } else { format!("{origin}/login?a=1") });
}

#[test]
fn a_top_level_same_origin_post_sends_origin_and_the_full_referer() {
    same_origin(false);
}

#[test]
fn a_frame_same_origin_post_sends_origin_and_the_full_referer() {
    same_origin(true);
}

fn cross_origin(frame: bool) {
    let other = serve(|_| reply(200, HTML, b"<p>far</p>"));
    let action = format!("http://localhost:{}/sink", other.port);
    let form = form_of("post", &action);
    let top = if frame { page("post", &action, true) } else { form.clone() };
    let srv = serve(move |r| match r.path.as_str() {
        "/login" => reply(200, HTML, top.as_bytes()),
        _ => reply(200, HTML, form.as_bytes()),
    });
    let origin = format!("http://127.0.0.1:{}", srv.port);
    run(format!("{origin}/login"));
    let recs = other.recs();
    assert_eq!(hdr(&recs, "/sink", "origin"), origin);
    assert_eq!(hdr(&recs, "/sink", "referer"), format!("{origin}/"));
}

#[test]
fn a_top_level_cross_origin_post_sends_the_origin_of_the_page_and_an_origin_referer() {
    cross_origin(false);
}

#[test]
fn a_frame_cross_origin_post_sends_the_origin_of_the_page_and_an_origin_referer() {
    cross_origin(true);
}

#[test]
fn a_307_redirect_of_a_post_is_refused_and_the_body_goes_to_no_other_hop() {
    let third = serve(|_| reply(200, HTML, b"<p>3</p>"));
    let other = serve({
        let to = format!("http://localhost:{}/third", third.port);
        move |_| reply(307, &[("Location", &to)], b"")
    });
    let to = format!("http://localhost:{}/second", other.port);
    let srv = serve(move |r| match r.path.as_str() {
        "/login" => reply(200, HTML, form_of("post", "/first").as_bytes()),
        "/first" => reply(307, &[("Location", &to)], b""),
        _ => reply(200, HTML, b""),
    });
    run(format!("http://127.0.0.1:{}/login", srv.port));
    assert_eq!(hdr(&srv.recs(), "/first", "origin"), format!("http://127.0.0.1:{}", srv.port));
    assert!(other.recs().is_empty() && third.recs().is_empty());
}

fn redirect_to_get(status: u16, frame: bool) {
    let other = serve(|_| reply(200, HTML, b"<p>far</p>"));
    let to = format!("http://localhost:{}/after", other.port);
    let form = form_of("post", "/first");
    let top = if frame { page("post", "/first", true) } else { form.clone() };
    let srv = serve(move |r| match r.path.as_str() {
        "/login" => reply(200, HTML, top.as_bytes()),
        "/form" => reply(200, HTML, form.as_bytes()),
        "/first" => reply(status, &[("Location", &to)], b""),
        _ => reply(200, HTML, b""),
    });
    let origin = format!("http://127.0.0.1:{}", srv.port);
    run(format!("{origin}/login"));
    assert_eq!(hdr(&srv.recs(), "/first", "origin"), origin);
    let recs = other.recs();
    assert_eq!(hdr(&recs, "/after", "origin"), "", "a GET after a redirect has no Origin");
    assert_eq!(recs.iter().find(|r| r.path == "/after").unwrap().method, "GET");
}

#[test]
fn a_302_or_303_redirect_turns_the_post_into_a_get_with_no_origin() {
    for status in [302, 303] {
        redirect_to_get(status, false);
        redirect_to_get(status, true);
    }
}

#[test]
fn a_get_form_and_a_plain_load_send_no_origin_and_a_top_level_one_no_referer() {
    let srv = serve(|r| match r.path.split('?').next().unwrap() {
        "/login" => reply(200, HTML, format!("<a href=/link>l</a>{}", form_of("get", "/sink")).as_bytes()),
        _ => reply(200, HTML, b"<p>done</p>"),
    });
    run(format!("http://127.0.0.1:{}/login", srv.port));
    let recs = srv.recs();
    for p in ["/login", "/sink?k=v"] {
        assert_eq!(hdr(&recs, p, "origin"), "", "{p}");
        assert_eq!(hdr(&recs, p, "referer"), "", "{p}");
    }
}

#[test]
fn a_form_of_a_data_page_sends_origin_null_and_no_referer() {
    let srv = serve(|_| reply(200, HTML, b"<p>done</p>"));
    let page = form_of("post", &format!("http://127.0.0.1:{}/sink", srv.port));
    run(format!("data:text/html,{}", page.replace('%', "%25").replace('#', "%23").replace(' ', "%20")));
    let recs = srv.recs();
    assert_eq!(hdr(&recs, "/sink", "origin"), "null");
    assert_eq!(hdr(&recs, "/sink", "referer"), "");
}
