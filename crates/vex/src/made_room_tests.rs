//! `new` learns how many properties the objects of a prototype get, and a class field caches its add (`Shapes::made_root`,
//! `Realm::define_field_slow`). A script must see no difference, and one large object must not make the others wide.
use crate::script::load_with;

fn check(source: &str, expected: &str) {
    let host = "var r = [];";
    let mut vm = load_with(host, &format!("{{ {source} }}; r = r.join('|')")).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).unwrap_or_else(|_| panic!("throws: {source}"));
    assert_eq!(vm.global_text("r"), expected, "{source}");
}

#[test]
fn many_fields() {
    check("function P(i) { this.a = i; this.b = 1; this.c = 2; this.d = 3; this.e = 4; this.f = i * 2; this.g = 6; this.h = 7; this.i = 8; this.j = i + 1 } let all = []; for (let i = 0; i < 100; i++) all.push(new P(i)); let s = 0; for (let p of all) s += p.a + p.f + p.j; r.push(s, Object.keys(all[0]), Object.keys(all[99]), JSON.stringify(all[50]))", "19900|a,b,c,d,e,f,g,h,i,j|a,b,c,d,e,f,g,h,i,j|{\"a\":50,\"b\":1,\"c\":2,\"d\":3,\"e\":4,\"f\":100,\"g\":6,\"h\":7,\"i\":8,\"j\":51}");
    // More than a cell holds (30), and more than a tree shape holds (128).
    for n in [29, 30, 31, 40, 127, 128, 129, 200] {
        check(&format!("function P(n, k) {{ for (let i = 0; i < n; i++) this['k' + i] = i + k }} let all = []; for (let i = 0; i < 70; i++) all.push(new P({n}, i)); let ok = all.every((p, k) => Object.keys(p).length === {n} && Object.keys(p).every((q, i) => q === 'k' + i && p[q] === i + k)); all[69].last = 'x'; delete all[69].k3; r.push(ok, all[69].last, all[69].k3, all[69].k4)"), "true|x||73");
    }
}

#[test]
fn different_sizes() {
    check("function P(n) { for (let i = 0; i < n; i++) this['k' + i] = i } let s = 0; for (let i = 0; i < 300; i++) { let p = new P(i * 7 % 41); for (let k in p) s += p[k] } r.push(s)", "77316");
    // The first objects are small, and get more properties later.
    check("function P() { this.a = 1 } let all = []; for (let i = 0; i < 40; i++) all.push(new P()); for (let p of all) for (let i = 0; i < 12; i++) p['k' + i] = i; for (let i = 0; i < 100; i++) { let p = new P(); for (let j = 0; j < 12; j++) p['k' + j] = j; all.push(p) } r.push(all.every(p => Object.keys(p).length === 13 && p.a === 1 && p.k0 === 0 && p.k11 === 11))", "true");
    check("function P(i) { this.a = i; if (i % 2) { this.b = 1; this.c = 2; this.d = 3; this.e = 4; this.f = 5 } this.z = i } let s = ''; for (let i = 0; i < 40; i++) { let p = new P(i); s += Object.keys(p).length } r.push(s)", "2727272727272727272727272727272727272727");
}

#[test]
fn accessors_deletes_and_attributes() {
    check("function P(i) { this.a = i; this.b = 1; this.c = 2; Object.defineProperty(this, 'x', { get() { return this.a * 2 }, set(v) { this.a = v }, enumerable: true }); this.d = 3; this.e = 4; this.f = 5; delete this.b; this.g = 6 } let s = 0, p; for (let i = 0; i < 50; i++) { p = new P(i); p.x = i + 1; s += p.x } r.push(s, Object.keys(p), p.b)", "2550|a,c,x,d,e,f,g|");
    check("function P() { this.a = 1; this.b = 2; this.c = 3; this.d = 4; this.e = 5; this.f = 6; Object.freeze(this) } let p; for (let i = 0; i < 50; i++) { p = new P(); p.a = 9; p.g = 1 } r.push(p.a, 'g' in p, Object.isFrozen(p))", "1|false|true");
}

#[test]
fn class_fields() {
    check("class A { a = 1; b = 2; c = this.a + this.b; d = 4; e = 5; f = 6; g = 7 } let p; for (let i = 0; i < 40; i++) { p = new A(); p.h = i } r.push(JSON.stringify(p), Object.keys(new A()))", "{\"a\":1,\"b\":2,\"c\":3,\"d\":4,\"e\":5,\"f\":6,\"g\":7,\"h\":39}|a,b,c,d,e,f,g");
    // A field defines: a setter of a prototype does not run, and a read-only property of a prototype does not stop it.
    check("let log = 0; class B { set a(v) { log++ } get a() { return 'get' } } Object.defineProperty(B.prototype, 'b', { value: 1 }); class A extends B { a = 5; b = 6 } let p; for (let i = 0; i < 20; i++) p = new A(); r.push(p.a, p.b, log, Object.keys(p))", "5|6|0|a,b");
    // The same field in the class and in its base: the second one writes the first.
    check("class B { a = 1; b = 2 } class A extends B { b = 3; c = 4; a = 5 } let p; for (let i = 0; i < 20; i++) p = new A(); r.push(JSON.stringify(p), JSON.stringify(new B()))", "{\"a\":5,\"b\":3,\"c\":4}|{\"a\":1,\"b\":2}");
    // The base makes `a` read-only or an accessor: the field defines it again.
    check("class B { constructor() { Object.defineProperty(this, 'a', { value: 1, configurable: true }) } } class A extends B { a = 2 } let p; for (let i = 0; i < 20; i++) p = new A(); r.push(JSON.stringify(Object.getOwnPropertyDescriptor(p, 'a')))", "{\"value\":2,\"writable\":true,\"enumerable\":true,\"configurable\":true}");
    check("class B { constructor(i) { if (i % 3 == 0) Object.preventExtensions(this) } } class A extends B { a = 2; b = 3 } let s = ''; for (let i = 0; i < 12; i++) try { s += new A(i).b } catch (e) { s += e.name[0] } r.push(s)", "T33T33T33T33");
}

#[test]
fn fields_on_other_receivers() {
    check("let made = []; class B { constructor(o) { return o } } class A extends B { a = 1; b = 2 } let seen = []; let px = new Proxy({}, { defineProperty(t, k, d) { seen.push(k); return Reflect.defineProperty(t, k, d) } }); for (let i = 0; i < 6; i++) { made.push(new A({ z: i })); made.push(new A([1, 2])); made.push(new A(function () {})) } let q = new A(px); r.push(seen, q.a, q.b, JSON.stringify(made[15]), made[16].length, Object.keys(made[16]), Object.keys(made[17]))", "a,b|1|2|{\"z\":5,\"a\":1,\"b\":2}|2|0,1,a,b|a,b");
    check("class A extends Array { a = 1; b = 2; length2 = this.length } let p; for (let i = 0; i < 20; i++) { p = new A(1, 2, 3); p.push(4) } r.push(p.length, p.a, p.b, p.length2, p.join())", "4|1|2|3|1,2,3,4");
    check("class A extends Map { a = 1; b = 2; c = 3; d = 4; e = 5; f = 6 } let p; for (let i = 0; i < 20; i++) { p = new A([[1, i]]); p.g = i } r.push(p.get(1), p.size, Object.keys(p))", "19|1|a,b,c,d,e,f,g");
    // An object that is a prototype, so entries depend on its shape.
    check("class A { a = 1; b = 2 } let out = []; for (let i = 0; i < 12; i++) { class B { constructor(o) { return o } } class C extends B { m = i; n = i } let base = { z: 1 }, o = Object.create(base); let get = x => x.m; get(o); get(o); get(o); new C(base); out.push(get(o)) } r.push(out)", "0,1,2,3,4,5,6,7,8,9,10,11");
}

#[test]
fn prototypes_change() {
    check("function P() { this.a = 1; this.b = 2; this.c = 3; this.d = 4; this.e = 5; this.f = 6 } let p; for (let i = 0; i < 20; i++) p = new P(); let old = P.prototype; P.prototype = { hi: 'new' }; let q; for (let i = 0; i < 20; i++) q = new P(); r.push(p.hi, q.hi, q.f, p instanceof P, q instanceof P, Object.getPrototypeOf(p) === old)", "|new|6|false|true|true");
    check("class B { constructor() { this.t = new.target.name; this.a = 1; this.b = 2; this.c = 3; this.d = 4; this.e = 5 } } class A extends B { constructor() { super(); this.f = 6; this.g = 7 } } let p, q; for (let i = 0; i < 40; i++) { p = new B(); q = new A(); Object.setPrototypeOf(p, A.prototype) } r.push(p.t, q.t, p instanceof A, Object.keys(p).length, Object.keys(q).length, Reflect.construct(B, [], A).t)", "B|A|true|6|8|A");
    check("function P() { this.a = 1; this.b = 2; this.c = 3; this.d = 4; this.e = 5; this.f = 6 } let s = ''; for (let i = 0; i < 30; i++) { if (i == 15) Object.defineProperty(P.prototype, 'e', { set(v) { s += v }, get() { return 'p' }, configurable: true }); if (i == 20) delete P.prototype.e; let p = new P(); s += Object.keys(p).length } r.push(s)", "66666666666666655555555556666666666");
}

/// Collections between the objects free shapes and move no object. The id of a freed root goes to another shape.
#[test]
fn collections() {
    check("let keep = [], s = 0; for (let i = 0; i < 400; i++) { let P = function (k) { this.a = k; this.b = 1; this.c = 2; this.d = 3; this.e = 4; this.f = k; this.g = 5 }; for (let j = 0; j < 20; j++) { let p = new P(j); s += p.a + p.f; if (j == 19 && i % 50 == 0) keep.push(p) } let pad = []; for (let j = 0; j < 300; j++) pad.push({ j }) } r.push(s, keep.length, keep.every(p => p.f === 19 && Object.keys(p).join('') === 'abcdefg'))", "152000|8|true");
}

/// The bytes of 1,000 small objects do not depend on one large object of the same class, or on a few of them.
#[test]
fn a_large_object_does_not_make_the_others_wide() {
    let bytes = |big: &str| {
        let source = format!("function P(n) {{ for (let i = 0; i < n; i++) this['k' + i] = i }} var all = []; for (let i = 0; i < 1000; i++) all.push(new P({big} ? 30 : 5))");
        let mut vm = load_with("", &source).unwrap_or_else(|err| panic!("{err}"));
        vm.run_main(0).unwrap_or_else(|_| panic!("throws"));
        vm.collect_idle();
        vm.realm.heap.marked_bytes()
    };
    let (none, some) = (bytes("false"), bytes("i % 100 == 0"));
    assert!(some < none + 10 * 1_000, "{none} bytes with none, {some} with ten large objects");
}

/// `this` of a sloppy function: an object as it is, the global object for none, one wrapper for each call.
#[test]
fn the_receiver_of_a_sloppy_function() {
    check("function f() { return this } function g() { return this === this } var self = f(); let o = {}; r.push(f.call(o) === o, f.call(null) === self, typeof f.call(5), f.call('x') instanceof String, g.call(1), f.call(5) === f.call(5), typeof f.call(Symbol()), f.call(f) === f, (function () { return () => this }).call(7)().constructor === Number)", "true|true|object|true|true|false|object|true|true");
    check("function P(i) { this.a = i; this.b = this.a + 1 } P.prototype.sum = function () { return this.a + this.b }; let s = 0; for (let i = 0; i < 50; i++) s += new P(i).sum(); Number.prototype.twice = function () { return this * 2 }; for (let i = 0; i < 9; i++) s += i.twice(); r.push(s)", "2572");
}
