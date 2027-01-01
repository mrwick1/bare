//! `Object.prototype.toString` keeps its answers by shape. Each case changes something that an answer depends on, after the answer is kept.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let host = "var r = [], t = o => { let s = ''; for (let i = 0; i < 3; i++) { s = Object.prototype.toString.call(o); if (s != Object.prototype.toString.call(o)) r.push('differs') } r.push(s.slice(8, -1)) };";
    let mut vm = load_with(host, &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn every_kind_has_its_tag() {
    check("[undefined, null, 1, 1.5, 's', true, Symbol(), 1n, {}, [], () => 1, class {}, /x/, new Date(0), new Error, new TypeError].forEach(t)",
        "Undefined|Null|Number|Number|String|Boolean|Symbol|BigInt|Object|Array|Function|Function|RegExp|Date|Error|Error");
    check("[new Map, new Set, new WeakMap, Promise.resolve(), new Uint8Array(1), new Float64Array(1), new ArrayBuffer(1), new DataView(new ArrayBuffer(1)), Math, JSON, (function* () {})(), [][Symbol.iterator](), function* () {}, async () => 1, Object.create(null)].forEach(t); (function () { t(arguments) })(1)",
        "Map|Set|WeakMap|Promise|Uint8Array|Float64Array|ArrayBuffer|DataView|Math|JSON|Generator|Array Iterator|GeneratorFunction|AsyncFunction|Object|Arguments");
    check("[new Number(1), new String('s'), new Boolean(false), Object(Symbol()), Object(1n)].forEach(t)", "Number|String|Boolean|Symbol|BigInt");
}

/// Objects that share a prototype, and so a shape, but not a tag.
#[test]
fn the_same_shape_with_another_tag() {
    check("let p = {}; for (let o of [new Number(1), new String('s'), new Boolean(true), {}, [], () => 1, new Date(0), /x/, new Map, new Uint8Array(1)]) { Object.setPrototypeOf(o, p); t(o) }",
        "Number|String|Boolean|Object|Array|Function|Date|RegExp|Object|Object");
    check("function F() {} let make = (C, ...a) => t(Reflect.construct(C, a, F)); t(new F); make(Number, 1); make(Boolean, true); make(String, 's'); make(Number, 1); make(Date, 0); make(Map); make(Promise, () => 1); t(new F); let f = () => 1, g = Object.create(null); Object.setPrototypeOf(f, null); t(f); t(g)",
        "Object|Number|Boolean|String|Number|Date|Object|Object|Object|Function|Object");
    check("for (let P of [TypeError, RangeError]) { let o = Object.create(Error.prototype); for (let k of Reflect.ownKeys(P.prototype)) Object.defineProperty(o, k, Object.getOwnPropertyDescriptor(P.prototype, k)); t(o); t(P.prototype); t(o) }", "Error|Object|Error|Error|Object|Error");
    check("let o = Object.create(Error.prototype); t(o); t(TypeError.prototype); t(Error.prototype); t(new TypeError); t(TypeError.prototype)", "Error|Object|Object|Error|Object");
    check("t(new Proxy({}, {})); t(new Proxy([], {})); t(new Proxy(() => 1, {})); t(new Proxy({}, { get: (_, k) => k === Symbol.toStringTag ? 'P' : 0 })); let v = Proxy.revocable([], {}); v.revoke(); try { t(v.proxy) } catch (e) { r.push(e.name) }", "Object|Array|Function|P|TypeError");
}

#[test]
fn a_tag_that_comes_and_goes() {
    let k = "let K = Symbol.toStringTag;";
    check(&format!("{k} class A {{}} let a = new A; t(a); A.prototype[K] = 'One'; t(a); A.prototype[K] = 'Two'; t(a); A.prototype[K] = 5; t(a); delete A.prototype[K]; t(a)"), "Object|One|Two|Object|Object");
    check(&format!("{k} let o = {{ x: 1 }}; t(o); o[K] = 'Own'; t(o); t({{ x: 2 }}); o[K] = 'New'; t(o); delete o[K]; t(o)"), "Object|Own|Object|New|Object");
    check(&format!("{k} t({{}}); t([]); t('s'); t(1); t(true); Object.prototype[K] = 'All'; t({{}}); t([]); t('s'); t(1); t(true); t(null); t(undefined); delete Object.prototype[K]; t({{}}); t('s')"), "Object|Array|String|Number|Boolean|All|All|All|All|All|Null|Undefined|Object|String");
    check(&format!("{k} let n = 0; class G {{ get [K]() {{ return 'g' + n++ }} }} t2 = o => r.push(Object.prototype.toString.call(o)); let g = new G; t2(g); t2(g); t2(g)"), "[object g0]|[object g1]|[object g2]");
    check(&format!("{k} class A {{}} let a = new A; A.prototype[K] = 'v'; t(a); let n = 0; Object.defineProperty(A.prototype, K, {{ get: () => 'got' }}); t(a)"), "v|got");
    check(&format!("{k} let a = {{}}, p = {{ [K]: 'P' }}; t(a); Object.setPrototypeOf(a, p); t(a); Object.setPrototypeOf(p, {{}}); delete p[K]; t(a); Object.setPrototypeOf(p, Error.prototype); t(a); Object.setPrototypeOf(a, null); t(a)"), "Object|P|Object|Error|Object");
}

/// Many shapes share the places of the kept answers, and collections run between the calls.
#[test]
fn many_shapes_and_collections() {
    check("let os = []; for (let i = 0; i < 300; i++) { let o = i % 3 ? {} : Object.create({ [Symbol.toStringTag]: 'T' + i }); o['k' + i] = i; os.push(o) } let bad = 0; for (let n = 0; n < 40; n++) { let junk = []; for (let i = 0; i < 5000; i++) junk.push({ i, s: 'x' + i }); os.forEach((o, i) => { if (Object.prototype.toString.call(o) !== '[object ' + (i % 3 ? 'Object' : 'T' + i) + ']') bad++ }) } r.push(bad)", "0");
}
