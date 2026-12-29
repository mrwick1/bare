//! `@layer` in the CSSOM: `CSSLayerBlockRule` and `CSSLayerStatementRule`.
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

#[test]
fn layer_rules_have_their_interfaces() {
    big(|| {
        let mut b = browser("<!doctype html><style id=s>@layer base, theme.dark; @layer base { a { color: red } b { color: blue } } @layer { i { color: red } }</style>");
        assert_eq!(js(&mut b, "typeof CSSLayerBlockRule + typeof CSSLayerStatementRule"), "functionfunction");
        assert_eq!(js(&mut b, "var r = document.getElementById('s').sheet.cssRules; [...r].map(x => x.constructor.name + x.type).join()"), "CSSLayerStatementRule0,CSSLayerBlockRule0,CSSLayerBlockRule0");
        assert_eq!(js(&mut b, "[r[0].nameList.join('|'), r[0].nameList.length, r[1].name, r[2].name === '', r[1] instanceof CSSGroupingRule, r[0] instanceof CSSGroupingRule].join()"), "base|theme.dark,2,base,true,true,false");
        assert_eq!(js(&mut b, "[r[1].cssRules.length, r[1].cssRules[1].selectorText, r[1].cssRules[0].parentRule === r[1]].join()"), "2,b,true");
    });
}

#[test]
fn an_edit_in_a_layer_reaches_the_cascade() {
    big(|| {
        let mut b = browser("<!doctype html><style id=s>@layer { a { color: red } }</style><a id=a>x</a>");
        assert_eq!(js(&mut b, "var l = document.getElementById('s').sheet.cssRules[0]; l.insertRule('a { color: rgb(0, 128, 0) }', 1); getComputedStyle(document.getElementById('a')).color"), "rgb(0, 128, 0)");
        assert_eq!(js(&mut b, "l.cssText"), "@layer { a { color: red } a { color: rgb(0, 128, 0); } }");
    });
}
