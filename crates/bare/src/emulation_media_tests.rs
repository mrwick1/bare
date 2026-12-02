//! Tests of `emulation.rs`: what a page reads back with an emulation set (media queries, `navigator`, `window`, the wire identity), that a
//! live change cascades again and fires `change`, and that `None` gives the real browser back. Written by hand from the CSSOM View, Media
//! Queries 5 and UA Client Hints specifications; nothing was compared with Chrome.

use crate::browser::*;
use crate::emulation::Emulation;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const PAGE: &str = "<!doctype html><html><head><style>
#a { color: blue }
@media (prefers-color-scheme: dark) { #a { color: red } }
@media (pointer: coarse) { #a { background-color: green } }
@media (prefers-reduced-motion: reduce) { #a { opacity: 0.5 } }
</style></head><body><div id=a></div></body></html>";

const PIXEL: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.7632.6 Mobile Safari/537.36";
const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1";

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn at(page: &str) -> Browser {
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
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

fn phone() -> Emulation {
    Emulation {
        user_agent: Some(PIXEL.into()),
        platform: Some("Linux armv81".into()),
        device_scale_factor: Some(2.625),
        is_mobile: true,
        has_touch: Some(true),
        screen: Some((412.0, 915.0)),
        ..Default::default()
    }
}

const READ: &str = "[navigator.userAgent === '%UA%', navigator.appVersion === '%UA%'.slice(8), navigator.platform, navigator.maxTouchPoints, devicePixelRatio, screen.width, screen.height, screen.availHeight, navigator.userAgentData.mobile, navigator.userAgentData.platform].join('|')";

#[test]
fn a_phone_reads_back_in_javascript() {
    big(|| {
        let mut b = at(PAGE);
        b.set_emulation(Some(&phone())).unwrap();
        assert_eq!(js(&mut b, &READ.replace("%UA%", PIXEL)), "true|true|Linux armv81|5|2.625|412|915|915|true|Android");
        assert_eq!(js(&mut b, "navigator.userAgentData.toJSON().mobile + '|' + navigator.userAgentData.toJSON().platform"), "true|Android");
        // Touch handlers exist as null on a window, a document and an element.
        assert_eq!(js(&mut b, "['ontouchstart' in window, 'ontouchend' in document, 'ontouchmove' in document.body, window.ontouchstart, document.getElementById('a').ontouchcancel].join('|')"), "true|true|true||");
    });
}

#[test]
fn no_emulation_is_the_real_browser() {
    big(|| {
        let mut b = at(PAGE);
        b.set_emulation(None).unwrap();
        let ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/155.0.0.0 Safari/537.36";
        assert_eq!(js(&mut b, &READ.replace("%UA%", ua)), "true|true|Linux x86_64|0|1|1280|800|800|false|Linux");
        assert_eq!(js(&mut b, "['ontouchstart' in window, 'ontouchstart' in document.body].join()"), "false,false");
        assert_eq!(js(&mut b, "['(pointer: fine)', '(hover: hover)', '(pointer: coarse)', '(hover: none)', '(resolution: 1dppx)'].map(q => matchMedia(q).matches).join()"), "true,true,false,false,true");
    });
}

#[test]
fn the_media_features_follow_the_emulation_and_none_gives_them_back() {
    big(|| {
        let mut b = at(PAGE);
        let q = "['(pointer: coarse)', '(any-pointer: coarse)', '(hover: none)', '(pointer: fine)', '(hover: hover)', '(min-resolution: 2dppx)', '(prefers-color-scheme: dark)', '(prefers-reduced-motion: reduce)'].map(q => matchMedia(q).matches).join()";
        b.set_emulation(Some(&Emulation { dark: Some(true), reduced_motion: true, ..phone() })).unwrap();
        assert_eq!(js(&mut b, q), "true,true,true,false,false,true,true,true");
        // `has_touch: false` on a mobile device keeps the mouse; `is_mobile` alone is coarse.
        b.set_emulation(Some(&Emulation { has_touch: Some(false), ..phone() })).unwrap();
        assert_eq!(js(&mut b, "matchMedia('(pointer: coarse)').matches + ',' + matchMedia('(pointer: fine)').matches + ',' + ('ontouchstart' in window)"), "false,true,false");
        b.set_emulation(Some(&Emulation { is_mobile: true, ..Default::default() })).unwrap();
        assert_eq!(js(&mut b, "matchMedia('(pointer: coarse)').matches + ',' + ('ontouchstart' in window) + ',' + navigator.maxTouchPoints"), "true,false,0");
        b.set_emulation(None).unwrap();
        assert_eq!(js(&mut b, q), "false,false,false,true,true,false,false,false");
    });
}

#[test]
fn style_rules_follow_the_media_features_also_after_a_live_change() {
    big(|| {
        let mut b = at(PAGE);
        js(&mut b, "var cs = getComputedStyle(document.getElementById('a')); cs.color");
        assert_eq!(js(&mut b, "cs.color + '|' + cs.backgroundColor + '|' + cs.opacity"), "rgb(0, 0, 255)|rgba(0, 0, 0, 0)|1");
        b.set_emulation(Some(&Emulation { dark: Some(true), reduced_motion: true, ..phone() })).unwrap();
        assert_eq!(js(&mut b, "cs.color + '|' + cs.backgroundColor + '|' + cs.opacity"), "rgb(255, 0, 0)|rgb(0, 128, 0)|0.5");
        b.set_emulation(Some(&Emulation { dark: Some(false), ..phone() })).unwrap();
        assert_eq!(js(&mut b, "cs.color + '|' + cs.backgroundColor + '|' + cs.opacity"), "rgb(0, 0, 255)|rgb(0, 128, 0)|1");
        b.set_emulation(None).unwrap();
        assert_eq!(js(&mut b, "cs.color + '|' + cs.backgroundColor + '|' + cs.opacity"), "rgb(0, 0, 255)|rgba(0, 0, 0, 0)|1");
        // The rendered frame is made again too: the render key moved.
        let before = b.render_key();
        b.set_emulation(Some(&Emulation { dark: Some(true), ..Default::default() })).unwrap();
        assert_ne!(before, b.render_key());
    });
}

#[test]
fn a_live_change_fires_change_at_the_lists_that_flip() {
    big(|| {
        let mut b = at(PAGE);
        js(&mut b, "var log = []; var dark = matchMedia('(prefers-color-scheme: dark)'); var touch = matchMedia('(pointer: coarse)'); var other = matchMedia('(min-width: 10px)');
            dark.onchange = e => log.push('dark:' + e.matches); touch.onchange = e => log.push('touch:' + e.matches); other.onchange = e => log.push('other');");
        assert_eq!(b.set_emulation(Some(&Emulation { dark: Some(true), ..Default::default() })).unwrap(), 1);
        assert_eq!(b.set_emulation(Some(&Emulation { dark: Some(true), ..phone() })).unwrap(), 1, "only the pointer changed");
        assert_eq!(js(&mut b, "log.join()"), "dark:true,touch:true");
        assert_eq!(b.set_emulation(None).unwrap(), 2);
        assert_eq!(js(&mut b, "log.join()"), "dark:true,touch:true,dark:false,touch:false");
    });
}

#[test]
fn a_live_change_makes_the_navigator_and_the_screen_again() {
    big(|| {
        let mut b = at(PAGE);
        assert_eq!(js(&mut b, "[navigator.maxTouchPoints, devicePixelRatio, screen.width].join()"), "0,1,1280");
        b.set_emulation(Some(&phone())).unwrap();
        assert_eq!(js(&mut b, "[navigator.maxTouchPoints, devicePixelRatio, screen.width, navigator.appVersion === navigator.userAgent.slice(8)].join()"), "5,2.625,412,true");
        b.set_emulation(None).unwrap();
        assert_eq!(js(&mut b, "[navigator.maxTouchPoints, devicePixelRatio, screen.width, navigator.userAgent.includes('Linux x86_64')].join()"), "0,1,1280,true");
    });
}

#[test]
fn an_iphone_string_has_no_client_hints() {
    big(|| {
        let mut b = at(PAGE);
        let e = Emulation { user_agent: Some(IPHONE.into()), is_mobile: true, ..Default::default() };
        b.set_emulation(Some(&e)).unwrap();
        assert_eq!(js(&mut b, "typeof navigator.userAgentData + '|' + navigator.userAgent.includes('iPhone')"), "undefined|true");
        assert!(crate::browser_web::wire_identity(Some(&e)).hints.is_empty());
        assert_eq!(&*crate::browser_web::wire_identity(Some(&e)).user_agent, IPHONE);
    });
}

#[test]
fn the_wire_identity_follows_the_emulation() {
    let real = crate::browser_web::wire_identity(None);
    assert_eq!(real.hints[1], ("sec-ch-ua-mobile", "?0".to_string()));
    assert_eq!(real.hints[2], ("sec-ch-ua-platform", "\"Linux\"".to_string()));
    let id = crate::browser_web::wire_identity(Some(&phone()));
    assert_eq!(&*id.user_agent, PIXEL);
    assert_eq!(id.hints[0], real.hints[0], "the brands stay");
    assert_eq!(id.hints[1], ("sec-ch-ua-mobile", "?1".to_string()));
    assert_eq!(id.hints[2], ("sec-ch-ua-platform", "\"Android\"".to_string()));
    // An emulation that sets no user agent keeps the string of the browser.
    let dark = crate::browser_web::wire_identity(Some(&Emulation { dark: Some(true), ..Default::default() }));
    assert_eq!(dark, real);
}
