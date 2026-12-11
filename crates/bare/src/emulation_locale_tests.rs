//! Tests of the locale and the timezone of `emulation.rs`: what a page reads back (`navigator.language`, `Date`, `Intl`), the
//! `Accept-Language` of the wire identity, `languagechange`, and that `None` gives the machine back. Written by hand from the HTML
//! (`navigator.languages`), ECMAScript (`Date` local time) and ECMA-402 specifications; nothing was compared with Chrome.

use crate::browser::*;
use crate::emulation::Emulation;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn at() -> Browser {
    let mut b = Browser::new(tree::parse("<!doctype html><body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_document_url("https://example.com/").unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

fn emu(locale: Option<&str>, timezone: Option<&str>) -> Emulation {
    Emulation { locale: locale.map(String::from), timezone: timezone.map(String::from), ..Default::default() }
}

const NOON: &str = "new Date(Date.UTC(2026, 0, 15, 12, 0, 0))";

#[test]
fn a_locale_reads_back_in_navigator_and_intl() {
    big(|| {
        let mut b = at();
        b.set_emulation(Some(&emu(Some("en-GB"), None))).unwrap();
        assert_eq!(js(&mut b, "[navigator.language, navigator.languages.join('+'), Object.isFrozen(navigator.languages)].join('|')"), "en-GB|en-GB+en|true");
        assert_eq!(js(&mut b, "navigator.languages === navigator.languages"), "true");
        assert_eq!(js(&mut b, "new Intl.DateTimeFormat().resolvedOptions().locale"), "en-GB");
        assert_eq!(js(&mut b, "new Intl.DateTimeFormat('en-US', {timeZone: 'UTC'}).resolvedOptions().locale"), "en-US");
        assert_eq!(js(&mut b, "Intl.DateTimeFormat.supportedLocalesOf(['en-GB', 'en-US']).join()"), "en-GB,en-US");
        // A tag that has data: Intl formats with it.
        b.set_emulation(Some(&emu(Some("fr-CA"), None))).unwrap();
        assert_eq!(js(&mut b, "navigator.language + '|' + navigator.languages.join('+')"), "fr-CA|fr-CA+fr");
        assert_eq!(js(&mut b, "new Intl.NumberFormat().format(1234.5)"), "1\u{a0}234,5");
        assert_eq!(js(&mut b, "new Intl.DateTimeFormat().resolvedOptions().locale"), "fr-CA");
        // A tag that has no data: the tag is kept in `navigator`, and Intl formats with the en-US data.
        b.set_emulation(Some(&emu(Some("sw-KE"), None))).unwrap();
        assert_eq!(js(&mut b, "navigator.language + '|' + navigator.languages.join('+')"), "sw-KE|sw-KE+sw");
        assert_eq!(js(&mut b, "new Intl.NumberFormat().format(1234.5)"), "1,234.5");
        assert_eq!(js(&mut b, "new Intl.DateTimeFormat().resolvedOptions().locale"), "en-US");
        // A tag with no region has one language.
        b.set_emulation(Some(&emu(Some("de"), None))).unwrap();
        assert_eq!(js(&mut b, "navigator.languages.join('+')"), "de");
    });
}

#[test]
fn no_emulation_gives_the_default_locale_back() {
    big(|| {
        let mut b = at();
        let before = js(&mut b, "[navigator.language, navigator.languages.join('+'), new Intl.DateTimeFormat().resolvedOptions().locale].join('|')");
        assert_eq!(before, "en-US|en-US+en|en-US");
        b.set_emulation(Some(&emu(Some("en-GB"), None))).unwrap();
        b.set_emulation(None).unwrap();
        assert_eq!(js(&mut b, "[navigator.language, navigator.languages.join('+'), new Intl.DateTimeFormat().resolvedOptions().locale].join('|')"), before);
    });
}

#[test]
fn a_timezone_gives_the_local_time_of_date_and_intl() {
    big(|| {
        let mut b = at();
        b.set_emulation(Some(&emu(None, Some("Asia/Kolkata")))).unwrap();
        assert_eq!(js(&mut b, &format!("var d = {NOON}; [d.getHours(), d.getMinutes(), d.getTimezoneOffset()].join(':')")), "17:30:-330");
        assert_eq!(js(&mut b, "Intl.DateTimeFormat().resolvedOptions().timeZone"), "Asia/Kolkata");
        assert_eq!(js(&mut b, &format!("new Intl.DateTimeFormat('en-US', {{hour: 'numeric', minute: 'numeric', hour12: false}}).format({NOON})")), "17:30");
        // An explicit zone of the page wins.
        assert_eq!(js(&mut b, &format!("new Intl.DateTimeFormat('en-US', {{timeZone: 'UTC', hour: 'numeric', hour12: false}}).format({NOON})")), "12");
        // A zone with summer time: January is winter in New York, July is summer.
        b.set_emulation(Some(&emu(None, Some("America/New_York")))).unwrap();
        assert_eq!(js(&mut b, "[new Date(Date.UTC(2026, 0, 15, 12)).getHours(), new Date(Date.UTC(2026, 6, 15, 12)).getHours()].join()"), "7,8");
        assert_eq!(js(&mut b, "new Date(Date.UTC(2026, 6, 15, 12)).getTimezoneOffset()"), "240");
    });
}

#[test]
fn no_emulation_gives_the_machine_zone_back_and_a_bad_zone_is_ignored() {
    big(|| {
        let mut b = at();
        let machine = js(&mut b, &format!("{NOON}.getTimezoneOffset() + '|' + Intl.DateTimeFormat().resolvedOptions().timeZone"));
        b.set_emulation(Some(&emu(None, Some("Asia/Kolkata")))).unwrap();
        b.set_emulation(None).unwrap();
        assert_eq!(js(&mut b, &format!("{NOON}.getTimezoneOffset() + '|' + Intl.DateTimeFormat().resolvedOptions().timeZone")), machine);
        b.set_emulation(Some(&emu(None, Some("Mars/Olympus")))).unwrap();
        assert_eq!(js(&mut b, &format!("{NOON}.getTimezoneOffset() + '|' + Intl.DateTimeFormat().resolvedOptions().timeZone")), machine);
    });
}

#[test]
fn the_wire_identity_carries_accept_language() {
    let id = |l: Option<&str>| crate::browser_web::wire_identity(Some(&emu(l, None))).accept_language;
    assert_eq!(id(Some("fr-CA")).as_deref(), Some("fr-CA,fr;q=0.9"));
    assert_eq!(id(Some("de")).as_deref(), Some("de"));
    assert_eq!(id(None), None);
    assert_eq!(crate::browser_web::wire_identity(None).accept_language, None);
    // Safari on iPhone has no client hints, and still has a language.
    let iphone = Emulation { user_agent: Some("Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X)".into()), locale: Some("ja-JP".into()), ..Default::default() };
    assert_eq!(crate::browser_web::wire_identity(Some(&iphone)).accept_language.as_deref(), Some("ja-JP,ja;q=0.9"));
}

#[test]
fn a_live_locale_change_fires_languagechange_once_and_a_timezone_change_does_not() {
    big(|| {
        let mut b = at();
        js(&mut b, "var n = 0; addEventListener('languagechange', () => n++); var seen = '';");
        b.set_emulation(Some(&emu(Some("en-GB"), None))).unwrap();
        js(&mut b, "seen = navigator.language");
        assert_eq!(js(&mut b, "n + '|' + seen"), "1|en-GB");
        b.set_emulation(Some(&emu(Some("en-GB"), Some("Asia/Kolkata")))).unwrap();
        assert_eq!(js(&mut b, "n"), "1");
        b.set_emulation(Some(&emu(Some("en-IN"), Some("Asia/Kolkata")))).unwrap();
        assert_eq!(js(&mut b, "n + '|' + navigator.language + '|' + navigator.languages.join('+')"), "2|en-IN|en-IN+en");
        b.set_emulation(None).unwrap();
        assert_eq!(js(&mut b, "n + '|' + navigator.language"), "3|en-US");
    });
}
