//! `a[i] = v` and `push` on plain arrays and typed arrays write the element with no lookup. Each case runs where a script can see a difference.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let host = "var r = []; function put(a, i, v) { 'use strict'; try { a[i] = v; return 'ok' } catch (e) { return e.name } } function show(a) { var t = ''; for (var i = 0; i < a.length; i++) t += (i in a ? Object.getOwnPropertyDescriptor(a, i) ? a[i] : 'P' : '_') + ' '; return t + a.length }";
    // A first round on plain arrays, so that the sites are warm.
    let mut vm = load_with(host, &format!("for (let i = 0; i < 9; i++) {{ let a = []; put(a, 0, 1); put(a, 1, 2); put(a, 0, 3) }} {source}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn writes_appends_and_holes() {
    check("var a = []; for (var i = 0; i < 40; i++) a[i] = i; for (i = 0; i < 40; i++) a[i] += a[i]; r.push(a.reduce((x, y) => x + y), a.length)", "1560|40");
    check("var a = new Array(5); a[3] = 1; a[0] = 2; r.push(show(a)); a[7] = 3; r.push(show(a)); a.length = 2; a[1] = 4; a[2] = 5; r.push(show(a))", "2 _ _ 1 _ 5|2 _ _ 1 _ _ _ 3 8|2 4 5 3");
    check("var a = [1, , 3]; a[1] = 2; a[-1] = 'n'; a[1.5] = 'f'; a['2'] = 's'; r.push(show(a), a[-1], a[1.5], Object.keys(a))", "1 2 s 3|n|f|0,1,2,-1,1.5");
    check("var a = []; a[4000000] = 1; a[5] = 2; a[4000001] = 3; r.push(a.length, a[5], a[4000001], Object.keys(a).length)", "4000002|2|3|3");
    check("var a = [1, 2, 3, 4]; a.length = 1; a.length = 4; r.push(show(a)); a[2] = 9; r.push(show(a))", "1 _ _ _ 4|1 _ 9 _ 4");
}

#[test]
fn a_prototype_with_an_index_is_seen() {
    check("var a = [1], log = '', s; Object.defineProperty(Array.prototype, 1, { set(v) { log += 'set' + v }, configurable: true }); put(a, 1, 5); s = show(a); a.push(6); s += ',' + show(a); delete Array.prototype[1]; put(a, 1, 7); r.push(log, s, show(a))",
        "set5set6|1 1,1 P 2|1 7 2");
    check("Object.defineProperty(Object.prototype, 2, { value: 0, configurable: true }); var a = [1, 2]; var x = put(a, 2, 3), y = put(a, 1, 4); delete Object.prototype[2]; r.push(x, y, show(a), put(a, 2, 5), show(a))",
        "TypeError|ok|1 4 2|ok|1 4 5 3");
    check("var a = new Array(3); Array.prototype[1] = 'p'; put(a, 1, 'own'); delete Array.prototype[1]; r.push(show(a))", "_ own _ 3");
    check("var a = [1]; Object.setPrototypeOf(a, new Proxy([], { set(t, k, v) { r.push(k + v); return true } })); put(a, 1, 2); put(a, 0, 3); Object.setPrototypeOf(a, Array.prototype); r.push(show(a))", "12|3 1");
    check("class L extends Array {} var a = new L(); put(a, 0, 1); a.push(2); r.push(show(a), a instanceof L); var p = Object.create([1, 2]); put(p, 0, 9); r.push(p[0], Object.keys(p))", "1 2 2|true|9|0");
}

#[test]
fn arrays_that_refuse_a_write() {
    check("var a = Object.freeze([1, 2]); r.push(put(a, 0, 5), put(a, 2, 5), show(a)); a[0] = 7; r.push(show(a))", "TypeError|TypeError|1 2 2|1 2 2");
    check("var a = Object.seal([1, , 2]); r.push(put(a, 0, 5), put(a, 1, 5), put(a, 3, 5), show(a))", "ok|TypeError|TypeError|5 _ 2 3");
    check("var a = Object.preventExtensions([1]); r.push(put(a, 0, 5), put(a, 1, 5), show(a))", "ok|TypeError|5 1");
    check("var a = [1, , 3]; Object.defineProperty(a, 'length', { writable: false }); r.push(put(a, 0, 5), put(a, 1, 5), put(a, 3, 5), show(a)); try { a.push(1) } catch (e) { r.push(e.name) }", "ok|ok|TypeError|5 5 3 3|TypeError");
    check("var a = [1, 2]; Object.defineProperty(a, 0, { get() { return 'g' }, set(v) { r.push('s' + v) } }); put(a, 0, 5); put(a, 1, 6); put(a, 2, 7); r.push(show(a))", "s5|g 6 7 3");
    check("(function (x, y) { r.push(put(arguments, 0, 5), put(arguments, 2, 6), arguments[0], arguments[2], arguments.length) })(1, 2)", "ok|ok|5|6|2");
    check("r.push(put(null, 0, 1), put(undefined, 0, 1), put('ab', 0, 'x'), put(5, 0, 1), put({}, 0, 1), put(function () {}, 0, 1))", "TypeError|TypeError|TypeError|TypeError|ok|ok");
}

#[test]
fn typed_arrays() {
    check("var a = new Uint8Array(3); put(a, 0, 257); put(a, 1, -1); put(a, 2, '7'); put(a, 3, 1); put(a, 0.5, 1); r.push(a, a[3], a[0], a[-1], a.length, Object.keys(a))", "1,255,7||1||3|0,1,2");
    check("var a = new Uint8ClampedArray(2); a[0] = 300; a[1] = 1.5; var f = new Float32Array(1); f[0] = 0.1; var d = new Float64Array(1); d[0] = 0.1; r.push(a, f[0], d[0])", "255,2|0.10000000149011612|0.1");
    check("var a = new BigInt64Array(1); r.push(put(a, 0, 1), put(a, 0, 5n), a[0])", "TypeError|ok|5");
    check("var a = new Int16Array(4), n = 0; for (var i = 0; i < 100; i++) { a[i & 3] += i; n += a[i & 3] } r.push(a, n)", "1200,1225,1250,1275|43550");
    check("var b = new ArrayBuffer(8), a = new Uint8Array(b, 4); r.push(put(a, 0, { valueOf() { b.transfer(); return 1 } }), a.length, a[0], put(a, 0, 1))", "ok|0||ok");
    check("var a = new Uint8Array(2); Object.setPrototypeOf(a, { 5: 'x' }); r.push(a[5], a[1]); a.x = 1; r.push(a.x)", "|0|1");
}

#[test]
fn natives_by_all_kinds_of_calls() {
    check("var a = []; a.push(1); Array.prototype.push.call(a, 2); Array.prototype.push.apply(a, [3]); a.push(...[4, 5]); a.push.bind(a, 6)(7); Reflect.apply(a.push, a, [8]); new Proxy(a.push, {}).call(a, 9); a.push(); r.push(show(a))",
        "1 2 3 4 5 6 7 8 9 9");
    check("var f = Math.max; f.x = 1; r.push(f(1, 2), f.x, f.length, f.name); try { ({}).x() } catch (e) { r.push(e.name) } try { [].map(1) } catch (e) { r.push(e.name) } class C {} try { C() } catch (e) { r.push(e.name) }", "2|1|2|max|TypeError|TypeError|TypeError");
}

#[test]
fn collections_between_the_writes() {
    let n = if cfg!(miri) { 300 } else { 30000 };
    check(&format!("var keep = []; for (var i = 0; i < {n}; i++) {{ var a = []; for (var j = 0; j < 9; j++) a[j] = {{ v: i + j }}; a[3] = {{ v: 0 }}; if (i % 50 == 0) keep[keep.length] = a }} r.push(keep.every((a, k) => a.length == 9 && a.every((x, j) => x.v == (j == 3 ? 0 : k * 50 + j))))"), "true");
}
