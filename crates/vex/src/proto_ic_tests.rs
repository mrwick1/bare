// Tests of the prototype entries of the feedback records (`interp_rt.rs`, `docs/internal/design-js2-proto-ic.md`): a read of a data property that a
// prototype holds. Each case warms a read site, changes the chain in one way, and reads again. `check` runs each case normally and
// under constant collection, so a stale holder would show as a wrong value or a crash.
use super::*;
use crate::heap::Trigger;

/// Run `src`, then read the global `name` as text.
fn ev(src: &str, name: &str) -> String {
    match run(src) {
        Ok(mut vm) => vm.global_text(name),
        Err(e) => panic!("{e}\n--- source:\n{src}"),
    }
}

/// The same under constant collection (a tiny trigger: nearly every op that allocates collects first).
fn ev_gc(src: &str, name: &str) -> String {
    let mut vm = load(src).unwrap_or_else(|e| panic!("{e}\n--- source:\n{src}"));
    let k = if cfg!(miri) { 4 << 10 } else { 1 << 10 };
    vm.realm.heap.set_trigger(Trigger { min: k, slack: k });
    if let Err(e) = vm.run_main(0) {
        panic!("uncaught {e:?}\n--- source:\n{src}");
    }
    vm.global_text(name)
}

fn check(cases: &[(&str, &str)]) {
    for (src, want) in cases {
        assert_eq!(ev(src, "r"), *want, "{src}");
        assert_eq!(ev_gc(src, "r"), *want, "under collection: {src}");
    }
}

/// Prototype entries that the feedback of a finished script holds.
fn entries(src: &str) -> usize {
    run(src).unwrap().fbs.iter().flatten().map(|f| f.protos.len()).sum()
}

#[test]
fn a_method_on_a_prototype_gets_an_entry_at_any_depth() {
    let one = "class A { m() { return 1; } } var o = new A(); var r = 0; for (var i = 0; i < 50; i++) r += o.m();";
    let two = "class A { m() { return 1; } } class B extends A {} var o = new B(); var r = 0; for (var i = 0; i < 50; i++) r += o.m();";
    let three = "class A { m() { return 1; } } class B extends A {} class C extends B {} var o = new C(); var r = 0; for (var i = 0; i < 50; i++) r += o.m();";
    for src in [one, two, three] {
        assert!(entries(src) > 0, "{src}");
    }
    check(&[(one, "50"), (two, "50"), (three, "50")]);
}

#[test]
fn a_value_that_a_prototype_holds_is_read_each_time() {
    check(&[
        ("var P = {v: 1}; var o = Object.create(P); function rd(x) { return x.v; } var r = ''; for (var i = 0; i < 6; i++) { r += rd(o); P.v = i; }", "101234"),
        // The value of a data property in an overflow record (a prototype with many properties).
        ("var P = {}; for (var i = 0; i < 40; i++) P['k' + i] = i; var o = Object.create(P); function rd(x) { return x.k39; } var r = 0; for (var i = 0; i < 5; i++) { r += rd(o); P.k39 = 1; }", "43"),
    ]);
}

#[test]
fn an_own_property_of_the_receiver_hides_the_cached_one() {
    check(&[
        ("class A { m() { return 'A'; } } var o = new A(); var p = new A(); function f(x) { return x.m(); } var r = ''; for (var i = 0; i < 4; i++) r += f(o); o.m = function () { return 'own'; }; r += f(o) + f(p);", "AAAAownA"),
    ]);
}

#[test]
fn a_shadow_on_an_intermediate_object_wins() {
    check(&[
        ("class A { m() { return 'A'; } } class B extends A {} class C extends B {} var o = new C(); function f(x) { return x.m(); } var r = ''; for (var i = 0; i < 4; i++) r += f(o); B.prototype.m = function () { return 'B'; }; r += f(o); delete B.prototype.m; r += f(o);", "AAAABA"),
        // The same with a dictionary-mode intermediate (a middle key was deleted first).
        ("class A { m() { return 'A'; } } class B extends A { x() {} y() {} } class C extends B {} var o = new C(); delete B.prototype.x; function f(x) { return x.m(); } var r = ''; for (var i = 0; i < 4; i++) r += f(o); B.prototype.m = function () { return 'B'; }; r += f(o); delete B.prototype.m; r += f(o);", "AAAABA"),
    ]);
}

#[test]
fn a_change_of_the_holder_is_seen() {
    check(&[
        // The holder gets another value, loses the key, gets it back as an accessor, and as a data property again.
        ("class A { m() { return 1; } } var o = new A(); function f(x) { return typeof x.m; } var r = ''; for (var i = 0; i < 4; i++) r += f(o)[0]; A.prototype.m = 5; r += f(o)[0]; delete A.prototype.m; r += f(o)[0]; Object.defineProperty(A.prototype, 'm', { get() { return 'g'; }, configurable: true }); r += f(o)[0]; Object.defineProperty(A.prototype, 'm', { value: 2, configurable: true }); r += f(o)[0];", "ffffnusn"),
        ("class A { m() { return 1; } } var o = new A(); function f(x) { return x.m; } var r = 0; for (var i = 0; i < 4; i++) f(o); Object.defineProperty(A.prototype, 'm', { value: 7, writable: false }); r = f(o);", "7"),
        // A holder with many properties grows its overflow record after the entry was made.
        ("var P = {a: 1}; var o = Object.create(P); function f(x) { return x.a; } var r = ''; for (var i = 0; i < 4; i++) r += f(o); for (var i = 0; i < 60; i++) P['p' + i] = i; r += f(o); P.a = 2; r += f(o);", "111112"),
    ]);
}

#[test]
fn a_new_prototype_anywhere_in_the_chain_is_seen() {
    check(&[
        ("class A { m() { return 'A'; } } class Z { m() { return 'Z'; } } class B extends A {} var o = new B(); function f(x) { return x.m(); } var r = ''; for (var i = 0; i < 4; i++) r += f(o); Object.setPrototypeOf(B.prototype, Z.prototype); r += f(o); B.prototype.__proto__ = A.prototype; r += f(o);", "AAAAZA"),
        ("class A { m() { return 'A'; } } class Z { m() { return 'Z'; } } var o = new A(); var p = new A(); function f(x) { return x.m(); } var r = ''; for (var i = 0; i < 4; i++) r += f(o); Object.setPrototypeOf(o, Z.prototype); r += f(o) + f(p); o.__proto__ = null; r += typeof o.m;", "AAAAZAundefined"),
        // The holder's own prototype is changed, the key stays.
        ("var A = {m: 1}; var B = Object.create(A); var o = Object.create(B); function f(x) { return x.m; } var r = ''; for (var i = 0; i < 4; i++) r += f(o); Object.setPrototypeOf(B, {m: 2}); r += f(o); Object.setPrototypeOf(B, null); r += f(o);", "11112undefined"),
    ]);
}

#[test]
fn an_add_by_a_cached_entry_cannot_skip_the_epoch() {
    // `add` runs on plain objects first, so its site has an add entry for the shape of `{}`. `P` is a plain `{}` too, and a cached read
    // through it made it a prototype. The add on `P` must shadow `Object.prototype.k` for the child.
    check(&[
        ("Object.prototype.k = 0; var P = {}; var child = Object.create(P); function rd(x) { return x.k; } function add(o) { o.k = 7; } var r = ''; for (var i = 0; i < 4; i++) r += rd(child); for (var i = 0; i < 4; i++) add({}); add(P); r += rd(child);", "00007"),
    ]);
}

#[test]
fn a_site_with_several_receivers_keeps_each_entry() {
    check(&[
        ("class A { m() { return 1; } } class B { m() { return 2; } } class C { m() { return 3; } } class D { m() { return 4; } } function f(x) { return x.m(); } var xs = [new A(), new B(), new C(), new D()]; var r = 0; for (var i = 0; i < 40; i++) r += f(xs[i % 4]);", "100"),
        // A fifth receiver shape: the site becomes megamorphic and stays right.
        ("class A { m() { return 1; } } class B { m() { return 2; } } class C { m() { return 3; } } class D { m() { return 4; } } class E { m() { return 5; } } function f(x) { return x.m(); } var xs = [new A(), new B(), new C(), new D(), new E()]; var r = 0; for (var i = 0; i < 50; i++) r += f(xs[i % 5]);", "150"),
        // An own property and a prototype property at one site.
        ("class A { m() { return 1; } } var a = new A(); var b = {m() { return 2; }}; function f(x) { return x.m(); } var r = 0; for (var i = 0; i < 20; i++) r += f(i % 2 ? a : b);", "30"),
    ]);
}

#[test]
fn a_site_that_is_made_stale_over_and_over_goes_megamorphic_and_stays_right() {
    check(&[
        ("var P = {v: 0}; var o = Object.create(P); function rd(x) { return x.v; } var r = 0; for (var i = 0; i < 100; i++) { P['x' + i] = i; P.v = i; r += rd(o); }", "4950"),
        ("var P = {v: 1}; var o = Object.create(P); function rd(x) { return x.v; } var r = 0; for (var i = 0; i < 100; i++) { delete P.v; P.v = 2; r += rd(o); }", "200"),
    ]);
}

#[test]
fn prototypes_that_die_are_not_read_from_the_cache() {
    // One site reads a method of a class made in each turn: the old holders are garbage by the time the next turn warms the site.
    check(&[
        ("function mk(i) { return class { m() { return i; } }; } function f(x) { return x.m(); } var r = 0; for (var i = 0; i < 300; i++) { var C = mk(i); var o = new C(); r += f(o) + f(o) + f(o); }", "134550"),
        ("function mk(i) { var P = {v: i}; return Object.create(Object.create(P)); } function f(x) { return x.v; } var r = 0; for (var i = 0; i < 300; i++) { var o = mk(i); r += f(o) + f(o) + f(o); }", "134550"),
    ]);
}

#[test]
fn a_collection_drops_the_entries() {
    let mut vm = load("class A { m() { return 1; } } var o = new A(); var r = 0; for (var i = 0; i < 20; i++) r += o.m();").unwrap();
    vm.run_main(0).unwrap();
    assert!(vm.fbs.iter().flatten().map(|f| f.protos.len()).sum::<usize>() > 0);
    let before = vm.realm.shapes.proto_epoch();
    let Vm { realm, fbs, .. } = &mut vm;
    realm.collect(fbs, |_| {});
    assert!(vm.realm.shapes.proto_epoch() > before);
}

#[test]
fn strings_numbers_and_booleans_read_their_prototypes() {
    check(&[
        ("function f(s) { return s.slice(1, 3); } var r = ''; for (var i = 0; i < 5; i++) r += f('abcd'); String.prototype.slice = function () { return 'S'; }; r += f('abcd');", "bcbcbcbcbcS"),
        ("function f(n) { return n.toString(); } var r = ''; for (var i = 0; i < 4; i++) r += f(5) + ','; Number.prototype.toString = function () { return 'N'; }; r += f(2);", "5,5,5,5,N"),
        ("Object.prototype.zz = 'z'; function f(x) { return x.zz; } var r = ''; for (var i = 0; i < 4; i++) r += f('a') + f(1) + f(true); delete Object.prototype.zz; r += typeof f('a');", "zzzzzzzzzzzzundefined"),
        // `length` of a string is not a prototype property.
        ("function f(s) { return s.length; } var r = ''; for (var i = 0; i < 4; i++) r += f('abc') + ',' + f('de') + ','; ", "3,2,3,2,3,2,3,2,"),
        // A string that has the method both as own wrapper property and ... a wrapper object does not use the entry of the primitive.
        ("function f(s) { return s.slice(0, 1); } var r = ''; for (var i = 0; i < 4; i++) r += f('xy') + f(new String('zw'));", "xzxzxzxz"),
    ]);
}

#[test]
fn a_getter_on_a_prototype_is_called_each_time() {
    check(&[
        ("var n = 0; class A { get c() { return ++n; } } var o = new A(); var r = ''; for (var i = 0; i < 5; i++) r += o.c;", "12345"),
    ]);
}

#[test]
fn functions_arrays_and_wrappers_keep_their_own_properties() {
    check(&[
        ("function g(a, b) {} function f(x) { return x.length + ':' + x.name; } var r = ''; for (var i = 0; i < 4; i++) r += f(g) + ','; r += f(Math.max);", "2:g,2:g,2:g,2:g,2:max"),
        ("function f(x) { return typeof x.call + typeof x.apply + typeof x.prototype; } function g() {} var r = ''; for (var i = 0; i < 4; i++) r += f(g) + ','; r += f(function () {});", "functionfunctionobject,functionfunctionobject,functionfunctionobject,functionfunctionobject,functionfunctionobject"),
        ("function f(x) { return x.length; } var r = ''; for (var i = 0; i < 4; i++) r += f([1, 2, 3]) + ',' + f([]) + ',' + f(new String('ab')) + ';'; ", "3,0,2;3,0,2;3,0,2;3,0,2;"),
        ("function f(x) { return x.push; } var a = []; var r = ''; for (var i = 0; i < 4; i++) r += typeof f(a); a.push = 1; r += typeof f(a); delete a.push; r += typeof f(a);", "functionfunctionfunctionfunctionnumberfunction"),
        ("function f(x) { return x.constructor === Array; } var r = ''; for (var i = 0; i < 4; i++) r += f([]); Array.prototype.constructor = Object; r += f([]);", "truetruetruetruefalse"),
    ]);
}

#[test]
fn a_class_with_static_inheritance_and_super_reads_the_right_holder() {
    check(&[
        ("class A { static s() { return 'sA'; } } class B extends A {} function f() { return B.s(); } var r = ''; for (var i = 0; i < 4; i++) r += f(); B.s = function () { return 'sB'; }; r += f(); delete B.s; r += f();", "sAsAsAsAsBsA"),
        ("class A { m() { return 1; } } class B extends A { m() { return super.m() + 1; } } var o = new B(); var r = 0; for (var i = 0; i < 5; i++) r += o.m();", "10"),
    ]);
}

#[test]
fn a_getter_is_found_from_an_entry_and_follows_each_change() {
    let warm = "function rd(x) { return x.g; } var r = ''; function t(x) { for (var i = 0; i < 4; i++) rd(x); r += rd(x) + ' '; }";
    let own = "var o = {n: 1, get g() { return this.n; }}; for (var r = 0, i = 0; i < 50; i++) r += o.g;";
    let far = "class A { get g() { return 1; } } class B extends A {} class C extends B {} var o = new C(); for (var r = 0, i = 0; i < 50; i++) r += o.g;";
    for src in [own, far] {
        assert!(entries(src) > 0, "{src}");
    }
    let with = |s: &str| format!("{warm}{s}");
    let cases = [
        // Another getter, no getter, a data property, a deleted one, a nearer one.
        with("class A { get g() { return 1; } } class B extends A {} var o = new B(); t(o); Object.defineProperty(A.prototype, 'g', {get() { return 2; }}); t(o); Object.defineProperty(A.prototype, 'g', {get: undefined, set(v) {}}); t(o); Object.defineProperty(A.prototype, 'g', {value: 3}); t(o); delete A.prototype.g; t(o); Object.defineProperty(B.prototype, 'g', {get() { return 4; }, configurable: true}); t(o); Object.setPrototypeOf(B.prototype, {}); t(o); Object.setPrototypeOf(o, null); t(o)"),
        // Own accessors: two objects of one shape have their own getters.
        with("function mk(v) { var x = {}; Object.defineProperty(x, 'g', {get: function () { return v; }, configurable: true}); return x; } var a = mk(1), b = mk(2); t(a); t(b); t(a); Object.defineProperty(a, 'g', {value: 5, configurable: true}); t(a); t(b); delete b.g; t(b); t(mk(6))"),
        // The receiver is `this`, and a throw leaves the site right.
        with("class A { constructor(n) { this.n = n; } get g() { if (this.n > 8) throw 'E'; return this.n; } } var a = new A(1), b = new A(9); t(a); try { t(b); } catch (e) { r += e + ' '; } t(a); t(Object.create(a))"),
        // A primitive receiver, and more shapes than a site holds.
        with("Object.defineProperty(Number.prototype, 'g', {get() { 'use strict'; return typeof this + this; }}); Object.defineProperty(String.prototype, 'g', {get() { 'use strict'; return this + '!'; }}); t(5); t('s'); class A { get g() { return this.k; } } for (var k = 0; k < 7; k++) { var o = new A(); o['p' + k] = 1; o.k = k; t(o); }"),
    ];
    let want = ["1 2 undefined 3 undefined 4 4 undefined ", "1 2 1 5 2 undefined 6 ", "1 E 1 1 ", "number5 s! 0 1 2 3 4 5 6 "];
    let all: Vec<(&str, &str)> = cases.iter().map(|c| c.as_str()).zip(want).chain([(own, "50"), (far, "50")]).collect();
    check(&all);
}

#[test]
fn a_setter_is_found_from_an_entry_and_follows_each_change() {
    let warm = "function w(x, v) { x.g = v; } var r = ''; function t(x, v) { for (var i = 0; i < 4; i++) w(x, v); r += ' '; }";
    let own = "var r = 0, o = {set g(v) { r += v; }}; for (var i = 0; i < 50; i++) o.g = 1;";
    let far = "class A { set g(v) { r += v; } } class B extends A {} var r = 0, o = new B(); for (var i = 0; i < 50; i++) o.g = 1;";
    for src in [own, far] {
        assert!(entries(src) > 0, "{src}");
    }
    // The texts are those of Chrome.
    let cases = [
        // Another setter, no setter, a value, a nearer setter, another prototype.
        ("class A { set g(v) { r += 'a' + v; } } class B extends A {} var o = new B(); t(o, 1); Object.defineProperty(A.prototype, 'g', {set(v) { r += 'b' + v; }}); t(o, 2); Object.defineProperty(A.prototype, 'g', {set: undefined, get() { return 1; }}); t(o, 3); Object.defineProperty(A.prototype, 'g', {value: 3, writable: false}); t(o, 4); delete A.prototype.g; Object.defineProperty(B.prototype, 'g', {set(v) { r += 'c' + v; }, configurable: true}); t(o, 5); Object.setPrototypeOf(o, A.prototype); t(o, 6); r += o.g", "a1a1a1a1 b2b2b2b2   c5c5c5c5  6"),
        // Own setters: objects of one shape have their own. Then a value.
        ("function mk(n) { var x = {}; Object.defineProperty(x, 'g', {set: function (v) { r += n + v; }, get() { return 7; }, configurable: true}); return x; } var a = mk('x'), b = mk('y'); t(a, 1); t(b, 2); t(a, 3); Object.defineProperty(a, 'g', {value: 5, configurable: true, writable: true}); t(a, 4); r += a.g; t(b, 5); delete b.g; t(b, 6); r += b.g; t(mk('z'), 7)", "x1x1x1x1 y2y2y2y2 x3x3x3x3  4y5y5y5y5  6z7z7z7z7 "),
        // The receiver is `this`. A throw. A read and a write at one place. An own value hides the setter.
        ("class A { constructor(n) { this.n = n; } set g(v) { if (this.n === 99) throw 'E'; this.n += v; } get g() { return this.n; } } var a = new A(1), b = new A(99); t(a, 1); try { t(b, 1); } catch (e) { r += e; } for (var i = 0; i < 6; i++) { a.g += 1; a.g++; } r += a.n; var h = Object.create(a, {g: {value: 1, writable: true}}); t(h, 2); r += h.g + ' ' + a.g", " E24575 2 24575"),
        // More shapes than a site holds, strict code with no setter, a function, a prototype that changes in the loop.
        ("class A { set g(v) { r += this.k + v; } } for (var k = 0; k < 7; k++) { var o = new A(); o['p' + k] = 1; o.k = k; t(o, 'm'); } class R { get g() { return 1; } } (function () { 'use strict'; var x = new R(); for (var i = 0; i < 4; i++) try { x.g = 1; } catch (e) { r += e.name[0]; } })(); class F { static set g(v) { r += 'f' + v; } } class G extends F {} t(G, 1); var P = {set g(v) { r += '.'; }}, q = Object.create(P); for (var i = 0; i < 40; i++) { P['z' + i] = 1; w(q, i); }", "0m0m0m0m 1m1m1m1m 2m2m2m2m 3m3m3m3m 4m4m4m4m 5m5m5m5m 6m6m6m6m TTTTf1f1f1f1 ........................................"),
    ];
    let srcs: Vec<String> = cases.iter().map(|c| format!("{warm}{}", c.0)).collect();
    let all: Vec<(&str, &str)> = srcs.iter().map(|s| s.as_str()).zip(cases.iter().map(|c| c.1)).chain([(own, "50"), (far, "50")]).collect();
    check(&all);
}

#[test]
fn a_property_that_no_object_has_is_undefined_until_one_gets_it() {
    let warm = "function rd(x) { return x.g; } var r = ''; function t(x) { for (var i = 0; i < 4; i++) rd(x); r += rd(x) + ' '; } ";
    let far = "class A {} class B extends A {} var o = new B(); var r = 0; for (var i = 0; i < 50; i++) if (o.g === undefined) r++;";
    assert!(entries(far) > 0);
    // The texts are those of Chrome.
    let cases = [
        // The name comes: on the end of the chain, on a link, on the receiver, by another prototype. It goes again.
        ("class A {} class B extends A {} var o = new B(); t(o); Object.prototype.g = 1; t(o); delete Object.prototype.g; t(o); A.prototype.g = 2; t(o); delete A.prototype.g; t(o); o.g = 3; t(o); delete o.g; t(o); Object.setPrototypeOf(A.prototype, {g: 4}); t(o); Object.setPrototypeOf(o, {}); t(o); Object.defineProperty(Object.prototype, 'g', {get() { return typeof this; }, configurable: true}); t(o); delete Object.prototype.g; t(o)", "undefined 1 undefined 2 undefined 3 undefined 4 undefined object undefined "),
        // Primitives, arrays, functions, a chain with no Object.prototype, a proxy in the chain.
        ("t('s'); t(5); t(true); t([1]); t(function () {}); t(Math.max); t(Math); t(/x/); var n = Object.create(null), m = Object.create(n); t(n); t(m); n.g = 1; t(m); String.prototype.g = 6; t('s'); t(5); Number.prototype.g = 7; t(5); var c = 0, q = Object.create(new Proxy({}, {get(o, k) { return ++c; }})); t(q); t(q)", "undefined undefined undefined undefined undefined undefined undefined undefined undefined undefined 1 6 undefined 7 5 10 "),
        // Names that an object has outside its shape.
        ("function ln(x) { return x.length + ',' + x.name + ',' + typeof x.prototype + ' '; } var fs = [{}, [1, 2], 'abc', function f(a) {}, (a, b) => 1, Math.max, class K { static name = 'z'; }, new String('xy'), {length: 9}, new Uint8Array(3), (function () { return arguments; })(1, 2, 3), Object.create([1])]; for (var j = 0; j < 4; j++) for (var f of fs) ln(f); for (var f of fs) { r += ln(f); for (var j = 0; j < 4; j++) (function (x) { return x.length; })(f); }", "undefined,undefined,undefined 2,undefined,undefined 3,undefined,undefined 1,f,object 2,,undefined 2,max,undefined 0,z,object 2,undefined,undefined 9,undefined,undefined 3,undefined,undefined 3,undefined,undefined 1,undefined,undefined "),
        // A class whose parent gets a static later, a built-in that makes its members late, a miss in a loop with changes.
        ("class F {} class G extends F {} t(G); F.g = 1; t(G); function k(x) { return x.keys; } for (var j = 0; j < 4; j++) k({}); r += typeof k(Object) + ' '; for (var j = 0; j < 4; j++) k([]); r += typeof k([]) + ' '; var P = {}, o = Object.create(P); for (var j = 0; j < 40; j++) { P['z' + j] = 1; r += rd(o) === undefined ? '.' : '!'; } P.g = 5; t(o)", "undefined 1 function function ........................................5 "),
    ];
    let srcs: Vec<String> = cases.iter().map(|c| format!("{warm}{}", c.0)).collect();
    let all: Vec<(&str, &str)> = srcs.iter().map(|s| s.as_str()).zip(cases.iter().map(|c| c.1)).chain([(far, "50")]).collect();
    check(&all);
}
