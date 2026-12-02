//! Tests of `navigator.geolocation` with an emulation (`browser_geolocation.rs`): the position, the permission (emulated, then the decision
//! of the origin), the order of the checks, the watchers, and `permissions.query`. Written by hand from the Geolocation API and Permissions
//! specifications; nothing was compared with Chrome.

use crate::browser::*;
use crate::browser_fetch::{FetchConfig, FetchLimits};
use crate::browser_navigation_storage::Permission;
use crate::emulation::{Emulation, Geo};
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use bare_net::http::Client;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn at(url: &str) -> Browser {
    let mut b = Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.configure_fetch(FetchConfig { base_url: Some(url.into()), client: Client::new(), limits: FetchLimits::default() }).expect("fetch");
    b.set_document_url(url).expect("url");
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

fn pump(b: &mut Browser) {
    b.advance_time(10.0, 1000).expect("advance");
}

const PARIS: Geo = Geo { latitude: 48.85, longitude: 2.35, accuracy: 25.0 };

fn emu(geolocation: Option<Geo>, geolocation_permission: Option<bool>) -> Emulation {
    Emulation { geolocation, geolocation_permission, ..Default::default() }
}

/// One `getCurrentPosition`: what the success or the error callback got, after the tasks ran.
fn once(b: &mut Browser) -> String {
    js(b, "var out = 'none'; navigator.geolocation.getCurrentPosition(p => { out = 'ok:' + JSON.stringify(p.coords.toJSON()); }, e => { out = 'err:' + e.code + ':' + e.message; });");
    assert_eq!(js(b, "out"), "none", "the result comes in a later task");
    pump(b);
    js(b, "out")
}

#[test]
fn a_position_is_given_with_the_permission_granted_by_it() {
    big(|| {
        let mut b = at("https://example.test/");
        b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap();
        assert_eq!(once(&mut b), r#"ok:{"accuracy":25,"latitude":48.85,"longitude":2.35,"altitude":null,"altitudeAccuracy":null,"heading":null,"speed":null}"#);
        assert_eq!(js(&mut b, "var p; navigator.geolocation.getCurrentPosition(x => p = x); 0"), "0");
        pump(&mut b);
        assert_eq!(js(&mut b, "[p instanceof GeolocationPosition, p.coords instanceof GeolocationCoordinates, Math.abs(p.timestamp - Date.now()) < 60000, Object.prototype.toString.call(p)].join()"), "true,true,true,[object GeolocationPosition]");
    });
}

#[test]
fn the_permission_is_checked_before_the_position() {
    big(|| {
        let mut b = at("https://example.test/");
        // Denied, with a position: code 1.
        b.set_emulation(Some(&emu(Some(PARIS), Some(false)))).unwrap();
        assert_eq!(once(&mut b), "err:1:User denied Geolocation");
        // Denied, with no position: still code 1.
        b.set_emulation(Some(&emu(None, Some(false)))).unwrap();
        assert_eq!(once(&mut b), "err:1:User denied Geolocation");
        // Granted, with no position: code 2.
        b.set_emulation(Some(&emu(None, Some(true)))).unwrap();
        assert_eq!(once(&mut b), "err:2:Position unavailable");
    });
}

#[test]
fn with_no_emulation_the_decision_of_the_origin_decides() {
    big(|| {
        let mut b = at("https://example.test/");
        assert_eq!(once(&mut b), "err:1:User denied Geolocation");
        b.set_permission("https://example.test", "geolocation", Some(Permission::Granted)).unwrap();
        assert_eq!(once(&mut b), "err:2:Position unavailable", "granted by the origin, and no position");
        // The emulated permission wins over the decision of the origin.
        b.set_emulation(Some(&emu(Some(PARIS), Some(false)))).unwrap();
        assert_eq!(once(&mut b), "err:1:User denied Geolocation");
        b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap();
        assert!(once(&mut b).starts_with("ok:"));
        b.set_emulation(None).unwrap();
        assert_eq!(once(&mut b), "err:2:Position unavailable");
    });
}

#[test]
fn a_page_that_is_not_a_secure_context_gets_code_1() {
    big(|| {
        let mut b = at("http://example.test/");
        b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap();
        assert_eq!(once(&mut b), "err:1:Only secure origins are allowed (see: https://goo.gl/Y0ZkNV).");
        let mut b = at("http://127.0.0.1:8080/");
        b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap();
        assert!(once(&mut b).starts_with("ok:"), "a loopback page is a secure context");
    });
}

#[test]
fn a_watcher_is_called_again_when_the_emulation_changes() {
    big(|| {
        let mut b = at("https://example.test/");
        b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap();
        js(&mut b, "var log = []; var id = navigator.geolocation.watchPosition(p => log.push(p.coords.latitude), e => log.push('e' + e.code)); var id2 = navigator.geolocation.watchPosition(p => log.push('b' + p.coords.latitude)); [id, id2].join()");
        assert_eq!(js(&mut b, "[id, id2].join()"), "1,2");
        pump(&mut b);
        assert_eq!(js(&mut b, "log.join()"), "48.85,b48.85");
        b.set_emulation(Some(&emu(Some(Geo { latitude: 35.68, longitude: 139.69, accuracy: 0.0 }), None))).unwrap();
        assert_eq!(js(&mut b, "log.join()"), "48.85,b48.85,35.68,b35.68", "called at once, in the order of the watchers");
        js(&mut b, "navigator.geolocation.clearWatch(id2)");
        b.set_emulation(Some(&emu(Some(PARIS), Some(false)))).unwrap();
        assert_eq!(js(&mut b, "log.join()"), "48.85,b48.85,35.68,b35.68,e1", "the second watcher is cleared; the first gets the error");
        // The same emulation again: nothing is called.
        b.set_emulation(Some(&emu(Some(PARIS), Some(false)))).unwrap();
        assert_eq!(js(&mut b, "log.length"), "5");
        // A cleared watcher gets no initial result.
        js(&mut b, "var id3 = navigator.geolocation.watchPosition(p => log.push('c')); navigator.geolocation.clearWatch(id3);");
        pump(&mut b);
        assert_eq!(js(&mut b, "log.length + '|' + id3"), "5|3");
    });
}

#[test]
fn permissions_query_follows_the_same_lookup() {
    big(|| {
        let mut b = at("https://example.test/");
        let query = |b: &mut Browser| {
            js(b, "var st = ''; navigator.permissions.query({name: 'geolocation'}).then(s => { st = s.state; });");
            pump(b);
            js(b, "st")
        };
        assert_eq!(query(&mut b), "prompt", "no decision");
        b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap();
        assert_eq!(query(&mut b), "granted");
        b.set_emulation(Some(&emu(Some(PARIS), Some(false)))).unwrap();
        assert_eq!(query(&mut b), "denied");
        b.set_emulation(None).unwrap();
        b.set_permission("https://example.test", "geolocation", Some(Permission::Granted)).unwrap();
        assert_eq!(query(&mut b), "granted");
    });
}

#[test]
fn the_interfaces_follow_the_specification() {
    big(|| {
        let mut b = at("https://example.test/");
        assert_eq!(js(&mut b, "navigator.geolocation === navigator.geolocation && navigator.geolocation instanceof Geolocation"), "true");
        assert_eq!(js(&mut b, "[GeolocationPositionError.PERMISSION_DENIED, GeolocationPositionError.POSITION_UNAVAILABLE, GeolocationPositionError.TIMEOUT].join()"), "1,2,3");
        assert_eq!(js(&mut b, "try { new GeolocationPosition(); } catch (e) { e.name + ':' + e.message }"), "TypeError:Illegal constructor");
        assert_eq!(js(&mut b, "try { navigator.geolocation.getCurrentPosition(); } catch (e) { e.name }"), "TypeError");
        assert_eq!(js(&mut b, "try { navigator.geolocation.getCurrentPosition(function () {}, 5); } catch (e) { e.name }"), "TypeError");
        assert_eq!(js(&mut b, "navigator.geolocation.watchPosition(function () {}, null) > 0"), "true");
    });
}

#[test]
fn a_page_that_never_reads_geolocation_takes_a_change_with_no_cost() {
    big(|| {
        let mut b = at("https://example.test/");
        assert_eq!(b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap(), 0);
        assert_eq!(b.set_emulation(Some(&emu(None, Some(false)))).unwrap(), 0);
        assert_eq!(once(&mut b), "err:1:User denied Geolocation");
    });
}

#[test]
fn a_permission_status_gets_change_when_the_emulation_moves_its_state() {
    big(|| {
        let mut b = at("https://example.test/");
        js(&mut b, "var log = []; var status; navigator.permissions.query({name: 'geolocation'}).then(s => { status = s; s.onchange = () => log.push(s.state); });");
        pump(&mut b);
        b.set_emulation(Some(&emu(Some(PARIS), None))).unwrap();
        b.set_emulation(Some(&emu(Some(Geo { latitude: 1.0, longitude: 1.0, accuracy: 0.0 }), None))).unwrap();
        b.set_emulation(Some(&emu(Some(PARIS), Some(false)))).unwrap();
        assert_eq!(js(&mut b, "log.join()"), "granted,denied", "one event for each move of the state, none for a new position");
    });
}
