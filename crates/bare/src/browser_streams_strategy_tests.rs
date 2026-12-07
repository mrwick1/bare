//! Tests of `ByteLengthQueuingStrategy`, `CountQueuingStrategy` (`shims/streams.js`) and a strategy `size` function on the host
//! `ReadableStream` (`browser_streams.rs`). Real scripts run in a real realm, on a big stack.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn mk() -> Browser {
    Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 20_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(Error::Throw(v)) => format!("throw-value:{}", b.it.display(v)),
        Err(Error::Unsupported(u)) => format!("unsupported:{}", u),
        Err(e) => format!("other:{e:?}"),
    }
}

#[test]
fn the_strategies_exist_and_give_their_size_functions() {
    big(|| {
        let mut b = mk();
        assert_eq!(js(&mut b, "[typeof ByteLengthQueuingStrategy, 'CountQueuingStrategy' in window].join()"), "function,true");
        let r = js(&mut b, r#"var a = new ByteLengthQueuingStrategy({ highWaterMark: 0 }), c = new CountQueuingStrategy({ highWaterMark: '3' });
[a.highWaterMark, a.size({ byteLength: 7 }), a.size.length, a.size === new ByteLengthQueuingStrategy({ highWaterMark: 1 }).size,
 c.highWaterMark, c.size('x'), c.size.length, Object.prototype.toString.call(c)].join()"#);
        assert_eq!(r, "0,7,1,true,3,1,0,[object CountQueuingStrategy]");
        assert!(js(&mut b, "new ByteLengthQueuingStrategy()").starts_with("throw:TypeError"));
        assert!(js(&mut b, "new CountQueuingStrategy({})").starts_with("throw:TypeError"));
        assert!(js(&mut b, "Object.getOwnPropertyDescriptor(CountQueuingStrategy.prototype, 'highWaterMark').get.call({})").starts_with("throw:TypeError"));
    });
}

#[test]
fn a_readable_stream_counts_the_queue_with_the_strategy_size() {
    big(|| {
        let mut b = mk();
        // The shape of a framed-response reader: a byte-length strategy with a zero high-water mark.
        let r = js(&mut b, r#"var ctl, rs = new ReadableStream({ start(c) { ctl = c; } }, new ByteLengthQueuingStrategy({ highWaterMark: 0 }));
var out = [ctl.desiredSize];
ctl.enqueue(new Uint8Array(5)); out.push(ctl.desiredSize);
ctl.enqueue(new Uint8Array(3)); out.push(ctl.desiredSize);
rs.getReader().read(); out.push(ctl.desiredSize);
var c2, rs2 = new ReadableStream({ start(c) { c2 = c; } }, { highWaterMark: 10, size: function (x) { return x.length; } });
c2.enqueue('abcd'); out.push(c2.desiredSize);
var c3, rs3 = new ReadableStream({ start(c) { c3 = c; } }, new CountQueuingStrategy({ highWaterMark: 2 }));
c3.enqueue('a'); out.push(c3.desiredSize);
out.join()"#);
        assert_eq!(r, "0,-5,-8,-3,6,1");
    });
}

#[test]
fn a_bad_size_errors_the_stream() {
    big(|| {
        let mut b = mk();
        js(&mut b, "var c1, rs1 = new ReadableStream({ start(c) { c1 = c; } }, { size: function () { throw new Error('boom'); } });");
        assert_eq!(js(&mut b, "c1.enqueue(1)"), "throw:Error:boom");
        assert_eq!(js(&mut b, "c1.desiredSize"), "null");
        js(&mut b, "var c2, rs2 = new ReadableStream({ start(c) { c2 = c; } }, { size: function () { return -1; } });");
        assert!(js(&mut b, "c2.enqueue(1)").starts_with("throw:RangeError"));
        assert_eq!(js(&mut b, "c2.desiredSize"), "null");
        // A waiting read takes the chunk at once; the size function does not run.
        let r = js(&mut b, r#"var n = 0, c3, rs3 = new ReadableStream({ start(c) { c3 = c; } }, { size: function () { n++; return 1; } });
rs3.getReader().read(); c3.enqueue('x'); n"#);
        assert_eq!(r, "0");
    });
}
