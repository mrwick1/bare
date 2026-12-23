//! Tests of timers with a string handler (HTML "timer initialization steps"): the string runs as global code when the timer fires.
//! A value that is not a function is converted to a string first. Extra arguments are not passed.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;
use bare_vex::value::Value;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn browser() -> Browser {
    let mut b = Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 2_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    let r: Result<Value, Error> = b.run_script(src);
    match r {
        Ok(v) => b.it.display(v),
        Err(e) => format!("err:{e:?}"),
    }
}

#[test]
fn a_string_handler_runs_as_global_code() {
    big(|| {
        let mut b = browser();
        js(&mut b, "var log = []; function post(a, b) { log.push(a + '|' + b) }");
        assert_eq!(js(&mut b, "typeof setTimeout(\"post('ctl00$type', '')\", 0)"), "number");
        assert_eq!(js(&mut b, "log.join()"), "");
        b.advance_time(1.0, 100).expect("advance");
        assert_eq!(js(&mut b, "log.join()"), "ctl00$type|");
        // extra arguments are not passed to a string handler; a number is converted to a string
        js(&mut b, "setTimeout('log.push(typeof arguments)', 0, 1, 2); setTimeout(5, 0)");
        b.advance_time(1.0, 100).expect("advance");
        assert_eq!(js(&mut b, "log.length"), "2");
        // an interval with a string handler runs again until it is cleared
        js(&mut b, "var n = 0; var id = setInterval('if (++n == 3) clearInterval(id)', 10)");
        b.advance_time(100.0, 100).expect("advance");
        assert_eq!(js(&mut b, "n"), "3");
        // a throw in the string is reported and the pump goes on
        js(&mut b, "setTimeout('throw new Error(\"boom\")', 0); setTimeout('log.push(\"after\")', 0)");
        b.advance_time(1.0, 100).expect("advance");
        assert_eq!(js(&mut b, "log[log.length - 1]"), "after");
        assert_eq!(b.take_reports().len(), 1);
    });
}
