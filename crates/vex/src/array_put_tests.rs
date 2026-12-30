//! The array methods write their results with `Op::ArrayPut`, `for-in` steps in the main loop, and `Object.keys` reads the shape. Each case
//! runs where a script can see a difference.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let host = "var r = [];";
    let mut vm = load_with(host, &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn results_are_own_data() {
    check("let hit = 0; Object.defineProperty(Array.prototype, 1, { set(v) { hit++ }, get() { return 'p' }, configurable: true }); let m = [1, 2, 3].map(x => x * 2), f = [1, 2, 3].filter(x => x > 1), s = [3, 1, 2].toSorted((a, b) => a - b), t = [3, 1, 2].sort((a, b) => a - b), l = [[1], [2, 3]].flat(); let q = m[1] + '' + f[1] + s[1] + t[1] + l[1]; delete Array.prototype[1]; r.push(q, hit, m, f, s, t, l, Object.keys(m))", "43222|0|2,4,6|2,3|1,2,3|1,2,3|1,2,3|0,1,2");
    check("let a = [1, , 3, , ], m = a.map(x => x + 1); r.push(m.length, 1 in m, 3 in m, m[2], a.filter(() => true).length, [, , ].map(x => 1).length, a.flatMap(x => [x, x]).length)", "4|false|false|4|2|2|4");
    check("for (let n of [0, 1, 3, 4, 5, 63, 1023, 1024, 1025, 3000]) { let a = Array.from({ length: n }, (_, i) => i), m = a.map((x, i, b) => b === a ? x + i : -1), f = a.filter(x => x % 3 == 0); r.push(m.length + ':' + m.reduce((p, q) => p + q, 0) + ':' + f.length) }", "0:0:0|1:0:1|3:6:1|4:12:2|5:20:2|63:3906:21|1023:1045506:341|1024:1047552:342|1025:1049600:342|3000:8997000:1000");
}

#[test]
fn callbacks_that_change_the_list() {
    check("let a = [1, 2, 3, 4]; r.push(a.map((x, i) => { if (i == 0) a.length = 2; return x }).length, a.length); let b = [1, 2, 3]; r.push(b.map((x, i) => { b.push(9); return x }), b.length); let c = [1, 2, 3, 4]; r.push(c.filter((x, i) => { if (i == 0) delete c[2]; return true }))", "4|2|1,2,3|6|1,2,4");
    // A result that the callback can reach, frozen or with a setter in the way.
    check("let made; class L extends Array { constructor(n) { super(n); made = this } } let l = L.from([1, 2, 3]); r.push(l.map(x => x + 1) instanceof L); for (let f of [() => Object.freeze(made), () => Object.preventExtensions(made), () => { made.length = 0 }, () => { made[1] = 'mine' }, () => Object.defineProperty(made, 1, { get() { return 'g' }, configurable: true }), () => Object.defineProperty(made, 1, { value: 5 })]) try { r.push(Array.from(l.map((x, i) => { if (i == 0) f(); return x * 2 }))) } catch (e) { r.push(e.name) }", "true|TypeError|TypeError|2,4,6|2,4,6|2,4,6|TypeError");
    check("class S { constructor(n) { this.n = n } } let a = [5, 6]; a.constructor = { [Symbol.species]: S }; let m = a.map(x => x + 1), f = a.filter(x => x > 5); r.push(JSON.stringify(m), JSON.stringify(f)); a.constructor = { [Symbol.species]: function () { return new Proxy([], { defineProperty(t, k, d) { r.push('def ' + k + ' ' + d.value); return Reflect.defineProperty(t, k, d) } }) } }; a.map(x => x)", "{\"0\":6,\"1\":7,\"n\":2}|{\"0\":6,\"n\":0}|def 0 5|def 1 6");
    check("r.push(Array.prototype.map.call({ length: 3, 0: 'a', 2: 'c' }, x => x + x), Array.prototype.map.call('abc', x => x + x), Array.prototype.filter.call(new Uint8Array([1, 2, 3]), x => x > 1), (function () { return Array.prototype.map.call(arguments, x => -x) })(1, 2)); try { Array.prototype.map.call({ length: 2 ** 32 }, x => x) } catch (e) { r.push(e.name) }", "aa,,cc|aa,bb,cc|2,3|-1,-2|RangeError");
}

#[test]
fn sorts() {
    check("let a = []; for (let i = 0; i < 500; i++) a.push({ k: i * 7919 % 97, i }); a.sort((x, y) => x.k - y.k); let ok = true; for (let i = 1; i < 500; i++) ok &&= a[i - 1].k < a[i].k || a[i - 1].k == a[i].k && a[i - 1].i < a[i].i; r.push(ok, [3, , undefined, 1].sort((x, y) => x - y).length, 3 in [3, , undefined, 1].sort(), [5, 1, 4].sort())", "true|4|false|1,4,5");
}

#[test]
fn for_in_steps() {
    check("function f(o, g) { let s = ''; for (let k in o) { s += k; g && g(o, k) } return s } class P { constructor() { this.x = 1; this.y = 2 } m() {} } let q = new P(); q[Symbol()] = 1; Object.defineProperty(q, 'h', { value: 1 }); q.z = 3; r.push(f(q), f({ a: 1, b: 2, c: 3 }, (o, k) => { if (k == 'a') delete o.b }), f({ a: 1, b: 2 }, (o, k) => { o[k + 1] = 1 }), f({}))", "xyz|ac|ab|");
    check("function f(o) { let s = ''; for (let k in o) { for (let j in o) { if (j == 'b') break; s += k + j } } return s } let c = Object.create({ inherited: 1 }); c.own = 1; r.push(f({ a: 1, b: 2, c: 3 })); let s = ''; for (let k in c) s += k; for (let k in 'ab') s += k; for (let k in [7, 8]) s += k; for (let k in null) s += k; for (var k in { 2: 1, 1: 1, b: 1, a: 1 }) s += k; r.push(s, k)", "aabaca|owninherited010112ba|a");
}

#[test]
fn keys_of_objects() {
    check("let o = { b: 1, a: 2, [Symbol()]: 3 }; Object.defineProperty(o, 'h', { value: 1 }); r.push(Object.keys(o), Object.keys({ x: 1, 3: 1, 1: 1 }), Object.keys({}), Object.keys('ab'), Object.keys(Object('ab')), Object.keys([4, , 5]), Object.keys(new Uint8Array(2)), Object.keys(function () {}), Object.keys(class { static s = 1 }), Object.keys(new Map([[1, 2]]))); let d = {}; for (let i = 0; i < 200; i++) d['k' + i] = i; delete d.k5; r.push(Object.keys(d).length, Object.keys(d)[5]); let e = new Error('x'); e.code = 1; r.push(Object.keys(e), Object.entries({ q: 1, p: 2 }), Object.values({ q: 1, p: 2 }))", "b,a|1,3,x||0,1|0,1|0,2|0,1||s||199|k6|code|q,1,p,2|1,2");
}
