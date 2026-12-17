//! Evacuation is on by default, with a quiet time of 250 ms. The driver's `expect js` check (`AnyBrowser::script_true`) does not
//! count as a script run of the page, so a check that polls does not block the idle collection.

use crate::browser::{Browser, BrowserLimits};
use crate::browser_any::AnyBrowser;
use crate::eng::Ops;
use crate::eng_new::New;
use std::time::Duration;

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

fn browser() -> Browser<New> {
    Browser::<New>::make(bare_html::tree::parse("<!doctype html><p>quiet</p>"), BrowserLimits::default(), Default::default(), Default::default()).unwrap()
}

#[test]
fn evacuation_is_on_with_a_quiet_time_of_250_ms() {
    big(|| {
        if std::env::var_os("BARE_EVAC").is_some() || std::env::var_os("BARE_EVAC_QUIET_MS").is_some() {
            return;
        }
        let b = browser();
        let (_, quiet, idle) = b.it.evac_idle().expect("evacuation is on by default");
        assert_eq!((quiet, idle), (Duration::from_millis(250), Duration::from_secs(30)));
    });
}

#[test]
fn script_true_keeps_the_time_of_the_last_page_script() {
    big(|| {
        let mut b = browser();
        b.it.evac_min = Some(0);
        b.run_script("globalThis.x = 1").unwrap();
        let ran = b.it.evac_idle().unwrap().0;
        assert!(ran.is_some());
        std::thread::sleep(Duration::from_millis(5));
        let mut any: AnyBrowser = b.into();
        assert!(any.script_true("x === 1").unwrap());
        assert!(any.script_true("Promise.resolve().then(() => {}), true").unwrap());
        let AnyBrowser::New(b) = &any;
        assert_eq!(b.it.evac_idle().unwrap().0, ran);
    });
}
