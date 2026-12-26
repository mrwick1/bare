//! The `TextMetrics` interface (`browser_canvas.rs`): the global exists, it is not constructible, and `measureText` returns an instance.
//! pspdfkit (bundled by qilin.keka.com) references the `TextMetrics` global and threw `ReferenceError: TextMetrics is not defined`,
//! which left the page blank.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::eng_new::NewFault as Error;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

fn browser() -> Browser {
    Browser::new(tree::parse("<body><canvas id=c></canvas></body>"), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

#[test]
fn the_global_exists_and_is_not_constructible() {
    let mut b = browser();
    assert_eq!(js(&mut b, "typeof TextMetrics"), "function");
    assert_eq!(js(&mut b, "TextMetrics.name"), "TextMetrics");
    assert_eq!(js(&mut b, "typeof TextMetrics.prototype"), "object");
    assert_eq!(js(&mut b, "new TextMetrics()"), "throw:TypeError:Illegal constructor");
}

#[test]
fn measure_text_returns_a_text_metrics_instance() {
    let mut b = browser();
    js(&mut b, "var x=document.createElement('canvas').getContext('2d'); var m=x.measureText('hello')");
    assert_eq!(js(&mut b, "m instanceof TextMetrics"), "true");
    assert_eq!(js(&mut b, "Object.getPrototypeOf(m) === TextMetrics.prototype"), "true");
    assert_eq!(js(&mut b, "typeof m.width"), "number");
    assert_eq!(js(&mut b, "Object.prototype.toString.call(m)"), "[object TextMetrics]");
}
