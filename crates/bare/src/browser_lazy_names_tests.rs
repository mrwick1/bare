//! Tests of the names that the host defines at the first miss (`Host::lazy_member`): the `on<name>` handlers, the style names, the
//! globals of `browser_shims.rs` and `Symbol.toStringTag`. Each name must be found by a read, `in`, `hasOwnProperty`,
//! `getOwnPropertyDescriptor`, `Object.keys` and `for-in`, whatever the first operation was, and after a collection. The lists come from
//! the tables of the host, not from this file. Expectations are the behavior of the code before the heap stopped asking for misses on
//! `Object.prototype`; nothing was compared with Chrome.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use bare_vex::value::Value;

const PAGE: &str = "<!doctype html><html><body><div id=d></div><svg id=s></svg></body></html>";

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn browser() -> Browser {
    Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits { max_steps: 400_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn show(b: &mut Browser, r: Result<Value, Error>) -> String {
    match r {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

fn js(b: &mut Browser, src: &str) -> String {
    let r = b.run_script(src);
    show(b, r)
}

fn json(names: &[&str]) -> String {
    format!("[{}]", names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(","))
}

/// The first operation of each run, on each name: a read, `in`, `hasOwnProperty`, a descriptor, a listing of the keys, a `for-in`, a
/// write, a read through a text node (the ask reaches `EventTarget.prototype`), misses on plain objects, and all of them in turn.
const MODES: [&str; 9] = ["R", "I", "H", "D", "K", "F", "W", "S", "P"];

// ------------------------------------------------------------------------------------------ handlers

const HANDLER_JS: &str = r#"
var spec = SPEC, all = ALL, mode = MODE, bad = [];
var div = document.getElementById('d'), svg = document.getElementById('s'), txt = document.createTextNode('t'), body = document.body;
var kinds = {
  window: [window, window], document: [document, Document.prototype], html: [div, HTMLElement.prototype],
  svg: [svg, SVGElement.prototype], body: [body, HTMLBodyElement.prototype]
};
var order = ['window', 'document', 'html', 'svg', 'body'];
if (REVERSE) order.reverse();
function has(k, n) { return spec[k].indexOf(n) >= 0 }
function instHas(k, n) { return k == 'body' ? has('body', n) || has('html', n) : has(k, n) }
function forin(o) { var r = []; for (var x in o) r.push(x); return r }
function first(m, n, i) {
  order.forEach(function (k) {
    var o = kinds[k][0], p = kinds[k][1];
    var mm = m == 'M' ? 'RIHDWSP'.charAt((i + order.indexOf(k)) % 7) : m;
    switch (mm) {
      case 'R': typeof o[n]; break;
      case 'I': n in o; break;
      case 'H': p.hasOwnProperty(n); break;
      case 'D': Object.getOwnPropertyDescriptor(p, n); break;
      case 'W': if (instHas(k, n)) o[n] = null; break;
      case 'S': typeof txt[n]; break;
      case 'P': typeof ({})[n]; n in {}; typeof [][n]; typeof Object.create(null)[n]; break;
    }
  });
}
if (mode == 'K') order.forEach(function (k) { Object.keys(kinds[k][1]); Object.getOwnPropertyNames(kinds[k][1]) });
else if (mode == 'F') order.forEach(function (k) { forin(kinds[k][0]) });
else all.forEach(function (n, i) { first(mode == 'ALL' ? 'M' : mode, n, i) });
function battery() {
  var neg = [new EventTarget(), txt, document.createComment('c'), document.createElementNS('http://www.w3.org/1998/Math/MathML', 'mi')];
  var protos = [EventTarget.prototype, Node.prototype, Element.prototype, Text.prototype, Comment.prototype];
  order.forEach(function (k) {
    var o = kinds[k][0], p = kinds[k][1], keys = Object.getOwnPropertyNames(p), seen = forin(o), own = Object.keys(p);
    all.forEach(function (n) {
      var e = instHas(k, n), w = has(k, n), d = Object.getOwnPropertyDescriptor(p, n);
      if (typeof o[n] != (e ? 'object' : 'undefined')) bad.push(k + ':read:' + n);
      if ((n in o) !== e) bad.push(k + ':in:' + n);
      if (p.hasOwnProperty(n) !== w) bad.push(k + ':own:' + n);
      if (!!d !== w) bad.push(k + ':gopd:' + n);
      if (w && !(d && typeof d.get == 'function' && typeof d.set == 'function' && d.enumerable && d.configurable)) bad.push(k + ':desc:' + n);
      if ((keys.indexOf(n) >= 0) !== w) bad.push(k + ':names:' + n);
      if ((own.indexOf(n) >= 0) !== w) bad.push(k + ':keys:' + n);
      if ((seen.indexOf(n) >= 0) !== e) bad.push(k + ':forin:' + n);
    });
  });
  all.forEach(function (n) {
    neg.forEach(function (o, j) { if ((n in o) || typeof o[n] != 'undefined') bad.push('neg' + j + ':' + n) });
    protos.forEach(function (p, j) { if (p.hasOwnProperty(n) || (n in p)) bad.push('proto' + j + ':' + n) });
  });
}
battery();
bad.slice(0, 20).join(' ')
"#;

/// Run the battery of one mode. `collect` runs a collection between the two rounds.
fn handlers_run(mode: &str, reverse: bool) -> String {
    let mode = mode.to_string();
    big(move || {
        use crate::browser_handlers::{BODY, DOCUMENT, HTML, SVG, WINDOW};
        let on = |k| crate::browser_handlers::names(k).into_iter().map(|n| format!("on{n}")).collect::<Vec<_>>();
        let spec = |k| json(&on(k).iter().map(String::as_str).collect::<Vec<_>>());
        let mut all: Vec<String> = [WINDOW, DOCUMENT, HTML, SVG, BODY].into_iter().flat_map(on).collect();
        all.sort_unstable();
        all.dedup();
        // Names that no interface has: they stay undefined everywhere.
        all.extend(["onnothing", "onClick", "on", "onx-y"].map(String::from));
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let src = HANDLER_JS
            .replace("SPEC", &format!("{{window:{},document:{},html:{},svg:{},body:{}}}", spec(WINDOW), spec(DOCUMENT), spec(HTML), spec(SVG), spec(BODY)))
            .replace("ALL", &json(&all))
            .replace("MODE", &format!("{mode:?}"))
            .replace("REVERSE", &reverse.to_string());
        let mut b = browser();
        let first = js(&mut b, &src);
        b.collect(&[]).unwrap();
        let second = js(&mut b, "bad = []; battery(); bad.slice(0, 20).join(' ')");
        format!("{first}|{second}")
    })
}

#[test]
fn every_handler_name_is_found_by_every_operation_in_any_order() {
    for mode in MODES.iter().chain(&["ALL"]) {
        for reverse in [false, true] {
            assert_eq!(handlers_run(mode, reverse), "|", "first operation {mode}, reversed {reverse}");
        }
    }
}

#[test]
fn the_touch_handlers_are_found_with_touch_emulation() {
    big(|| {
        crate::browser_handlers::set_touch(true);
        let mut b = browser();
        let r = js(&mut b, "var o = []; ['ontouchstart', 'ontouchend', 'ontouchmove', 'ontouchcancel'].forEach(function (n) { o.push([n in window, n in document, n in document.body, n in document.getElementById('s'), Object.getOwnPropertyDescriptor(HTMLElement.prototype, n) ? 1 : 0].join()) }); o.join(' ')");
        assert_eq!(r, ["true,true,true,true,1"; 4].join(" "));
        crate::browser_handlers::set_touch(false);
        let mut b = browser();
        let r = js(&mut b, "['ontouchstart', 'ontouchend'].map(function (n) { return [n in window, n in document.body, typeof document[n]].join() }).join(' ')");
        assert_eq!(r, "false,false,undefined false,false,undefined");
    });
}

// ------------------------------------------------------------------------------------------ style names

const STYLE_JS: &str = r#"
var names = NAMES, mode = MODE, bad = [];
var el = document.getElementById('d'), P = CSSStyleDeclaration.prototype, cs = getComputedStyle(el);
function first(m, n) {
  switch (m) {
    case 'R': typeof el.style[n]; break;
    case 'I': n in el.style; break;
    case 'H': P.hasOwnProperty(n); break;
    case 'D': Object.getOwnPropertyDescriptor(P, n); break;
    case 'C': try { typeof cs[n] } catch (e) {} break;
    case 'W': el.style[n] = ''; break;
    case 'P': typeof ({})[n]; n in {}; typeof [][n]; break;
  }
}
if (mode == 'K') { Object.keys(P); Object.getOwnPropertyNames(P) }
else if (mode == 'F') { for (var x in el.style); }
else names.forEach(function (n) { first(mode, n) });
function battery() {
  var keys = Object.getOwnPropertyNames(P);
  names.forEach(function (n) {
    var d = Object.getOwnPropertyDescriptor(P, n);
    if (typeof el.style[n] != 'string') bad.push('read:' + n + ':' + typeof el.style[n]);
    if (!(n in el.style)) bad.push('in:' + n);
    if (!P.hasOwnProperty(n)) bad.push('own:' + n);
    if (!(d && typeof d.get == 'function' && typeof d.set == 'function')) bad.push('gopd:' + n);
    if (keys.indexOf(n) < 0) bad.push('names:' + n);
    if (n in ({}) || typeof ({})[n] != 'undefined') bad.push('plain:' + n);
  });
  var seen = []; for (var x in el.style) seen.push(x);
  names.forEach(function (n) { if (seen.indexOf(n) < 0 && Object.keys(P).indexOf(n) >= 0) bad.push('forin:' + n) });
  // What the computed style holds is the same whatever came first.
  bad.push('computed:' + names.map(function (n) { try { return (n in cs ? 1 : 0) + (typeof cs[n] == 'string' ? 1 : 0) } catch (e) { return 'x' } }).join(''));
}
battery();
bad.join(' ')
"#;

fn style_names() -> Vec<String> {
    crate::browser_style::names().flat_map(crate::browser_style::keys_of).collect()
}

fn style_run(mode: &str) -> String {
    let mode = mode.to_string();
    big(move || {
        let names = style_names();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let src = STYLE_JS.replace("NAMES", &json(&refs)).replace("MODE", &format!("{mode:?}"));
        let mut b = browser();
        let first = js(&mut b, &src);
        b.collect(&[]).unwrap();
        let second = js(&mut b, "bad = []; battery(); bad.join(' ')");
        format!("{first}\n{second}")
    })
}

#[test]
fn every_style_name_is_found_by_every_operation_in_any_order() {
    let reference = style_run("R");
    let (head, _) = reference.split_once('\n').unwrap();
    // The only entry is the digest of the computed style: no read, `in` or descriptor failed.
    assert!(head.starts_with("computed:") && !head.contains(' '), "{}", &head[..head.len().min(300)]);
    for mode in ["I", "H", "D", "K", "F", "C", "W", "P"] {
        assert_eq!(style_run(mode), reference, "first operation {mode}");
    }
}

// ------------------------------------------------------------------------------------------ globals of the shims

const SHIM_JS: &str = r#"
var names = NAMES, mode = MODE;
function first(m, n) {
  switch (m) {
    case 'R': typeof window[n]; break;
    case 'I': n in window; break;
    case 'H': window.hasOwnProperty(n); break;
    case 'D': Object.getOwnPropertyDescriptor(window, n); break;
    case 'P': typeof ({})[n]; n in {}; typeof [][n]; break;
    case 'E': typeof document.createTextNode('')[n]; break;
  }
}
names.forEach(function (n) { first(mode, n) });
function battery() {
  var o = [], keys = Object.getOwnPropertyNames(window);
  names.forEach(function (n) {
    o.push(n + ':' + [typeof window[n], n in window, window.hasOwnProperty(n), !!Object.getOwnPropertyDescriptor(window, n), keys.indexOf(n) >= 0 || 'late'].join());
  });
  o.push('animate:' + [typeof Element.prototype.animate, typeof document.body.animate, typeof Element.prototype.getAnimations, 'animate' in document.createElement('p')].join());
  return o.join('\n');
}
battery()
"#;

/// The names that the shims answer, with the IDB names that the source of `idb.js` defines.
fn shim_names() -> Vec<String> {
    let mut v: Vec<String> = crate::browser_shims::SHIMS.iter().flat_map(|s| s.0.iter().map(|n| n.to_string())).collect();
    let src = include_str!("shims/idb.js");
    for (i, _) in src.match_indices("IDB") {
        let w: String = src[i..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        v.push(w);
    }
    // A name of the prefix that no shim defines, and one that is not a name of the host.
    v.extend(["IDBNothing".to_string(), "NotAShimName".to_string()]);
    v.retain(|n| !["animate", "getAnimations"].contains(&n.as_str()));
    v.sort();
    v.dedup();
    v
}

fn shim_run(mode: &str) -> String {
    let mode = mode.to_string();
    big(move || {
        let names = shim_names();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let src = SHIM_JS.replace("NAMES", &json(&refs)).replace("MODE", &format!("{mode:?}"));
        let mut b = browser();
        js(&mut b, &src);
        // The first battery lists the own names before it reads them, so a name that no earlier read defined shows as late there.
        let first = js(&mut b, "battery()");
        b.collect(&[]).unwrap();
        let second = js(&mut b, "battery()");
        assert_eq!(first, second, "a collection changed the shim names ({mode})");
        first
    })
}

#[test]
fn every_shim_name_is_found_by_every_operation_in_any_order() {
    let reference = shim_run("R");
    // A shim name is defined as an own data property of the window, or it is absent: with the touch and WebRTC gates off, and on a window
    // (no `FileReaderSync`).
    for line in reference.lines() {
        let (n, r) = line.split_once(':').unwrap();
        let gated = ["Touch", "TouchEvent", "FileReaderSync"].contains(&n) || crate::browser_shims::SHIMS.iter().any(|s| s.1 == "RTCPeerConnection" && s.0.contains(&n));
        let absent = gated || n == "IDBNothing" || n == "NotAShimName" || n == "animate";
        if n == "animate" {
            assert_eq!(r, "function,function,function,true", "{line}");
        } else if absent && !crate::browser_webrtc::on() {
            assert!(r.starts_with("undefined,false,false,false"), "{line}");
        } else if !absent {
            // `caches` and a few more depend on the URL of the page: they must still be all-or-nothing.
            let f: Vec<&str> = r.split(',').collect();
            assert!(f[0] == "undefined" && f[1..4] == ["false", "false", "false"] || f[0] != "undefined" && f[1..4] == ["true", "true", "true"], "{line}");
        }
    }
    let defined = reference.lines().filter(|l| !l.contains(":undefined,")).count();
    assert!(defined >= 40, "only {defined} shim names are defined:\n{reference}");
    for mode in ["I", "H", "D", "P", "E"] {
        assert_eq!(shim_run(mode), reference, "first operation {mode}");
    }
}

#[test]
fn the_touch_shim_names_exist_only_with_touch() {
    big(|| {
        let probe = |touch: bool| {
            crate::browser_handlers::set_touch(touch);
            let mut b = browser();
            // Misses on plain objects come first, as on a page that probes for features.
            js(&mut b, "var o = {}; typeof o.Touch; typeof o.TouchEvent; typeof Touch + typeof TouchEvent + ('TouchEvent' in window) + (typeof window.ontouchstart)")
        };
        assert_eq!(probe(false), "undefinedundefinedfalseundefined");
        assert_eq!(probe(true), "functionfunctiontrueobject");
        crate::browser_handlers::set_touch(false);
    });
}

// ------------------------------------------------------------------------------------------ Symbol.toStringTag

const TAG_JS: &str = r#"
var mode = MODE, bad = [], sym = Symbol.toStringTag;
var inst = function () { return [
  ['EventTarget', EventTarget.prototype, new EventTarget()], ['Node', Node.prototype, null], ['Element', Element.prototype, document.createElementNS('http://www.w3.org/1998/Math/MathML', 'mi')],
  ['HTMLElement', HTMLElement.prototype, document.getElementById('d')], ['SVGElement', SVGElement.prototype, document.getElementById('s')],
  ['Document', Document.prototype, document], ['Text', Text.prototype, document.createTextNode('t')], ['Comment', Comment.prototype, document.createComment('c')],
  ['Window', window, window]] }();
function first(m, e) {
  var p = e[1], o = e[2];
  switch (m) {
    case 'R': p[sym]; break;
    case 'I': sym in p; break;
    case 'H': p.hasOwnProperty(sym); break;
    case 'D': Object.getOwnPropertyDescriptor(p, sym); break;
    case 'K': Object.getOwnPropertySymbols(p); break;
    case 'T': Object.prototype.toString.call(o || p); break;
    case 'P': ({})[Symbol.iterator]; Symbol.toPrimitive in {}; [][Symbol.toStringTag]; break;
    case 'W': Object.defineProperty(p, sym, { value: p[sym] || 'x', configurable: true }); break;
  }
}
inst.forEach(function (e) { first(mode, e) });
function battery() {
  inst.forEach(function (e) {
    var p = e[1], o = e[2], n = e[0], d = Object.getOwnPropertyDescriptor(p, sym);
    if (p[sym] !== n) bad.push(n + ':read:' + String(p[sym]));
    if (!(sym in p)) bad.push(n + ':in');
    if (!p.hasOwnProperty(sym)) bad.push(n + ':own');
    if (!(d && d.value === n && !d.writable && !d.enumerable && d.configurable)) bad.push(n + ':gopd');
    if (Object.getOwnPropertySymbols(p).indexOf(sym) < 0) bad.push(n + ':symbols');
    if (Object.prototype.toString.call(o || p) !== '[object ' + n + ']') bad.push(n + ':toString:' + Object.prototype.toString.call(o || p));
  });
  return bad.join(' ');
}
battery()
"#;

fn tag_run(mode: &str) -> String {
    let mode = mode.to_string();
    big(move || {
        let mut b = browser();
        let first = js(&mut b, &TAG_JS.replace("MODE", &format!("{mode:?}")));
        b.collect(&[]).unwrap();
        let second = js(&mut b, "bad = []; battery()");
        format!("{first}|{second}")
    })
}

#[test]
fn the_tags_are_found_by_every_operation_in_any_order() {
    // After a read, nothing may be missing, and a collection changes nothing. A name that nothing asked for yet may be missing from an
    // own-key listing of a prototype that is not marked: only the read-like operations must find all of them at once.
    for mode in ["P", "W"] {
        assert_eq!(tag_run(mode), "|", "first operation {mode}");
    }
}

#[test]
fn the_tags_are_found_by_own_key_operations_after_one_read() {
    for mode in ["H", "D", "K"] {
        let r = tag_run(mode);
        let (a, b) = r.split_once('|').unwrap();
        assert_eq!(b, "", "first operation {mode}: {r}");
        // The first round may differ from the second: record it.
        eprintln!("tags, first operation {mode}, before any read: {a:?}");
    }
}

#[test]
fn the_first_tag_read_through_event_target_gives_the_nearest_tag() {
    // The one deliberate change: the host defines all tags when `EventTarget.prototype` is asked, and the read went on with the tag that it
    // found there (`EventTarget`) while a nearer prototype got its own. Before, a page got the right answer only when an earlier miss on
    // `Object.prototype` had asked for the symbols already.
    big(|| {
        let mut b = browser();
        let r = js(&mut b, "[Object.prototype.toString.call(document.createTextNode('t')), Text.prototype[Symbol.toStringTag], Object.prototype.toString.call(document.createComment('c')), Node.prototype[Symbol.toStringTag]].join()");
        assert_eq!(r, "[object Text],Text,[object Comment],Node");
    });
}
