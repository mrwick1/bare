//! Tests of the `CDATASection` and `ProcessingInstruction` interface objects (DOM Standard). Shady DOM polyfills read
//! `window[name].prototype` for Text, Comment, CDATASection and ProcessingInstruction, and throw when one is missing.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::eng_new::NewFault as Error;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn js(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<!doctype html><p>x</p>"), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(Error::Throw(v)) => format!("throw-value:{}", b.it.display(v)),
        Err(e) => format!("other:{e:?}"),
    }
}

#[test]
fn shady_dom_reads_the_prototypes_of_all_character_data_nodes() {
    big(|| {
        let src = "var r = [];\
            ['Text','Comment','CDATASection','ProcessingInstruction'].forEach(function (a) { r.push(typeof Object.create(window[a].prototype)); });\
            r.join()";
        assert_eq!(js(src), "object,object,object,object");
    });
}

#[test]
fn the_interfaces_sit_in_the_dom_chain() {
    big(|| {
        let src = "[Object.getPrototypeOf(CDATASection.prototype) === Text.prototype,\
            Object.getPrototypeOf(ProcessingInstruction.prototype) === CharacterData.prototype,\
            CDATASection.prototype.constructor === CDATASection, CDATASection.name, ProcessingInstruction.name,\
            (function () { try { new ProcessingInstruction(); return 'made'; } catch (e) { return e.name; } })()].join()";
        assert_eq!(js(src), "true,true,true,CDATASection,ProcessingInstruction,TypeError");
    });
}
