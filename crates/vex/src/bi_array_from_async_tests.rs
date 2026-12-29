//! `Array.fromAsync`.
use crate::script::load;

fn check(source: &str, expected: &str) {
    let mut vm = load(source).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).expect("the script runs");
    vm.drain_microtasks(&mut |_, _| {}).expect("the jobs run");
    assert_eq!(vm.global_text("r"), expected);
}

#[test]
fn it_reads_async_iterables_iterables_and_array_likes() {
    check("var r; async function* g() { yield 1; yield 2 } Array.fromAsync(g()).then(a => r = Array.isArray(a) + ':' + a);", "true:1,2");
    check("var r; Array.fromAsync([1, Promise.resolve(2)]).then(a => r = a.join());", "1,2");
    check("var r; Array.fromAsync(new Set([Promise.resolve(3), 4]), async (v, i) => v * 10 + i).then(a => r = a.join());", "30,41");
    check("var r; Array.fromAsync({ length: 2, 0: Promise.resolve('x'), 1: 'y' }, function (v) { return v + this.z }, { z: '!' }).then(a => r = a.join() + a.length);", "x!,y!2");
}

#[test]
fn an_error_rejects_and_closes_the_iterator() {
    check("var r = ''; Array.fromAsync(null).catch(e => r += e.name); Array.fromAsync([], 1).catch(e => r += e.name);", "TypeErrorTypeError");
    check("var r = ''; function* g() { try { yield 1; yield 2 } finally { r += 'closed ' } } Array.fromAsync(g(), () => { throw 'x' }).catch(e => r += e);", "closed x");
}

#[test]
fn the_shape_of_the_function() {
    check("var fromAsync = Array.fromAsync, r; class L extends Array {} fromAsync([5]).then(a => L.fromAsync([6]).then(b => r = [fromAsync.length, fromAsync.name, a, b instanceof L, b].join('|')));", "1|fromAsync|5|true|6");
}
