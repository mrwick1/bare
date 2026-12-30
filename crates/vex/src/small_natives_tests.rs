//! Short ways for calls that pages make often: `f.apply`, `parseInt`, `toString(radix)`, `instanceof`, `x | 0`. Each case runs where a script
//! can see a difference.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let host = "var r = [];";
    let mut vm = load_with(host, &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn argument_lists() {
    check("function f() { return arguments.length + ':' + Array.prototype.join.call(arguments, '') } function g() { return f.apply(null, arguments) } r.push(f.apply(0, []), f.apply(0, [1, 2, 3]), f.apply(0, [1, , 3]), g(4, 5), g(), f.apply(0, { length: 2, 0: 'a', 1: 'b' }), f.apply(0, 'x'.split('')), Reflect.apply(f, 0, [7, 8]), f.apply(0, new Uint8Array([5, 6])))", "0:|3:123|3:13|2:45|0:|2:ab|1:x|2:78|2:56");
    check("function f() { return arguments.length + ':' + Array.prototype.join.call(arguments, '') } function g() { arguments.length = 1; return f.apply(null, arguments) } function h() { arguments.length = 3; return f.apply(null, arguments) } function k() { Object.defineProperty(arguments, 0, { get() { return 'got' } }); return f.apply(0, arguments) } r.push(g(1, 2), h(1, 2), k(1, 2))", "1:1|3:12|2:got2");
    check("function f() { return arguments.length + ':' + Array.prototype.join.call(arguments, '') } Array.prototype[1] = 'p'; let a = [1, , 3]; let x = f.apply(0, a); let b = [1]; b.length = 2; let y = f.apply(0, b); delete Array.prototype[1]; r.push(x, y); let c = [1, 2]; Object.defineProperty(c, 1, { get() { c[0] = 9; return 'g' } }); r.push(f.apply(0, c)); let o = { get length() { q.length = 0; return 2 }, 0: 5, 1: 6 }, q = [1]; r.push(f.apply(0, o))", "3:1p3|2:1p|2:1g|2:56");
    check("r.push(String.fromCharCode.apply(null, [104, 105, 65536 + 33, -1 & 65535 & 63, 46.9, '47']), String.fromCharCode(65601, -65471, 4294967362, NaN, 1e20).length, Math.max.apply(null, [3, 9, 2]))", "hi!?./|5|9");
}

#[test]
fn numbers_to_integers() {
    check("let v = [0, -0, 1.9, -1.9, 2147483648, -2147483649, 4294967295, 4294967296.5, -4294967297, 1e10, -1e10, 9007199254740993, 2 ** 62 + 2 ** 12, 2 ** 63, -(2 ** 63), 2 ** 63 + 2 ** 11, 2 ** 64 + 2 ** 12, -(2 ** 64) - 2 ** 12, 2 ** 80 + 2 ** 28, 2 ** 84, 1e300, NaN, Infinity, -Infinity]; for (let x of v) r.push(x | 0)", "0|0|1|-1|-2147483648|2147483647|-1|0|-1|1410065408|-1410065408|0|4096|0|0|2048|4096|-4096|268435456|0|0|0|0|0");
}

#[test]
fn parse_int_of_numbers() {
    check("for (let x of [0, -0, 5, -7, 2.9, -2.9, 0.5, -0.5, 1e-6, 9.9e-7, 5e-324, 1e21, 1.5e21, 999999999999999900000, 123456789012, NaN, Infinity]) { let p = parseInt(x); r.push(Object.is(p, -0) ? '-0' : p) }", "0|0|5|-7|2|-2|0|-0|0|9|5|1|1|999999999999999900000|123456789012|NaN|NaN");
    check("r.push(parseInt(10, 2), parseInt(10, 10), parseInt(10, undefined), parseInt(10, 0), parseInt(10, 16), parseInt(10, 1), parseInt('12px'), parseInt(' -0x1f'), parseInt(null), parseInt(15.9, 10), parseInt(1e21, 10), parseInt(new Number(8.5)))", "2|10|10|10|16|NaN|12|-31|NaN|15|1|8");
}

#[test]
fn radix_text() {
    check("for (let x of [0, -0, 1, 255, -255, 35, 36, 4294967296, 9007199254740991, -9007199254740991]) r.push(x.toString(16), x.toString(2), x.toString(36))", "0|0|0|0|0|0|1|1|1|ff|11111111|73|-ff|-11111111|-73|23|100011|z|24|100100|10|100000000|100000000000000000000000000000000|1z141z4|1fffffffffffff|11111111111111111111111111111111111111111111111111111|2gosa7pa2gv|-1fffffffffffff|-11111111111111111111111111111111111111111111111111111|-2gosa7pa2gv");
    check("r.push((0.5).toString(2), (-0.75).toString(2), (255.5).toString(16), (2 ** 53).toString(2), (NaN).toString(16), (-Infinity).toString(2), (2 ** 60).toString(16))", "0.1|-0.11|ff.8|100000000000000000000000000000000000000000000000000000|NaN|-Infinity|1000000000000000");
}

#[test]
fn instances() {
    check("class A {} class B extends A {} function F() {} let b = new B(), f = new F(), n = 0; for (let i = 0; i < 9; i++) n += (b instanceof A) + (b instanceof B) + (f instanceof F) * 10 + (f instanceof A) * 100 + (5 instanceof A) * 100; r.push(n, b instanceof Object, f.constructor === F)", "108|true|true");
    // The answer changes when a function, a class or its base gets its own `Symbol.hasInstance`.
    check("class A {} class B extends A {} let b = new B(), s = ''; for (let i = 0; i < 12; i++) { s += +(b instanceof B); if (i == 3) Object.defineProperty(B, Symbol.hasInstance, { value: () => false, configurable: true }); if (i == 6) delete B[Symbol.hasInstance]; if (i == 8) Object.defineProperty(A, Symbol.hasInstance, { value: () => false }) } r.push(s)", "111100011000");
    check("function F() {} let f = new F(), s = ''; for (let i = 0; i < 12; i++) { s += +(f instanceof F); if (i == 3) F.prototype = {}; if (i == 5) Object.setPrototypeOf(f, F.prototype); if (i == 8) Object.setPrototypeOf(F, { [Symbol.hasInstance]: () => 0 }) } r.push(s)", "111100111000");
    check("class A { static [Symbol.hasInstance](x) { return x === 1 } } class C {} let g = C.bind(null); for (let i = 0; i < 3; i++) r.push(1 instanceof A, new A() instanceof A, new C() instanceof g); for (let bad of [5, {}, () => 1, undefined]) try { r.push({} instanceof bad) } catch (e) { r.push(e.name) } let p = new Proxy(C, {}); r.push(new C() instanceof p)", "true|false|true|true|false|true|true|false|true|TypeError|TypeError|TypeError|TypeError|true");
}
