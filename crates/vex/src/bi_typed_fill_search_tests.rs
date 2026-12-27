// Tests of `fill`, `indexOf`, `lastIndexOf` and `includes` of typed arrays: each result is compared with a plain loop over the elements.
use crate::script::run;

fn check(src: &str, want: &str) {
    let mut vm = run(src).unwrap_or_else(|e| panic!("{e}\n--- source:\n{src}"));
    assert_eq!(vm.global_text("r"), want, "{src}");
}

const REF: &str = "
var types = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
if (typeof Float16Array != 'undefined') types.push(Float16Array);
function same(a, b) { return Object.is(a, b); }
function refIndexOf(t, x, from) { var n = t.length; from = from === undefined ? 0 : from < 0 ? Math.max(n + from, 0) : from; for (var i = from; i < n; i++) if (t[i] === x) return i; return -1; }
function refLast(t, x) { for (var i = t.length - 1; i >= 0; i--) if (t[i] === x) return i; return -1; }
function refIncl(t, x, from) { var n = t.length; from = from === undefined ? 0 : from < 0 ? Math.max(n + from, 0) : from; for (var i = from; i < n; i++) if (same(t[i], x) || t[i] === x) return true; return false; }
";

#[test]
fn fill_matches_a_loop_for_every_element_type() {
    check(&format!("{REF}
        var bad = [], vals = [0, 1, -1, 1.5, 300, -129, 70000, 2**32 + 5, NaN, -0, Infinity, 0.1, '7', true, null];
        for (var T of types) for (var v of vals) for (var [s, e] of [[], [1], [1, 3], [-2], [-3, -1], [5, 2], [0, 100], [2, undefined]]) {{
          var a = new T(6), b = new T(6); for (var i = 0; i < 6; i++) a[i] = b[i] = i + 1;
          a.fill(v, s, e);
          var n = e === undefined ? 6 : e, st = s === undefined ? 0 : s;
          st = st < 0 ? Math.max(6 + st, 0) : Math.min(st, 6); n = n < 0 ? Math.max(6 + n, 0) : Math.min(n, 6);
          for (var i = st; i < n; i++) b[i] = v;
          for (var i = 0; i < 6; i++) if (!same(a[i], b[i])) bad.push(T.name + v + i);
        }}
        var big = new BigInt64Array(4).fill(-5n, 1, 3), ub = new BigUint64Array(3).fill(2n ** 64n - 1n);
        var r = bad.length + ':' + big.join() + ':' + ub.join();"), "0:0,-5,-5,0:18446744073709551615,18446744073709551615,18446744073709551615");
}

#[test]
fn fill_keeps_the_order_of_the_steps() {
    check("var a = new Uint8Array(8), v = {valueOf() { a.buffer.resize ? 0 : 0; return 9; }}; a.fill(v, 2, 5); var r = a.join();", "0,0,9,9,9,0,0,0");
    check("var b = new ArrayBuffer(8, {maxByteLength: 8}), a = new Uint8Array(b); a.fill({valueOf() { b.resize(4); return 3; }}); var r = a.join() + b.byteLength;", "3,3,3,34");
    check("var b = new ArrayBuffer(8, {maxByteLength: 8}), a = new Uint16Array(b, 2); a.fill(1, {valueOf() { b.resize(6); return 0; }}); var r = a.join();", "1,1");
    check("var a = new Uint8Array(4), r; try { a.fill({valueOf() { a.buffer.transfer(); return 1; }}); } catch (e) { r = e.constructor.name; }", "TypeError");
    check("var a = new Uint8Array(new ArrayBuffer(4)), r; try { a.fill(1, {valueOf() { throw 5; }}); } catch (e) { r = e; } r += a.join();", "50,0,0,0");
    check("var r; try { Object.freeze(new Uint8Array(0)); new Uint8Array(new ArrayBuffer(4).transferToImmutable()).fill(1); } catch (e) { r = e.constructor.name; }", "TypeError");
    check("var a = new Float32Array(3).fill(0.1); var r = a[0] === Math.fround(0.1) && a[2] === a[0];", "true");
    check("var a = new Uint8ClampedArray(4).fill(300, 1); var b = new Uint8ClampedArray(2).fill(-5).concat === undefined; var r = a.join();", "0,255,255,255");
    check("var a = new Uint8Array(new ArrayBuffer(8), 3, 4); a.fill(7); var r = new Uint8Array(a.buffer).join();", "0,0,0,7,7,7,7,0");
}

#[test]
fn search_matches_a_loop_for_every_element_type() {
    check(&format!("{REF}
        var bad = [], vals = [0, 1, -1, 1.5, 300, -129, 70000, 2**32 + 5, NaN, -0, Infinity, 0.1, Math.fround(0.1), '1', undefined, null, 2, 255, 65535];
        for (var T of types) {{
          var t = new T(7); var seed = [1, 2, 0, 255, 0.1, 2, 1]; for (var i = 0; i < 7; i++) t[i] = seed[i];
          if (T.name.startsWith('Float')) {{ t[3] = NaN; t[4] = -0; t[5] = Infinity; }}
          for (var v of vals) for (var f of [undefined, 0, 2, -3, 10, -10]) {{
            if (t.indexOf(v, f) !== refIndexOf(t, v, f)) bad.push('i' + T.name + String(v) + f);
            if (t.includes(v, f) !== refIncl(t, v, f)) bad.push('c' + T.name + String(v) + f);
          }}
          for (var v of vals) if (t.lastIndexOf(v) !== refLast(t, v)) bad.push('l' + T.name + String(v));
        }}
        var r = bad.length + ':' + bad.slice(0, 5);"), "0:");
}

#[test]
fn search_keeps_nan_zero_and_bigint_rules() {
    check("var f = new Float64Array([NaN, -0, 1]); var r = [f.indexOf(NaN), f.includes(NaN), f.indexOf(0), f.includes(-0), f.lastIndexOf(-0), f.lastIndexOf(NaN)].join();", "-1,true,1,true,1,-1");
    check("var b = new BigInt64Array([1n, -2n, 3n]), u = new BigUint64Array([2n ** 64n - 1n, 5n]); var r = [b.indexOf(-2n), b.includes(3n), b.indexOf(1), b.includes(5n), b.lastIndexOf(1n), u.indexOf(2n ** 64n - 1n), u.indexOf(-1n), u.includes(5n), b.indexOf(2n ** 70n)].join();", "1,true,-1,false,0,0,-1,true,-1");
    check("var a = new Uint8Array([1, 2]); var r = [a.indexOf(300), a.indexOf(1.5), a.indexOf('1'), a.includes(undefined), a.indexOf(2, -1), a.lastIndexOf(1, -2), a.lastIndexOf(1, -3)].join();", "-1,-1,-1,false,1,0,-1");
    check("var a = new Float32Array([0.1, 1.5]); var r = [a.indexOf(0.1), a.indexOf(Math.fround(0.1)), a.indexOf(1.5)].join();", "-1,0,1");
    check("var a = new Uint8ClampedArray([255, 0]); var r = [a.indexOf(256), a.indexOf(-0), a.includes(255)].join();", "-1,1,true");
}

#[test]
fn search_reads_the_bounds_again_after_the_conversion() {
    check("var b = new ArrayBuffer(8, {maxByteLength: 8}), a = new Uint8Array(b); a.fill(1); var r = [a.includes(undefined, {valueOf() { b.resize(4); return 0; }}), a.includes(1, {valueOf() { b.resize(2); return 0; }}), a.indexOf(1, {valueOf() { b.resize(0); return 0; }})].join();", "true,true,-1");
    check("var b = new ArrayBuffer(8, {maxByteLength: 8}), a = new Uint8Array(b); var r = [a.lastIndexOf(0, {valueOf() { b.resize(3); return 7; }}), a.includes(undefined, {valueOf() { return 1; }})].join();", "2,false");
    check("var a = new Uint8Array(4), r; try { a.includes(0, {valueOf() { a.buffer.transfer(); return 0; }}); r = 'no'; } catch (e) { r = e.constructor.name; }", "no");
    check("var a = new Uint8Array(new ArrayBuffer(8), 3, 4); a.set([1, 2, 3, 4]); var r = [a.indexOf(3), a.lastIndexOf(1), new Uint8Array(a.buffer).indexOf(1)].join();", "2,0,3");
}
