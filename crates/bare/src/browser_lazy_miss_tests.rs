//! Tests of a read, `in` or write that misses on an ordinary object, an array or a function of a page. The heap asks the host about a
//! name only on an object that the host marked (`set_lazy`). These tests keep what a page sees when it changes `Object.prototype`
//! after such misses, in the realm of an iframe and in a worker, and count the asks.

use crate::browser::*;
use crate::browser_loader::*;
use crate::browser_session::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::resources::test_server::{Reply, serve};
use bare_html::tree;
use bare_vex::value::Value;
use std::time::Duration;

const PAGE: &str = "<!doctype html><html><body><div id=d></div><svg id=s></svg></body></html>";

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn browser() -> Browser {
    Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits { max_steps: 400_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    let r = b.run_script(src);
    match r {
        Ok(v) => show(b, v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

fn show(b: &mut Browser, v: Value) -> String {
    b.it.display(v)
}

fn lazy_calls() -> u32 {
    crate::browser::LAZY_CALLS.with(|n| n.get())
}

/// The page misses on many objects first, then changes `Object.prototype`. Each step gives one `label=value` entry.
const LATE: &str = r#"
var out = [], o = {}, a = [1], f = function () {}, z = Object.create(null), d = document.getElementById('d');
function t(label, v) { out.push(label + '=' + v) }
t('miss', [o.foo, 'foo' in o, o.onclick, 'onclick' in o, o[0], 0 in o, a[5], a.zz, f.qq, z.foo, 'foo' in z, d.expando, 'expando' in d].join());
Object.prototype.foo = 'F'; Object.prototype.onclick = 'OC'; Object.prototype[0] = 'Z'; Object.prototype[5] = 'five';
t('set', [o.foo, 'foo' in o, o.onclick, o[0], 0 in o, a[0], a[5], a.foo, f.foo, f.onclick, z.foo, 'foo' in z, d.foo, 'foo' in d].join());
t('dom', [typeof d.onclick, typeof document.body.onclick, typeof window.onclick, typeof document.onclick, o.onclick, typeof document.hidden].join());
delete Object.prototype.foo; delete Object.prototype[5];
t('deleted', [o.foo, 'foo' in o, a[5], 5 in a, d.foo, 'foo' in d].join());
Object.defineProperty(Object.prototype, 'bar', { get: function () { return this === o ? 'self' : typeof this }, configurable: true });
t('getter', [o.bar, a.bar, f.bar, d.bar, 'bar' in z, 'bar' in o].join());
Object.defineProperty(Object.prototype, 'bar', { value: 'plain', configurable: true });
t('redefined', [o.bar, a.bar, d.bar].join());
var q = {}; q.baz; 'baz' in q; q[3]; 3 in q;
Object.setPrototypeOf(q, { baz: 'B', 3: 'three' });
t('proto', [q.baz, 'baz' in q, q[3], 3 in q].join());
Object.setPrototypeOf(q, null);
t('null', [q.baz, 'baz' in q, q[3], 3 in q, q.foo].join());
var hits = [], px = new Proxy({}, { get: function (t, k, r) { hits.push('get:' + String(k)); return typeof k == 'symbol' ? undefined : 'P:' + k }, has: function (t, k) { hits.push('has:' + String(k)); return k === 'yy' } });
var w = {}; w.qq; 'qq' in w; w.onclick;
Object.setPrototypeOf(w, px);
t('proxy', [w.qq, 'yy' in w, 'nn' in w, w.onclick, w[7]].join());
var u = Object.create(px); t('proxy2', [u.rr, 'yy' in u, 'zz' in u].join());
try { Object.defineProperty(Object.prototype, 'onclick', { get: function () { return 'G' }, configurable: true }); t('getonclick', [o.onclick, f.onclick, typeof d.onclick].join()) } catch (e) { t('getonclick', e.name) }
out.join('\n')
"#;

#[test]
fn a_page_that_changes_object_prototype_after_misses_sees_the_change() {
    let r = big(|| js(&mut browser(), LATE));
    assert_eq!(
        r,
        "miss=,false,,false,,false,,,,,false,,false\n\
         set=F,true,OC,Z,true,1,five,F,F,OC,,false,F,true\n\
         dom=object,object,object,object,OC,boolean\n\
         deleted=,false,,false,,false\n\
         getter=self,object,function,object,false,true\n\
         redefined=plain,plain,plain\n\
         proto=B,true,three,true\n\
         null=,false,,false,\n\
         proxy=P:qq,true,false,P:onclick,P:7\n\
         proxy2=P:rr,true,false\n\
         getonclick=G,G,object"
    );
}

/// Engine paths that a page reaches through `Object.prototype` and `Array.prototype`: push, for-in, forEach, destructuring, thenables, JSON.
const PATHS: &str = r#"
var out = [], log = [];
function t(label, v) { out.push(label + '=' + v) }
function keys(o) { var r = []; for (var k in o) r.push(k); return r.join() }
var plain = { a: 1 };
t('forin1', keys(plain)); t('keys1', Object.keys(plain)); t('forin1b', keys(plain));
Object.prototype.inh = 1;
t('forin2', keys(plain)); t('keys2', Object.keys(plain)); t('forin2b', keys({ a: 1 }));
Object.defineProperty(Object.prototype, 'hid', { value: 1, enumerable: false, configurable: true });
t('forin3', keys(plain));
delete Object.prototype.inh;
t('forin4', keys(plain));
var b = [0]; b.push(1);
Object.defineProperty(Object.prototype, '2', { set: function (v) { log.push('set' + v) }, configurable: true });
b.push(9);
t('push', [b.length, b[2], log.join()].join());
delete Object.prototype[2];
var c = [0, 1]; c.push(2); t('push2', [c.length, c[2], c.join()].join());
Object.defineProperty(Array.prototype, '3', { set: function (v) { log.push('aset' + v) }, configurable: true });
c.push(3); t('push3', [c.length, c[3], log.join()].join());
delete Array.prototype[3];
Object.prototype[0] = 'h'; var seen = []; [, 1].forEach(function (v, i) { seen.push(i + ':' + v) }); delete Object.prototype[0];
t('foreach', seen.join());
Object.prototype['return'] = function () { log.push('return'); return {} };
log = []; var [p1] = [1, 2, 3]; t('return', log.join() + p1);
delete Object.prototype['return'];
log = []; var [p2] = [1, 2, 3]; t('noreturn', log.join() + p2);
Object.prototype.toJSON = function () { return 'J' };
t('json', JSON.stringify({ a: 1 }) + JSON.stringify([1]));
delete Object.prototype.toJSON;
t('json2', JSON.stringify({ a: 1 }));
Array.from({ length: 3 }, function (_, i) { return i });
t('from', Array.from({ length: 3 }, function (_, i) { return i * 2 }).join());
Object.prototype[1] = 'p'; t('from2', Array.from({ length: 3 }).join() + '|' + [, , ].concat([,]).length); delete Object.prototype[1];
out.join('\n')
"#;

#[test]
fn the_paths_through_the_prototype_chain_see_a_late_change() {
    let r = big(|| {
        let mut b = browser();
        js(&mut b, PATHS)
    });
    assert_eq!(
        r,
        "forin1=a\nkeys1=a\nforin1b=a\nforin2=a,inh\nkeys2=a\nforin2b=a,inh\nforin3=a,inh\nforin4=a\n\
         push=3,,set9\npush2=3,2,0,1,2\npush3=4,,set9,aset3\nforeach=0:h,1:1\nreturn=return1\nnoreturn=1\n\
         json=\"J\"\"J\"\njson2={\"a\":1}\nfrom=0,2,4\nfrom2=,p,|3"
    );
}

#[test]
fn ten_thousand_missing_names_do_not_ask_the_host() {
    let (plain, dom) = big(|| {
        let mut b = browser();
        js(&mut b, "var o = {}, a = [], z = Object.create(null), f = function () {}, r = 0, i, k; r");
        let before = lazy_calls();
        js(&mut b, "for (i = 0; i < 10000; i++) { k = 'k' + i; if (o[k]) r++; if (k in o) r++; if (z[k]) r++; if (a[i]) r++; if (f[k]) r++; o[k] = i; z[k] = i; a[i] = i } r");
        js(&mut b, "for (i = 0; i < 3000; i++) { var [x, y] = a; Array.from({ length: 3 }, function (_, i) { return i }); a.push(i); JSON.stringify({ a: 1 }); ({}).toString() } r");
        let plain = lazy_calls() - before;
        let before = lazy_calls();
        js(&mut b, "var d = document.getElementById('d'); for (i = 0; i < 200; i++) { if (d['x' + i]) r++ } r");
        (plain, lazy_calls() - before)
    });
    assert_eq!(plain, 0, "ordinary objects asked the host");
    // An element misses through the prototypes that the host marked: a fixed number of asks for each name.
    assert!(dom <= 3 * 200, "{dom}");
}

/// The expression that each realm runs.
const PROBE: &str = "(function () { var d = document.createElement('div'), r = [], s = ({})[Symbol.toPrimitive];
  r.push(typeof WebSocket, typeof IDBKeyRange, typeof CompressionStream, typeof DataTransfer, typeof Path2D, typeof FileReaderSync);
  r.push(typeof window.onclick, 'onbeforeunload' in window, typeof d.onclick, 'onhashchange' in d, typeof document.onvisibilitychange, typeof document.body.onload);
  r.push(typeof ({}).onclick, typeof ({}).WebSocket, ({}).hidden, 'hidden' in {});
  r.push(Object.prototype.toString.call(document.createTextNode('')), Object.prototype.toString.call(window), Object.prototype.toString.call(document));
  r.push(typeof d.style.marginTop, 'marginTop' in d.style, typeof getComputedStyle(d).color, Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'onclick') ? 'd' : 'n');
  r.push(typeof document.hidden, typeof document.body, Object.prototype.toString.call(Element.prototype));
  return r.join() })()";

const WORKER_PROBE: &str = "[typeof WebSocket, typeof IDBKeyRange, typeof CompressionStream, typeof FileReaderSync, typeof DataTransfer, typeof self.onmessage, 'onmessage' in self,
  typeof ({}).onmessage, typeof ({}).WebSocket, Object.prototype.toString.call(self), typeof self.onerror, 'onclick' in self, typeof Object.getOwnPropertyDescriptor(self, 'onmessage')].join()";

#[test]
fn an_iframe_and_a_worker_find_their_names() {
    let (top, frame, worker) = big(|| {
        let srv = serve(move |path| match path {
            "/" => Reply::new(200, Some("text/html; charset=utf-8"), format!("<!doctype html><body><script>
                var probe = {PROBE:?};
                function say(t) {{ localStorage.setItem('log', (localStorage.getItem('log') || '') + t + '\\n') }}
                say('top:' + eval(probe));
                var f = document.createElement('iframe');
                f.srcdoc = '<script>parent.postMessage(\"frame:\" + eval(' + JSON.stringify(probe) + '), \"*\")<\\/script>';
                addEventListener('message', function (e) {{ say(e.data) }});
                document.body.appendChild(f);
                new Worker('/w.js').onmessage = function (e) {{ say('worker:' + e.data) }};
                </script>")),
            "/w.js" => Reply::new(200, Some("text/javascript"), format!("var x = {{}}; x.onmessage; x.WebSocket; 'WebSocket' in x; postMessage({WORKER_PROBE})")),
            _ => Reply::new(404, Some("text/plain"), "no".to_string()),
        });
        let mut c = SessionConfig::new(&srv.url("/"));
        c.virtual_clock = true;
        c.eval = EvalLimits { max_steps: 50_000_000, ..Default::default() };
        c.page.quiet = Duration::from_millis(200);
        let mut s = Session::new(c);
        s.run();
        let log = s.storage().get_item(false, &srv.url(""), "log").unwrap_or_default();
        let pick = |p: &str| log.lines().find_map(|l| l.strip_prefix(p).map(str::to_string)).unwrap_or_else(|| format!("missing {p} in {log:?}"));
        (pick("top:"), pick("frame:"), pick("worker:"))
    });
    assert_eq!(top, frame, "the realm of an iframe finds other names than the top window");
    assert_eq!(top, EXPECTED_TOP);
    assert_eq!(worker, EXPECTED_WORKER);
}

const EXPECTED_TOP: &str = "function,function,function,function,function,undefined,object,true,object,false,object,object,undefined,undefined,,false,[object Text],[object Window],[object Document],string,true,string,d,boolean,object,[object Element]";
const EXPECTED_WORKER: &str = "function,function,function,function,function,object,true,undefined,undefined,[object DedicatedWorkerGlobalScope],object,true,object";
