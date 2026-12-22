//! The window scale reaches the page (`Session::set_window_scale`, `docs/internal/design-hidpi.md` step 4): `devicePixelRatio` and the
//! `resolution` media feature give it, the next document keeps it, and an emulation that sets its own device scale wins.

use crate::browser_fetch_tests::big;
use crate::browser_session::*;
use crate::emulation::Emulation;
use std::time::Duration;

const URL: &str = "data:text/html,<p>x</p>";

fn page() -> Session {
    let mut c = SessionConfig::new(URL);
    c.virtual_clock = true;
    c.page.quiet = Duration::from_millis(100);
    let mut s = Session::new(c);
    assert_eq!(s.run().stop, SessionStop::Page(crate::Stop::Settled));
    s
}

fn js(s: &mut Session, src: &str) -> String {
    s.browser().expect("a document").script_text(src).expect("the script ran").1
}

const READ: &str = "devicePixelRatio + ' ' + matchMedia('(resolution: 2dppx)').matches";

#[test]
fn the_window_scale_is_the_device_pixel_ratio() {
    big(|| {
        let mut s = page();
        assert_eq!(js(&mut s, READ), "1 false");
        s.set_window_scale(2.0, 1.0).unwrap();
        assert_eq!(js(&mut s, READ), "2 true");
        assert_eq!(s.navigate(None).stop, SessionStop::Page(crate::Stop::Settled));
        assert_eq!(js(&mut s, READ), "2 true");
        s.set_window_scale(1.0, 2.0).unwrap();
        assert_eq!(js(&mut s, READ), "1 false");
    });
}

#[test]
fn an_emulated_device_scale_wins_over_the_window() {
    big(|| {
        let mut s = page();
        s.set_emulation(Some(Emulation { device_scale_factor: Some(3.0), ..Default::default() })).unwrap();
        s.set_window_scale(2.0, 1.0).unwrap();
        assert_eq!(js(&mut s, "String(devicePixelRatio)"), "3");
    });
}
