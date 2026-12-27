// Tests of the native steps of `iter.rs` and `bi_typed.rs`: a typed array made from an array, and a loop over the built-in `Set` and
// `Map` iterators. Each case gives the same result as the generic protocol (`next` calls on a result object).
use crate::script::run;

fn check(cases: &[(&str, &str)]) {
    for (src, want) in cases {
        let mut vm = run(src).unwrap_or_else(|e| panic!("{e}\n--- source:\n{src}"));
        assert_eq!(vm.global_text("r"), *want, "{src}");
    }
}

#[test]
fn a_typed_array_from_an_array_reads_the_elements() {
    check(&[
        ("var r = [new Uint8Array([1, 2, 300]).join(), Float32Array.from([1.5, 2]).join(), new Float64Array([]).length, Int16Array.from([1, 2, 3], x => x * 2).join()].join('|');", "1,2,44|1.5,2|0|2,4,6"),
        // A hole reads the prototype.
        ("Array.prototype[1] = 7; var r = new Uint8Array([1, , 3]).join(); delete Array.prototype[1];", "1,7,3"),
        ("Object.defineProperty(Array.prototype, 1, {get() { return 9; }, configurable: true}); var r = Uint8Array.from([1, , 3]).join(); delete Array.prototype[1];", "1,9,3"),
        // A patched iterator is used.
        ("var a = [1, 2, 3]; a[Symbol.iterator] = function* () { yield 5; }; var r = new Uint8Array(a).join();", "5"),
        ("var f = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function* () { yield 8; }; var r = new Uint8Array([1, 2]).join(); Array.prototype[Symbol.iterator] = f;", "8"),
        ("var p = Object.getPrototypeOf([][Symbol.iterator]()), n = p.next, c = 0; p.next = function () { c++; return n.call(this); }; var r = new Uint8Array([1, 2]).join() + c; p.next = n;", "1,23"),
        ("class A extends Array {} var r = new Uint8Array(A.from([4, 5])).join();", "4,5"),
        ("var a = [1, 2, 3]; a[Symbol.iterator] = undefined; var r = new Uint8Array(a).join();", "1,2,3"),
        // The conversion runs after the read of all values.
        ("var a = [{valueOf() { a.length = 0; return 1; }}, 2, 3]; var r = new Uint8Array(a).join();", "1,2,3"),
        ("var a = [1, 2, 3]; var r = Uint8Array.from(a, (x, i) => { if (i == 0) a.push(9); return x; }).join();", "1,2,3"),
        // A getter on a hole shrinks the array while it is read.
        ("var a = [1, , 3, 4]; Object.defineProperty(Array.prototype, 1, {get() { a.length = 2; return 6; }, configurable: true}); var r = new Uint8Array(a).join(); delete Array.prototype[1];", "1,6"),
        ("var r = new Uint8Array(new Proxy([1, 2], {})).join();", "1,2"),
        ("var r = new Float64Array(new Set([1, 2])).join() + new Uint8Array(Object('12')).join();", "1,21,2"),
        ("var r; try { new Uint8Array([1, {valueOf() { throw 7; }}]); } catch (e) { r = e; }", "7"),
        ("var r = new BigInt64Array([1n, 2n]).join();", "1,2"),
        ("var r; try { new BigInt64Array([1]); } catch (e) { r = e.constructor.name; }", "TypeError"),
    ]);
}

#[test]
fn a_loop_over_a_set_or_map_follows_changes() {
    check(&[
        ("var s = new Set([1, 2, 3]), o = []; for (var x of s) { o.push(x); if (x == 1) { s.delete(2); s.add(4); } } var r = o.join();", "1,3,4"),
        ("var s = new Set([1, 2, 3]), o = []; for (var x of s) { o.push(x); if (x == 1 && o.length == 1) { s.delete(1); s.add(1); } } var r = o.join();", "1,2,3,1"),
        ("var s = new Set([1, 2, 3]), o = []; for (var x of s) { o.push(x); s.clear(); s.add(9 + x); if (o.length > 5) break; } var r = o.join();", "1,10,19,28,37,46"),
        ("var m = new Map([[1, 'a'], [2, 'b']]), o = []; for (var [k, v] of m) { o.push(k + v); if (k == 1) { m.set(3, 'c'); m.delete(2); } } var r = o.join();", "1a,3c"),
        ("var m = new Map([[1, 'a'], [2, 'b']]), o = []; for (var k of m.keys()) o.push(k); for (var v of m.values()) o.push(v); for (var e of m.entries()) o.push(e.join('')); var r = o.join();", "1,2,a,b,1a,2b"),
        ("var s = new Set([1, 2]), r = [...s].join() + Array.from(s).join() + new Set(s).size + new Map(new Map([[1, 2]])).get(1);", "1,21,222"),
        ("var s = new Set([1]), it = s.values(); var r = [it.next().value, it.next().done, (s.add(2), it.next().done)].join();", "1,true,true"),
        ("var s = new Set([1, 2]); for (var x of s); var r = [...s].length;", "2"),
        ("var s = new Set([1, 2]), it = s[Symbol.iterator](), o = []; for (var x of it) { o.push(x); break; } for (var x of it) o.push(x); var r = o.join();", "1,2"),
    ]);
}

#[test]
fn a_patched_collection_iterator_is_called() {
    check(&[
        ("var p = Object.getPrototypeOf(new Set().values()), n = p.next, c = 0; p.next = function () { c++; return n.call(this); }; var o = []; for (var x of new Set([1, 2])) o.push(x); p.next = n; var r = o.join() + c;", "1,23"),
        ("var p = Object.getPrototypeOf(new Map().keys()), n = p.next; p.next = function () { return {done: true}; }; var r = [...new Map([[1, 2]])].length; p.next = n;", "0"),
        // The record keeps the old `next`.
        ("var s = new Set([1, 2, 3]), p = Object.getPrototypeOf(s.values()), n = p.next, o = []; for (var x of s) { o.push(x); p.next = function () { return {done: true}; }; } p.next = n; var r = o.join();", "1,2,3"),
        ("var s = new Set([1, 2, 3]), o = []; var it = s.values(); it.next = function () { return {done: true}; }; var r = [...{[Symbol.iterator]() { return it; }}].length;", "0"),
        ("var s = new Set([1, 2]); s[Symbol.iterator] = function* () { yield 7; }; var r = [...s].join();", "7"),
        ("class S extends Set { *[Symbol.iterator]() { yield 5; } } var r = [...new S([1, 2])].join() + new Set(new S([1])).size;", "51"),
        ("var p = Object.getPrototypeOf(new Set().values()), c = 0; p.return = function () { c++; return {}; }; for (var x of new Set([1, 2])) break; delete p.return; var r = c;", "1"),
        ("var p = Object.getPrototypeOf(new Set().values()), c = 0; p.return = function () { c++; return {}; }; try { for (var x of new Set([1, 2])) throw 1; } catch (e) {} delete p.return; var r = c;", "1"),
        ("var m = new Map([[1, 2]]); var o = []; Map.prototype[Symbol.iterator] = function* () { yield [8, 9]; }; for (var [k, v] of m) o.push(k + v); var r = o.join();", "17"),
        ("var it = new Set([1]).values(); var r; try { Object.getPrototypeOf(it).next.call({}); } catch (e) { r = e.constructor.name; }", "TypeError"),
        ("var r; try { [...new Proxy(new Set([1, 2]), {})]; } catch (e) { r = e.constructor.name; }", "TypeError"),
    ]);
}

#[test]
fn the_result_of_a_generic_iterator_is_read_by_its_properties() {
    check(&[
        ("var i = 0, it = {[Symbol.iterator]() { return this; }, next() { return {get value() { return i; }, get done() { return ++i > 2; }}; }}; var r = [...it].join();", "1,2"),
        ("var i = 0, it = {[Symbol.iterator]() { return this; }, next() { var o = {value: i, done: false}; if (++i > 3) o.done = true; return o; }}; var r = [...it].join();", "0,1,2"),
        ("var i = 0, it = {[Symbol.iterator]() { return this; }, next() { var o = {done: i > 1, value: i++}; return o; }}; var r = [...it].join();", "0,1"),
        ("var r; try { [...{[Symbol.iterator]() { return {next() { return 1; }}; }}]; } catch (e) { r = e.constructor.name; }", "TypeError"),
        ("var r = [...(function* () { yield 1; yield 2; })()].join();", "1,2"),
    ]);
}

#[test]
fn a_random_loop_over_a_set_or_map_matches_the_generic_protocol() {
    // One collection is read by `for of`, a twin by explicit `next` calls through a patched `next`; both get the same random changes.
    check(&[(
        "var seed = 12345; function rnd(n) { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n; }
         var bad = 0;
         for (var round = 0; round < 200; round++) {
           var isMap = round % 2, a = isMap ? new Map() : new Set(), b = isMap ? new Map() : new Set();
           var init = rnd(8); for (var k = 0; k < init; k++) { isMap ? (a.set(k, k), b.set(k, k)) : (a.add(k), b.add(k)); }
           var ops = []; for (var k = 0; k < 40; k++) ops.push([rnd(4), rnd(12)]);
           function apply(c, op) { if (op[0] == 0) isMap ? c.set(op[1], op[1]) : c.add(op[1]); else if (op[0] == 1) c.delete(op[1]); else if (op[0] == 2 && op[1] == 0) c.clear(); }
           var o1 = [], o2 = [], n = 0;
           for (var x of a) { o1.push(isMap ? x.join(':') : x); apply(a, ops[n++ % 40]); if (n > 60) break; }
           var it = b[Symbol.iterator](), m = 0, s;
           while (!(s = it.next()).done) { o2.push(isMap ? s.value.join(':') : s.value); apply(b, ops[m++ % 40]); if (m > 60) break; }
           if (o1.join() != o2.join()) bad++;
         }
         var r = bad;",
        "0",
    )]);
}

#[test]
fn a_loop_over_collections_survives_collection() {
    let src = "var s = new Set(); for (var i = 0; i < 2000; i++) s.add({i}); var m = new Map(); for (var o of s) m.set(o.i, [o]); var n = 0; for (var [k, [v]] of m) { n += v.i - k + 1; var junk = new Array(50).fill(k); } var r = n;";
    let mut vm = crate::script::load(src).unwrap();
    let k = if cfg!(miri) { 4 << 10 } else { 1 << 10 };
    vm.realm.heap.set_trigger(crate::heap::Trigger { min: k, slack: k });
    vm.run_main(0).unwrap();
    assert_eq!(vm.global_text("r"), "2000");
}

#[test]
fn a_map_of_another_realm_makes_its_entries_there() {
    const HOST: &str = include_str!("../examples/test262_host.inc.js");
    let src = "var other = $262.createRealm(), m = other.evalScript('new Map([[1, 2]])'), of; for (var e of m) of = e; var all = [...m][0];
        var r = [of instanceof other.global.Array, of instanceof Array, all instanceof other.global.Array, all.join(), [...new Map([[1, 2]])][0] instanceof Array].join();";
    let mut vm = crate::script::load_with(HOST, src).unwrap();
    vm.realm.install_test262_realms(HOST).unwrap();
    vm.run_main(0).unwrap();
    assert_eq!(vm.global_text("r"), "true,false,true,1,2,true");
}
