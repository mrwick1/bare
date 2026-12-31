//! Each program runs in the interpreter and in machine code from the first call, also with every op leaving in turn. The result, the error
//! and the budget that is left must be the same.
use super::Settings;
use crate::interp::{Exit, Vm};
use crate::script;

const FUEL: u64 = 1 << 20;

/// The global `r` after `src`, the error, and the budget that is left.
fn outcome(src: &str, set: Option<Settings>) -> (String, String, u64) {
    let mut vm: Vm = script::load(src).expect("the program compiles");
    vm.realm.set_jit(set);
    vm.fuel = FUEL;
    let end = vm.run_main(0);
    let end = match end {
        Ok(_) => String::new(),
        Err(Exit::Throw(v)) => vm.realm.error_text(v),
        Err(Exit::Fuel) => "the budget".into(),
    };
    (vm.global_text("r"), end, vm.realm.fuel)
}

#[track_caller]
fn same(src: &str) -> String {
    let want = outcome(src, None);
    let on = |skip| Some(Settings { threshold: 1, skip });
    assert_eq!(outcome(src, on(None)), want, "machine code");
    for n in [2, 3, 5] {
        for k in 0..n {
            assert_eq!(outcome(src, on(Some((k, n)))), want, "the ops {k} of {n} leave");
        }
    }
    want.0
}

/// `f(n)` in a loop, with the result in `r`.
#[track_caller]
fn check(src: &str, want: &str) {
    assert_eq!(same(src), want, "{src}");
}

#[test]
fn loops_and_int_steps() {
    check("function f(n) { var i = 0; while (i < n) i++; return i } var r = f(300);", "300");
    check("function f(i) { for (var k = 0; k < 4; k++) i++; return i } var r = f(2147483645);", "2147483649");
    check("function f(i) { for (var k = 0; k < 4; k++) i--; return i } var r = f(-2147483646);", "-2147483650");
    check("function f(x) { for (var k = 0; k < 4; k++) x++; return x } var r = [f(0.5), f('7'), f(null), f(undefined), f(true)];", "[4.5,11,4,NaN,5]");
    check("function f(a, b) { var c = 0; while (a < b) { a++; c++ } return c } var r = [f(0.5, 3), f(NaN, 3), f('1', '3'), f(1, NaN)];", "[3,0,2,0]");
}

#[test]
fn bit_operations_take_every_number() {
    let bits = "function f(a, b) { return [a ^ b, a & b, a | b, a & 255, a | 6, a & -8, a >>> 0, a >>> 3, a >> 0, a >> 5, a << 0, a << 7, a << 31] } var r = [";
    for (a, b) in [("7", "9"), ("-1", "5"), ("-2147483648", "2147483647"), ("4294967295", "1.9"), ("-0.5", "1e300"), ("NaN", "Infinity"), ("'12'", "null"), ("6442450945", "-3e9")] {
        same(&format!("{bits}f({a}, {b})];"));
    }
    check("function f(a) { return a >>> 0 } var r = f(-1);", "4294967295");
    check("function f(a) { return a ^ 1 } var r; try { f(1n) } catch (e) { r = e.name }", "TypeError");
}

#[test]
fn strict_equality_and_truth() {
    let all = "var v = [0, -0, 1, 1.5, NaN, '', 'a', 'a' + 'b', 'ab', null, undefined, true, false, 5n, 0n, {}, [], v0, Symbol.iterator];";
    let r = same(&format!(
        "var v0 = {{}}; {all} function e(a, b) {{ return a === b }} function n(a, b) {{ if (a !== b) return 1; return 0 }} function t(a) {{ return a ? 1 : 0 }}
         var r = ''; for (var i = 0; i < v.length; i++) {{ r += t(v[i]); for (var j = 0; j < v.length; j++) r += (e(v[i], v[j]) ? 'y' : '-') + n(v[i], v[j]) }}"
    ));
    assert_eq!(r.matches('y').count(), 18 + 2 + 2, "each value is itself, except the NaN; 0 is -0; 'ab' is 'a' + 'b'");
}

#[test]
fn calls_keep_the_frame_format() {
    check("function g(a, b, c) { return c === undefined ? 1 : 2 } function f() { return g(1, 2) ^ g(1, 2, 3, 4, 5) << 4 } var r = f();", "33");
    check("function fib(n) { if (n === 0) return 0; if (n === 1) return 1; var a = fib(n - 1), b = fib(n - 2); return a + b } var r = fib(12);", "144");
    check("var o = { x: 7, m: function () { return this.x } }; function f() { return o.m() } var r = f();", "7");
    check("function g() { return arguments.length } function h(...a) { return a.length } function f() { return g(1, 2, 3) ^ h(1, 2, 3, 4) } var r = f();", "7");
    check("function g() { 'use strict'; return this === undefined } function f() { return g() } var r = f();", "true");
    check("class A { constructor() { this.k = 3 } } function f() { return A() } var r; try { f() } catch (e) { r = e.name }", "TypeError");
    check("function P(k) { this.k = k } function f(k) { return new P(k).k } var r = f(9);", "9");
    check("function g(n) { var x = n; return function () { return x } } function f() { return g(4)() ^ g(8)() } var r = f();", "12");
    check("function* g() { yield 1; yield 2 } function f() { var s = 0; for (var x of g()) s ^= x; return s } var r = f();", "3");
    check("function g(a) { return a } g.own = 1; function f() { return g(6) } var r = f();", "6");
}

#[test]
fn a_deep_recursion_stops_as_in_the_interpreter() {
    check("function f(n) { return f(n) } var r; try { f(1) } catch (e) { r = e.name }", "RangeError");
    check("function f(n) { if (n === 0) return 0; var m = f(n - 1); return ++m } var r = f(3000);", "3000");
}

#[test]
fn property_and_element_reads() {
    check("function f(o) { return o.a ^ o.b.c } var r = f({ a: 1, b: { c: 6 } });", "7");
    check("var o = {}; for (var i = 0; i < 40; i++) o['k' + i] = i; function f(o) { return o.k1 ^ o.k39 } f(o); var r = f(o);", "38");
    check("function f(s) { return s.length } var r = [f('abc'), f([1, 2]), f({ length: 9 }), f(new Uint8Array(5)), f(function (a, b) { })];", "[3,2,9,5,2]");
    check("function f(a, i) { return a[i] } var a = [1, , 3]; a.x = 8; var r = [f(a, 0), f(a, 1), f(a, 2), f(a, 3), f(a, -1), f(a, 'x'), f(a, 1.5), f('hey', 1), f({ 2: 5 }, 2)];",
        "[1,undefined,3,undefined,undefined,8,undefined,\"e\",5]");
    check("var s = []; s[90000] = 4; function f(a, i) { return a[i] } var r = [f(s, 90000), f(s, 5)];", "[4,undefined]");
    check("Array.prototype[1] = 77; function f(a, i) { return a[i] } var r = f([1, , 3], 1);", "77");
    check("function f(o) { return o.x } var r = f({ get x() { return 5 } });", "5");
    check("var n = 0; var k = { toString() { n++; return 'p' } }; function f(o, k) { return o[k] } var v = f({ get p() { return 3 } }, k); var r = [v, n];", "[3,1]");
    check("var n = 0; var p = new Proxy({}, { get(t, k) { n++; return k } }); function f(o) { return o.abc } var v = f(p); var r = [v, n];", "[\"abc\",1]");
    check("function f(o) { return o.x } var r; try { f(null) } catch (e) { r = e.message }", "Cannot read properties of null (reading 'x')");
    check("function f(o) { try { return o.x } catch (e) { return 'c' + e } } var r = f({ get x() { throw 4 } });", "c4");
}

#[test]
fn typed_array_reads() {
    let read = "function f(a) { var c = 0; for (var i = 0; i < a.length + 2; i++) { var x = a[i]; if (x !== undefined) c = c * 3 + x } return c }";
    for made in [
        "new Uint8Array([1, 2, 250])", "new Uint8ClampedArray([1, 300, 2])", "new Int8Array([1, -2, 3])", "new Uint16Array([1, 65535])", "new Float64Array([0.5, 1])",
        "new Uint8Array(new Uint8Array([9, 8, 7, 6]).buffer, 1, 2)", "new Uint8Array(new ArrayBuffer(4, { maxByteLength: 8 }))",
    ] {
        same(&format!("{read} var r = f({made});"));
    }
    check(&format!("{read} var a = new Uint8Array([5, 6]); f(a); a.buffer.transfer(); var r = f(a);"), "0");
}

#[test]
fn globals_and_contexts() {
    check("var g = 1; function f() { return g } f(); g = 2; var a = f(); g = 'x'; var r = [a, f()];", "[2,\"x\"]");
    check("var g = 1; function f() { return g } f(); for (var i = 0; i < 50; i++) globalThis['n' + i] = i; g = 3; var r = f();", "3");
    check("function f(n) { let s = 0; for (let i = 0; i < n; i++) { let g = () => i ^ s; s = g() } return s } var r = f(9);", "8");
    check("function o() { var a = 1; return function () { var b = 2; return function () { return a ^ b } } } var r = o()()();", "3");
}

#[test]
fn the_budget_ends_a_loop_in_machine_code() {
    let end = outcome("function f() { for (;;) ; } var r = 1; f();", Some(Settings { threshold: 1, skip: None }));
    assert_eq!((end.0.as_str(), end.1.as_str(), end.2), ("1", "the budget", 0));
}

#[test]
fn a_collection_in_the_middle_keeps_the_values() {
    check("function f(n) { var a = [], s = 0; for (var i = 0; i < n; i++) { a = [a.length, 'k' + i, a[0]]; s = a[0] ^ s ^ i } return s + a[1] } var r = f(60000).length;", "7");
}

#[test]
fn the_feedback_drop_drops_the_machine_code_of_a_machine() {
    let mut vm = script::load("function g(o) { return o.a } function f(n) { var c = 0; for (var i = 0; i < n; i++) c = c ^ g({ a: i }); return c } var r = f(50);").unwrap();
    vm.realm.set_jit(Some(Settings { threshold: 1, skip: None }));
    for _ in 0..3 {
        vm.run_main(0).unwrap();
        assert_eq!(vm.global_text("r"), "1");
        assert!(vm.fbs.iter().flatten().any(|f| f.jit.is_some()), "the code runs as machine code");
        assert!(vm.drop_feedback());
    }
}

#[test]
fn a_realm_with_no_setting_makes_no_machine_code() {
    let mut vm = script::load("function f(n) { var i = 0; while (i < n) i++; return i } var r = f(5000);").unwrap();
    vm.realm.set_jit(None);
    vm.run_main(0).unwrap();
    assert!(vm.fbs.iter().flatten().all(|f| f.jit.is_none() && f.heat == 0));
}

#[test]
fn a_code_waits_for_its_count() {
    let run = |n: u32| {
        let mut vm = script::load(&format!("function f(n) {{ var i = 0; while (i < n) i++; return i }} f({n});")).unwrap();
        vm.realm.set_jit(Some(Settings { threshold: 100, skip: None }));
        vm.run_main(0).unwrap();
        vm.fbs.iter().flatten().any(|f| f.jit.is_some())
    };
    assert_eq!([run(98), run(100)], [false, true]);
}

#[test]
fn a_very_long_function_stays_in_the_interpreter() {
    let calls = "x = g(x);".repeat(12_000);
    check(&format!("function g(x) {{ return x ^ 1 }} function f(x) {{ if (x === 0) {{ {calls} }} return x }} var r = f(0) ^ f(5);"), "5");
}
