//! `StorageEvent` exists as a constructor (HTML Standard, Web storage). React storage hooks fire `new StorageEvent(...)` on `window`
//! after a write, and the page failed with a `ReferenceError` without it.

use crate::browser::*;
use crate::browser_navigation::WebStorage;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<!doctype html><html><body></body></html>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    b.set_document_url("https://web.example/").unwrap();
    b.attach_storage(WebStorage::default());
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

#[test]
fn the_constructor_makes_events() {
    assert_eq!(
        js("var e = new StorageEvent('local-storage', { key: 'k' }); [e instanceof StorageEvent, e instanceof Event, e.type, e.key, e.oldValue, e.newValue, e.url, e.storageArea, e.bubbles, String(e)].join('|')"),
        "true|true|local-storage|k|||||false|[object StorageEvent]"
    );
    assert_eq!(js("var e = new StorageEvent('x'); [e.key === null, e.oldValue === null, e.newValue === null, e.url === '', e.storageArea === null].join()"), "true,true,true,true,true");
    assert_eq!(
        js("var e = new StorageEvent('storage', { key: null, oldValue: 1, newValue: 'b', url: 'u', storageArea: localStorage, bubbles: true }); [e.key === null, e.oldValue, e.newValue, e.url, e.storageArea === localStorage, e.bubbles].join()"),
        "true,1,b,u,true,true"
    );
    assert_eq!(js("var n = 0; addEventListener('local-storage', function (e) { n += e.key === 'k' }); dispatchEvent(new StorageEvent('local-storage', { key: 'k' })); n"), "1");
    assert_eq!(js("try { new StorageEvent() } catch (e) { e.name }"), "TypeError");
    assert_eq!(js("try { StorageEvent('x') } catch (e) { e.name }"), "TypeError");
    assert_eq!(js("try { new StorageEvent('x', { storageArea: {} }) } catch (e) { e.name }"), "TypeError");
}
