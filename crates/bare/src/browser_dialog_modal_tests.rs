//! `showModal()`: the dialog matches `:modal`, is centered in the window and is above the rest of the page.
use crate::browser::*;
use crate::eng_new::NewFault as Error;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn browser(html: &str) -> Browser {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 2_000_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}", b.it.get_str(v, "name")),
        Err(e) => format!("other:{e:?}"),
    }
}

const PAGE: &str = "<!doctype html><style>body { margin: 0 } #d { width: 200px; height: 100px; padding: 0; border: 0 } #n { position: fixed; inset: 0; z-index: 999 }</style>\
<div style='height: 3000px'></div><div id=n></div><div style='position: fixed; inset: 0; z-index: 1'><dialog id=d>hi</dialog></div>";
const AT: &str = "var d = document.getElementById('d'), at = () => { var r = d.getBoundingClientRect(); return [r.x * 2 + r.width === document.documentElement.clientWidth, r.y * 2 + r.height === innerHeight, document.elementFromPoint(innerWidth / 2, innerHeight / 2).id].join() };";

#[test]
fn a_modal_dialog_is_centered_on_top() {
    big(|| {
        let mut b = browser(PAGE);
        assert_eq!(js(&mut b, &format!("{AT} d.showModal(); d.matches(':modal') + ',' + at()")), "true,true,true,d");
        assert_eq!(js(&mut b, "d.close(); d.matches(':modal') + getComputedStyle(d).display"), "falsenone");
    });
}

#[test]
fn a_dialog_that_is_not_modal_keeps_its_place() {
    big(|| {
        let mut b = browser(PAGE);
        assert_eq!(js(&mut b, &format!("{AT} d.show(); d.matches(':modal') + ',' + getComputedStyle(d).position + ',' + at()")), "false,absolute,true,false,n");
        assert_eq!(js(&mut b, "d.close(); d.showModal(); d.removeAttribute('open'); var r = d.matches(':modal'); d.show(); r + ',' + d.matches(':modal')"), "false,false");
    });
}
