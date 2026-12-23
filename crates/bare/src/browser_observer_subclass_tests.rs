//! Subclassing the observer constructors: `class extends IntersectionObserver`, `MutationObserver`, `ResizeObserver` and
//! `PerformanceObserver`, and `Reflect.construct` with another `new.target`, as in Chrome. A page wraps them to count its live
//! observers (OFS-133). Each test runs on a big stack.

use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn at() -> Browser {
    let page = "<!doctype html><html><head></head><body><div id=t></div></body></html>";
    let mut b = Browser::new(tree::parse(page), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.set_document_url("https://staging.example.test/a").expect("url");
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

/// The wrapper of the report: a subclass that counts in its constructor and in `disconnect`, under the global name.
const WRAP: &str = "var live = 0; function wrap(e) { var t = window[e]; var n = class extends t { constructor(...a) { super(...a); live++; } disconnect() { live--; super.disconnect(); } }; Object.defineProperty(n, 'name', {value: e}); window[e] = n; }";

#[test]
fn a_subclass_of_each_observer_constructs_and_keeps_its_methods() {
    big(|| {
        let mut b = at();
        for name in ["IntersectionObserver", "MutationObserver", "ResizeObserver", "PerformanceObserver"] {
            let src = format!("(function () {{ class X extends {name} {{ tag() {{ return 'x'; }} }}; var o = new X(function () {{}}); return [o instanceof X, o instanceof {name}, Object.getPrototypeOf(o) === X.prototype, o.tag(), typeof o.disconnect].join(); }})()");
            assert_eq!(js(&mut b, &src), "true,true,true,x,function", "{name}");
        }
    });
}

#[test]
fn the_counting_wrapper_works_and_delivers_records() {
    big(|| {
        let mut b = at();
        js(&mut b, WRAP);
        js(&mut b, "['IntersectionObserver', 'MutationObserver', 'ResizeObserver', 'PerformanceObserver'].forEach(wrap)");
        assert_eq!(js(&mut b, "var t = document.getElementById('t'); var io = new IntersectionObserver(function () {}); io.observe(t); var ro = new ResizeObserver(function () {}); ro.observe(t); var seen = []; var mo = new MutationObserver(function (r, o) { seen.push(r.length, o === mo); }); mo.observe(t, {childList: true}); var po = new PerformanceObserver(function () {}); live + ',' + IntersectionObserver.name"), "4,IntersectionObserver");
        js(&mut b, "t.appendChild(document.createElement('p'));");
        b.drain().expect("drain");
        assert_eq!(js(&mut b, "seen.join()"), "1,true");
        assert_eq!(js(&mut b, "io.disconnect(); mo.disconnect(); ro.disconnect(); po.disconnect(); live"), "0");
    });
}

#[test]
fn reflect_construct_takes_the_prototype_of_new_target() {
    big(|| {
        let mut b = at();
        for name in ["IntersectionObserver", "MutationObserver", "ResizeObserver"] {
            let src = format!("function G() {{}} G.prototype = Object.create({name}.prototype); var r = Reflect.construct({name}, [function () {{}}], G); [Object.getPrototypeOf(r) === G.prototype, {name}.prototype.disconnect.call(r) === undefined].join()");
            assert_eq!(js(&mut b, &src), "true,true", "{name}");
            // a non-object `prototype` gives the default of the realm, and an unbranded object stays refused
            let src = format!("function H() {{}} H.prototype = 1; var r = Reflect.construct({name}, [function () {{}}], H); Object.getPrototypeOf(r) === Object.prototype || Object.getPrototypeOf(r) === {name}.prototype");
            assert_eq!(js(&mut b, &src), "true", "{name}");
            let src = format!("try {{ {name}.prototype.disconnect.call(Object.create({name}.prototype)) }} catch (e) {{ e.name }}");
            assert_eq!(js(&mut b, &src), "TypeError", "{name}");
            // still not callable without new, and the argument checks still run
            assert_eq!(js(&mut b, &format!("try {{ {name}(function () {{}}) }} catch (e) {{ e.name }}")), "TypeError", "{name}");
            assert_eq!(js(&mut b, &format!("try {{ class Y extends {name} {{}}; new Y(1) }} catch (e) {{ e.name }}")), "TypeError", "{name}");
        }
    });
}
