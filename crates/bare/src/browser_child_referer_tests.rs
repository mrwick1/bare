//! The document request of an iframe sends `Referer`. The Google sign-in button (`accounts.google.com/gsi/button`) answers 400 to a
//! request without it, so the button on the LinkedIn login page stayed empty.

use crate::browser_fetch_tests::{Rec, reply, serve};
use crate::browser_session::{Session, SessionConfig};

const HTML: &[(&str, &str)] = &[("Content-Type", "text/html")];

fn referer(recs: &[Rec], path: &str) -> String {
    recs.iter().find(|r| r.path == path).unwrap_or_else(|| panic!("no request for {path}")).header("referer").join(",")
}

#[test]
fn a_frame_document_sends_the_url_to_its_own_origin_and_only_the_origin_to_another() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        let other = serve(|_| reply(200, HTML, b"<p>far</p>"));
        let far = format!("http://localhost:{}", other.port);
        let page = format!("<iframe src=/near></iframe><iframe src='{far}/far'></iframe><iframe src=/moved></iframe>");
        let srv = serve(move |r| match r.path.as_str() {
            "/login?a=1" => reply(200, HTML, page.as_bytes()),
            "/moved" => reply(302, &[("Location", &format!("{far}/after"))], b""),
            _ => reply(200, HTML, b"<p>near</p>"),
        });
        let origin = format!("http://127.0.0.1:{}/", srv.port);
        let mut c = SessionConfig::new(&format!("{origin}login?a=1#top"));
        c.virtual_clock = true;
        Session::new(c).run();
        let (near, far) = (srv.recs(), other.recs());
        assert_eq!(referer(&near, "/login?a=1"), "");
        assert_eq!(referer(&near, "/near"), format!("{origin}login?a=1"));
        assert_eq!(referer(&near, "/moved"), format!("{origin}login?a=1"));
        assert_eq!(referer(&far, "/far"), origin);
        assert_eq!(referer(&far, "/after"), origin);
    }).unwrap().join().unwrap();
}
