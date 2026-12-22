//! A resize of the window reaches the documents that load after it (`Session::set_viewport`). Before, each new document started at
//! the viewport of the first open.

use crate::browser_fetch_tests::big;
use crate::browser_session::*;
use std::time::Duration;

#[test]
fn the_next_document_starts_at_the_new_viewport() {
    big(|| {
        let mut c = SessionConfig::new("data:text/html,<p>x</p>");
        c.virtual_clock = true;
        c.page.quiet = Duration::from_millis(100);
        c.viewport = Some((1280.0, 800.0));
        let mut s = Session::new(c);
        assert_eq!(s.run().stop, SessionStop::Page(crate::Stop::Settled));
        s.set_viewport(960.0, 540.0).unwrap();
        let js = |s: &mut Session| s.browser().expect("a document").script_text("innerWidth + 'x' + innerHeight").expect("the script ran").1;
        assert_eq!(js(&mut s), "960x540");
        assert_eq!(s.navigate(None).stop, SessionStop::Page(crate::Stop::Settled));
        assert_eq!(js(&mut s), "960x540");
    });
}
