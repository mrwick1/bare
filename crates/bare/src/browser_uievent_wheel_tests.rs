//! `UIEvent` and `WheelEvent` (`shims/uievent.js`). The cases ran in Chrome 159 (headless, `--dump-dom`): the expected strings are its values.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const CASES: &str = include_str!("browser_uievent_wheel_cases.js");

const CHROME: [(&str, &str); 8] = [
    ("chain", "true,true,true,true,true,true,1,1,WheelEvent"),
    ("tests", "true,true,true,true,false,3"),
    ("wheel", "wheel,1.5,-20,2,1,-20,1,-20,7,true,true,,0,[object WheelEvent]"),
    ("plain", "0,0,0,0,true,1,2"),
    ("legacy", "-5,-120,120,5,120"),
    ("ui", "4,true,0,,[object UIEvent],"),
    ("errors", "TypeError,TypeError,TypeError,TypeError,TypeError,TypeError"),
    ("dispatch", "9"),
];

#[test]
fn ui_and_wheel_events_match_chrome() {
    for (name, want) in CHROME {
        let mut b = Browser::new(tree::parse("<!doctype html><body></body>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
        match b.run_script(&format!("{CASES}\nCASES.{name}()")) {
            Ok(v) => assert_eq!(b.it.display(v), want, "{name}"),
            Err(e) => panic!("{name}: {e:?}"),
        }
    }
}
