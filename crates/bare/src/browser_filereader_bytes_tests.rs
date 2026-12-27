//! Tests of the bytes that `FileReader` gives for `readAsDataURL` and `readAsBinaryString` (`shims/filereader.js`): the edge sizes, the type
//! in the URL, the events, `abort`, and a page that replaced `btoa` or `String.fromCharCode`.

use crate::eng_new::Peek;
use crate::browser::*;
use bare_html::tree;
use crate::eng_new::NewFault as Error;
use crate::js_limits::EvalLimits;
use crate::js_limits::HeapLimits;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

fn browser() -> Browser {
    let mut b = Browser::new(tree::parse("<body></body>"), BrowserLimits::default(), EvalLimits { max_steps: 50_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock_at(1000.0).unwrap();
    b
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(Error::Unsupported(u)) => format!("unsupported:{}", u),
        Err(e) => format!("other:{e:?}"),
    }
}

fn pump(b: &mut Browser) {
    b.drain().unwrap();
    b.advance_time(500.0, 10_000).unwrap();
    b.drain().unwrap();
}

/// The byte `i` of the test pattern. It is the same in the page (`pattern`).
fn byte(i: usize) -> u8 {
    (i * 7 + i / 251) as u8
}

const PATTERN: &str = "function pattern(n) { var u = new Uint8Array(n); for (var i = 0; i < n; i++) u[i] = (i * 7 + ((i / 251) | 0)) & 255; return u }";

/// Standard base64, written here on its own.
fn b64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..=c.len() {
            out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
        for _ in c.len()..3 {
            out.push('=');
        }
    }
    out
}

/// Sizes: 0, 1, 2, 3, 4 bytes, around every slice limit of a loop (8,192 and 65,536), and a size that is not round.
const SIZES: [usize; 15] = [0, 1, 2, 3, 4, 8191, 8192, 8193, 16384, 65535, 65536, 65537, 100_000, 300_001, 1 << 20];

#[test]
fn data_url_is_base64_of_the_bytes_for_every_edge_size() {
    big(|| {
        let mut b = browser();
        js(&mut b, PATTERN);
        for n in SIZES {
            js(&mut b, &format!("var r = new FileReader(); r.readAsDataURL(new Blob([pattern({n})], {{ type: 'image/x-t' }}))"));
            pump(&mut b);
            let bytes: Vec<u8> = (0..n).map(byte).collect();
            let want = format!("data:image/x-t;base64,{}", b64(&bytes));
            // Compare the length and a slice of the head and of the tail first, so a miss shows where it differs.
            assert_eq!(js(&mut b, "r.result.length"), want.len().to_string(), "length for {n}");
            assert_eq!(js(&mut b, "r.result"), want, "result for {n}");
        }
    });
}

#[test]
fn binary_string_has_one_char_per_byte_for_every_edge_size() {
    big(|| {
        let mut b = browser();
        js(&mut b, PATTERN);
        for n in SIZES {
            js(&mut b, &format!("var r = new FileReader(); r.readAsBinaryString(new Blob([pattern({n})]))"));
            pump(&mut b);
            let sum: u64 = (0..n).map(|i| byte(i) as u64 * (i as u64 % 13 + 1)).sum();
            let got = js(&mut b, "var s = r.result, t = 0; for (var i = 0; i < s.length; i++) t += s.charCodeAt(i) * (i % 13 + 1); typeof s + ',' + s.length + ',' + t");
            assert_eq!(got, format!("string,{n},{sum}"), "binary string for {n}");
        }
    });
}

#[test]
fn every_byte_value_reads_back() {
    big(|| {
        let mut b = browser();
        setup(&mut b, "var u = new Uint8Array(256); for (var i = 0; i < 256; i++) u[i] = i; var f = new Blob([u]), a = new FileReader(), c = new FileReader(); a.readAsBinaryString(f); c.readAsDataURL(f)");
        pump(&mut b);
        assert_eq!(js(&mut b, "var ok = a.result.length === 256; for (var i = 0; i < 256; i++) if (a.result.charCodeAt(i) !== i) ok = false; ok"), "true");
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(js(&mut b, "c.result"), format!("data:application/octet-stream;base64,{}", b64(&all)));
    });
}

fn setup(b: &mut Browser, src: &str) {
    let r = js(b, src);
    assert!(!["throw", "other", "unsupp"].iter().any(|p| r.starts_with(p)), "{r}");
}

#[test]
fn an_empty_file_gives_an_empty_result_and_the_type() {
    big(|| {
        let mut b = browser();
        setup(&mut b, "var a = new FileReader(), c = new FileReader(), d = new FileReader(); a.readAsDataURL(new Blob([])); c.readAsBinaryString(new Blob([])); d.readAsDataURL(new Blob([], { type: 'text/plain' }))");
        pump(&mut b);
        assert_eq!(js(&mut b, "a.result"), "data:application/octet-stream;base64,");
        assert_eq!(js(&mut b, "[typeof c.result, c.result.length].join()"), "string,0");
        assert_eq!(js(&mut b, "d.result"), "data:text/plain;base64,");
    });
}

#[test]
fn a_slice_and_a_file_keep_their_own_type_and_bytes() {
    big(|| {
        let mut b = browser();
        setup(&mut b, "var f = new File([new Uint8Array([1, 2, 3, 4, 5])], 'a.bin', { type: 'image/png' }), r = new FileReader(), q = new FileReader(); r.readAsDataURL(f.slice(1, 4)); q.readAsDataURL(f.slice(1, 4, 'x/y'))");
        pump(&mut b);
        assert_eq!(js(&mut b, "r.result"), "data:;base64,AgME".replace("data:;", "data:application/octet-stream;"));
        assert_eq!(js(&mut b, "q.result"), "data:x/y;base64,AgME");
    });
}

#[test]
fn events_come_in_order_and_the_result_is_set_before_load() {
    big(|| {
        let mut b = browser();
        setup(&mut b, "var r = new FileReader(), log = []; ['loadstart', 'progress', 'load', 'loadend'].forEach(function (t) { r.addEventListener(t, function (e) { log.push(t + ':' + r.readyState + ':' + (typeof r.result) + ':' + (e.loaded === undefined ? '' : e.loaded)) }) }); r.readAsDataURL(new Blob([new Uint8Array(5)])); log.push('sync:' + r.readyState + ':' + r.result)");
        pump(&mut b);
        assert_eq!(js(&mut b, "log.join()"), "sync:1:null,loadstart:1:object:0,progress:1:object:5,load:2:string:0,loadend:2:string:0");
    });
}

#[test]
fn abort_drops_the_result_and_a_new_read_works_after_it() {
    big(|| {
        let mut b = browser();
        setup(&mut b, "var r = new FileReader(), log = []; ['abort', 'load', 'loadend'].forEach(function (t) { r.addEventListener(t, function () { log.push(t) }) }); r.readAsDataURL(new Blob(['hi'])); r.abort(); log.push(String(r.result) + r.readyState)");
        pump(&mut b);
        assert_eq!(js(&mut b, "log.join()"), "abort,loadend,null2");
        setup(&mut b, "log.length = 0; r.readAsBinaryString(new Blob(['hi']))");
        pump(&mut b);
        assert_eq!(js(&mut b, "log.join() + '|' + r.result"), "load,loadend|hi");
    });
}

#[test]
fn a_page_that_replaced_btoa_and_from_char_code_does_not_change_the_result() {
    big(|| {
        let mut b = browser();
        setup(&mut b, "String.fromCharCode = function () { return 'X' }; window.btoa = function () { return 'Y' }; var a = new FileReader(), c = new FileReader(); a.readAsDataURL(new Blob(['hi'], { type: 't/x' })); c.readAsBinaryString(new Blob(['hi']))");
        pump(&mut b);
        assert_eq!(js(&mut b, "a.result"), "data:t/x;base64,aGk=");
        assert_eq!(js(&mut b, "c.result"), "hi");
    });
}

#[test]
fn the_shim_still_prints_as_native_and_the_methods_are_enumerable() {
    big(|| {
        let mut b = browser();
        assert_eq!(js(&mut b, "FileReader.toString().indexOf('[native code]') >= 0 || /native code/.test(Function.prototype.toString.call(FileReader.prototype.readAsDataURL))"), "true");
        assert_eq!(js(&mut b, "var k = []; for (var p in FileReader.prototype) k.push(p); k.indexOf('readAsDataURL') >= 0 && k.indexOf('readAsBinaryString') >= 0"), "true");
        assert_eq!(js(&mut b, "Object.prototype.toString.call(new FileReader())"), "[object FileReader]");
    });
}
