//! `hasOwnProperty`, `Object.hasOwn` and `propertyIsEnumerable` answer from the shape of a plain object. Each case is one where the shape is
//! not the whole answer, or where the name is not an atom.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    // `h` gives the three answers as digits. A name is asked three times: as it is, cut from a longer string, and as a rope.
    let host = "var r = [], has = Object.prototype.hasOwnProperty, en = Object.prototype.propertyIsEnumerable, one = (o, k) => '' + +has.call(o, k) + +Object.hasOwn(o, k) + +en.call(o, k), h = (o, k) => { let a = one(o, k); if (typeof k == 'string') for (let s of [('<<' + k + '>>').slice(2, -2), k.slice(0, 1) + k.slice(1)]) if (one(o, s) != a) r.push('differs ' + k); r.push(a) };";
    let mut vm = load_with(host, &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn plain_objects() {
    check("let o = { a: 1, get b() { throw 1 }, 'long name of a key': 1, '\u{20ac}uro': 1, '': 1, constructor: 1 }; Object.defineProperty(o, 'hid', { value: 1 }); for (let k of ['a', 'b', 'long name of a key', '\u{20ac}uro', '', 'constructor', 'hid', 'toString', 'never seen', 'valueOf', '__proto__', 'length', 'undefined']) h(o, k)",
        "111|111|111|111|111|111|110|000|000|000|000|000|000");
    check("let o = { a: 1 }; h(o, 'a'); delete o.a; h(o, 'a'); o.a = 1; h(o, 'a'); let q = Object.create(o); h(q, 'a'); let n = Object.create(null); h(n, 'a'); n.a = 1; h(n, 'a'); h(Object.freeze({ z: 1 }), 'z')", "111|000|111|000|000|111|111");
    check("let d = {}; for (let i = 0; i < 2000; i++) d['k' + i] = i; for (let i = 0; i < 2000; i += 2) delete d['k' + i]; h(d, 'k0'); h(d, 'k1'); h(d, 'k1999'); h(d, 'k2000')", "000|111|111|000");
}

#[test]
fn names_that_are_numbers_or_no_strings() {
    check("let o = { 0: 1, 7: 1, '07': 1, '1.5': 1, '-1': 1, 4294967295: 1, 4294967294: 1, null: 1, true: 1 }; for (let k of ['0', 7, '7', '07', 7.0, 1.5, '1.5', -1, '-1', '4294967295', 4294967294, 8, '8', '007', null, true, false, undefined]) h(o, k)",
        "111|111|111|111|111|111|111|111|111|111|111|000|000|000|111|111|000|000");
    check("let s = Symbol('a'), o = { [s]: 1, a: 1 }; h(o, s); h(o, Symbol('a')); h(o, Symbol.iterator); let n = 0; h(o, { toString() { n++; return 'a' } }); r.push(n); try { h(o, { toString() { throw new TypeError } }) } catch (e) { r.push(e.name) }", "111|000|000|111|3|TypeError");
}

#[test]
fn objects_that_are_not_plain() {
    check("h([1, , 3], 'length'); h([1, , 3], '0'); h([1, , 3], '1'); h([1], 'push'); h('abc', 'length'); h('abc', '1'); h('abc', 'x'); h(new String('abc'), '1'); h(new String('abc'), 'length'); h(5, 'x'); h(new Uint8Array(2), '1'); h(new Uint8Array(2), '2'); h(new Uint8Array(2), '-0')",
        "110|111|000|000|110|111|000|111|110|000|111|000|000");
    check("function f(a, b) {} h(f, 'name'); h(f, 'length'); h(f, 'prototype'); h(f, 'call'); delete f.name; h(f, 'name'); h(class { static x = 1 }, 'x'); h(() => 1, 'prototype'); (function () { h(arguments, 'length'); h(arguments, '0'); })(1); h(Math, 'max'); h(Math, 'nope'); h(Object.prototype, 'toString'); h(Map.prototype, 'get'); h(/x/, 'lastIndex'); h(JSON, 'parse')",
        "110|110|110|000|000|111|000|110|111|110|000|110|110|110|110");
    check("let log = [], p = new Proxy({ a: 1 }, { getOwnPropertyDescriptor(t, k) { log.push(k); return Reflect.getOwnPropertyDescriptor(t, k) } }); r.push(one(p, 'a'), one(p, 'b'), log.length); h(Object.create(p), 'a'); r.push(log.length)", "111|000|6|000|6");
    check("for (let f of [() => has.call(null, 'a'), () => has.call(undefined, 'a'), () => Object.hasOwn(null, 'a'), () => en.call(undefined, 'a'), () => has.call(null, { toString() { throw new RangeError } })]) try { f(); r.push('no') } catch (e) { r.push(e.name) }", "TypeError|TypeError|TypeError|TypeError|RangeError");
}

/// `native.call` runs the native with no copy of the arguments.
#[test]
fn call_of_a_native() {
    check("let call = Function.prototype.call, max = Math.max; r.push(max.call(0, 1, 5, 3), max.call(), max.call(9), [].slice.call([1, 2, 3], 1), call.call(max, 0, 4, 2), call.call(call, max, 0, 7), call.call.call(max, 0, 8), call.call(function (a) { return this.x + a }, { x: 1 }, 2), call.apply(max, [0, 6]))", "5|-Infinity|-Infinity|2,3|4|7|8|3|6");
    check("let call = Function.prototype.call; for (let f of [() => call.call(), () => call.call(1), () => call.call(call), () => call.call({}), () => [].push.call(null, 1), () => Symbol.prototype.toString.call(1), () => Map.call({}), () => Date.prototype.getTime.call({})]) try { f(); r.push('no') } catch (e) { r.push(e.name) }", "TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError|TypeError");
    check("function F() { return [this === u, arguments.length, arguments[0]] } let u = {}, b = F.bind(u, 1), m = [].map; r.push(b.call(0, 2), m.call([1, 2], function (x) { return this.k * x }, { k: 3 }), m.call('ab', x => x + x), Array.call(null, 3).length, Object.call(null, 5) + 1, [3, 1, 2].sort.call([3, 1, 2], (a, b) => a - b), ''.replace.call('aba', /a/g, x => x + '!'), Function.prototype.toString.call(max = Math.max))", "true,2,1|3,6|aa,bb|3|6|1,2,3|a!ba!|function max() { [native code] }");
    check("let c = Function.prototype.call; try { c.apply(c, Array(100000).fill(c)) } catch (e) { r.push(e.name) } r.push(c.apply(c, Array(50001).fill(c).concat(Math.max, 0, 3, 4)))", "TypeError|4");
    // The native asks for a call of a script function, or throws after it did.
    check("let call = Function.prototype.call, o = { toString() { return 'script ' + arguments.length } }; r.push(Object.prototype.toLocaleString.call(o), call.call(Object.prototype.toLocaleString, o), call.call(call, function () { return this + arguments.length }, 7, 1, 2), (function () { return [].join.call(arguments, '-') })(1, 2)); let f = Function.prototype.call.bind(function (a) { return [this.v, a] }); r.push(f({ v: 1 }, 2), Reflect.apply.call(0, function () { return this.v }, { v: 4 }, [])); try { [].map.call([1], () => { throw new RangeError }) } catch (e) { r.push(e.name) } r.push(Object.prototype.toLocaleString.call(o))", "script 0|script 0|9|1-2|1,2|4|RangeError|script 0");
    check("let p = new Proxy(Math.max, { apply: (t, self, a) => a.length }); r.push(Function.prototype.call.call(p, 0, 1, 2), Reflect.apply(Function.prototype.call, Math.min, [0, 3, 2])); let n = 0; for (let i = 0; i < 20000; i++) n += Object.prototype.hasOwnProperty.call({ a: i, s: 'x' + i }, i % 2 ? 'a' : 'b'); r.push(n)", "2|2|10000");
}
