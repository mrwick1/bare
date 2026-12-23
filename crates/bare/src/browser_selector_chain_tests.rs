//! A selector with more than five descendant combinators runs (Teams calls one in a meeting). The matcher runs each ancestor search once,
//! so a deep tree stays inside the step budget.

use crate::eng_new::Peek;
use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

#[test]
fn a_long_descendant_chain_runs_in_a_deep_tree() {
    big(|| {
        let html = format!("<body>{}<span id=t></span>{}</body>", "<div>".repeat(200), "</div>".repeat(200));
        let mut b = Browser::new(tree::parse(&html), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
        assert_eq!(js(&mut b, "document.querySelector('div div div div div div div div span').id"), "t");
        assert_eq!(js(&mut b, "[document.querySelectorAll('p div div div div div div div div').length, document.querySelectorAll('body div div div div div div div div').length].join()"), "0,193");
        assert_eq!(js(&mut b, "document.getElementById('t').matches('body > div div div div div div div span')"), "true");
    });
}
