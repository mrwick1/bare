//! `o[5]` on a plain object: the name of the integer comes from a small table (`atoms.rs`), and a property that the object has is read and
//! written with no walk. Each case runs where a script can see a difference.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let host = "var r = []; function get(o, k) { return o[k] } function put(o, k, v) { 'use strict'; try { o[k] = v; return 'ok' } catch (e) { return e.name } }";
    let mut vm = load_with(host, &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn reads_and_writes() {
    check("let o = {}; for (let i = 0; i < 300; i++) o[i * 7] = i; let s = 0; for (let i = 0; i < 2100; i++) s += get(o, i) === undefined ? 0 : get(o, i); r.push(s, get(o, 21), get(o, '21'), o[2093], get(o, 2100), get(o, -7), get(o, 7.5))", "44850|3|3|299|||");
    check("let o = { 5: 1, a: 2, '-1': 3, 1.5: 4, '05': 5 }; r.push(get(o, 5), get(o, -1), get(o, 1.5), get(o, '05'), get(o, 0)); put(o, 5, 6); put(o, 9, 7); o[5]++; o[9] += 2; r.push(o[5], o['9'], Object.keys(o))", "1|3|4|5||7|9|5,9,a,-1,1.5,05");
    check("let o = {}; put(o, 4294967295, 1); put(o, 4294967294, 2); put(o, 2147483648, 3); put(o, 2147483647, 4); r.push(get(o, 4294967295), get(o, '4294967294'), get(o, 2147483648), get(o, 2147483647), get(o, 0))", "1|2|3|4|");
    check("let c = {}, n = 0; for (let i = 0; i < 5000; i++) c[i % 97] = (c[i % 97] || 0) + 1; for (let k in c) n += c[k]; r.push(n, c[0], c[96], Object.keys(c).length)", "5000|52|51|97");
    // Two integers that share a place in the table.
    check("let o = { 1: 'a', 4097: 'b', 8193: 'c' }, s = ''; for (let i = 0; i < 4; i++) s += o[1] + o[4097] + o[8193] + o[12289]; r.push(s, 4097 in o, 12289 in o)", "abcundefinedabcundefinedabcundefinedabcundefined|true|false");
}

#[test]
fn delete_and_dictionaries() {
    check("let o = {}; for (let i = 0; i < 50; i++) o[i] = i; r.push(delete o[7], get(o, 7), 7 in o, o.hasOwnProperty(7), Object.keys(o).length); put(o, 7, 'n'); r.push(get(o, 7), 7 in o, Object.keys(o)[7]); for (let i = 0; i < 50; i++) delete o[i]; r.push(get(o, 3), Object.keys(o).length)", "true||false|false|49|n|true|7||0");
    check("let q = {}, a = 0; for (let i = 0; i < 2000; i++) { q[i] = i; if (i > 9) { a += q[i - 10]; delete q[i - 10] } } r.push(a, Object.keys(q).length, get(q, 1989), get(q, 1990))", "1979055|10||1990");
}

#[test]
fn the_prototype_chain() {
    check("class A {} A.prototype[3] = 'p'; let o = new A(); r.push(get(o, 3), get(o, 4)); put(o, 3, 'own'); r.push(get(o, 3), A.prototype[3]); delete o[3]; r.push(get(o, 3)); A.prototype[4] = 'q'; r.push(get(o, 4)); delete A.prototype[4]; r.push(get(o, 4))", "p||own|p|p|q|");
    check("let o = {}; get(o, 2); Object.prototype[2] = 'x'; r.push(get(o, 2), 2 in o); delete Object.prototype[2]; r.push(get(o, 2), 2 in o); let n = Object.create(null); r.push(get(n, 2)); n[2] = 1; r.push(get(n, 2))", "x|true||false||1");
    check("let o = Object.create([5, 6]); r.push(get(o, 1), get(o, 2), 1 in o); let t = Object.create(new Uint8Array([9])); r.push(get(t, 0), get(t, 1)); let s = Object.create(new String('hey')); r.push(get(s, 1), get(s, 3)); let p = Object.create(new Proxy({}, { get(t, k) { return typeof k + k } })); r.push(get(p, 8))", "6||true|9||e||string8");
    check("let o = Object.create({ set 1(v) { r.push('set' + v) }, get 1() { return this === o } }); r.push(get(o, 1), put(o, 1, 5), Object.keys(o).length); let q = Object.create(Object.freeze({ 1: 'f' })); r.push(put(q, 1, 5), get(q, 1))", "set5|true|ok|0|TypeError|f");
}

#[test]
fn accessors_and_fixed_objects() {
    check("let n = 0, o = { get 1() { return ++n }, set 1(v) { n = v } }; r.push(get(o, 1), get(o, 1), put(o, 1, 9), get(o, 1)); let g = { get 2() { return 'g' } }; r.push(put(g, 2, 1), get(g, 2))", "1|2|ok|10|TypeError|g");
    check("let o = Object.freeze({ 1: 'a' }); r.push(put(o, 1, 2), put(o, 2, 2), get(o, 1)); let s = Object.seal({ 1: 'a' }); r.push(put(s, 1, 2), put(s, 2, 2), get(s, 1)); let d = Object.defineProperty({}, 1, { value: 'v' }); r.push(put(d, 1, 2), get(d, 1), Object.keys(d).length)", "TypeError|TypeError|a|ok|TypeError|2|TypeError|v|0");
}

#[test]
fn other_receivers() {
    check("function f() {} f[1] = 'f'; let m = new Map(); m[1] = 'm'; let d = new Date(0); d[1] = 'd'; let e = new Error('x'); e[1] = 'e'; let w = new String('ab'); w[5] = 'w'; r.push(get(f, 1), get(m, 1), get(d, 1), get(e, 1), get(w, 1), get(w, 5), get(w, 6), get('ab', 1), get(5, 1)); globalThis[77] = 'G'; r.push(get(globalThis, 77), put(globalThis, 77, 'H'), get(globalThis, 77), get(Math, 1)); (function () { r.push(get(arguments, 0), get(arguments, 1)) })('arg')", "f|m|d|e|b|w||b||G|ok|H||arg|");
}

#[test]
fn collections_drop_names_that_nothing_uses() {
    let n = if cfg!(miri) { 400 } else { 40000 };
    check(&format!("let keep = {{ 11: 'k', 4107: 'l' }}, bad = 0; for (let i = 0; i < {n}; i++) {{ let t = {{}}; t[i * 13] = {{ i }}; t[i * 13 + 1] = [i]; if (t[i * 13].i !== i || t[i * 13 + 2] !== undefined || keep[11] !== 'k' || keep[4107] !== 'l' || keep[12] !== undefined) bad++ }} r.push(bad)"), "0");
}
