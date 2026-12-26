//! The methods of `MutationObserver`, `IntersectionObserver`, `ResizeObserver` and `FileReader` are enumerable, as a WebIDL operation is in Chrome
//! (measured 2026-12-26 with `for...in` over an instance). zone.js finds the methods to forward with `for (prop in instance)`: with none
//! found, the wrapper class has no `observe` and an Angular app stops with "observe is not a function" (qilin.keka.com).

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn page() -> Browser {
    let mut b = Browser::new(tree::parse("<!doctype html><body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(e) => format!("{e:?}"),
    }
}

/// The function-valued keys of `for...in` over `new <class>(<args>)`, sorted.
fn methods(b: &mut Browser, new: &str) -> String {
    js(b, &format!("var o = {new}, k = []; for (var p in o) if (typeof o[p] === 'function') k.push(p); k.sort().join()"))
}

#[test]
fn for_in_lists_the_methods_of_each_class() {
    let mut b = page();
    assert_eq!(methods(&mut b, "new MutationObserver(function () {})"), "disconnect,observe,takeRecords");
    assert_eq!(methods(&mut b, "new IntersectionObserver(function () {})"), "disconnect,observe,takeRecords,unobserve");
    assert_eq!(methods(&mut b, "new ResizeObserver(function () {})"), "disconnect,observe,unobserve");
    let all = methods(&mut b, "new FileReader()");
    for m in ["abort", "readAsArrayBuffer", "readAsBinaryString", "readAsDataURL", "readAsText"] {
        assert!(all.split(',').any(|k| k == m), "{m} in {all}");
    }
}

/// A small copy of the `patchClass` of zone.js: the wrapper gets a forwarding function for each function that `for...in` of an instance finds.
const PATCH: &str = "
function patchClass(name) {
  var Orig = window[name], instance = new Orig(function () {});
  function Wrapper() { this.__orig = new (Function.prototype.bind.apply(Orig, [null].concat([].slice.call(arguments))))(); }
  for (var prop in instance) {
    if (typeof instance[prop] === 'function') {
      (function (prop) { Wrapper.prototype[prop] = function () { return this.__orig[prop].apply(this.__orig, arguments); }; })(prop);
    }
  }
  window[name] = Wrapper;
}
patchClass('MutationObserver');
";

#[test]
fn a_zone_style_wrapper_of_mutation_observer_observes_and_calls_back() {
    let mut b = page();
    js(&mut b, PATCH);
    assert_eq!(js(&mut b, "typeof MutationObserver.prototype.observe"), "function");
    js(&mut b, "var t = document.createTextNode('a'); document.body.appendChild(t); var seen = []; var m = new MutationObserver(function (r) { seen.push(r[0].type + ':' + t.data) }); m.observe(t, { characterData: true }); t.data = 'b'");
    b.drain().unwrap();
    assert_eq!(js(&mut b, "seen.join()"), "characterData:b");
}
