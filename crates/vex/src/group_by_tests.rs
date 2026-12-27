//! `Object.groupBy` and `Map.groupBy`.
use super::tests::check;

#[test]
fn object_group_by_makes_an_object_with_no_prototype() {
    check(&[
        ("var g = Object.groupBy([1, 2, 3, 4], function (x) { return x % 2 ? 'odd' : 'even'; }); var r = JSON.stringify(g) + Object.getPrototypeOf(g);", "r", r#"{"odd":[1,3],"even":[2,4]}null"#),
        ("var r = JSON.stringify(Object.groupBy('abca', function (c, i) { return i > 2 ? '__proto__' : c; }));", "r", r#"{"a":["a"],"b":["b"],"c":["c"],"__proto__":["a"]}"#),
        ("var s = Symbol('k'), g = Object.groupBy([1, 2], function () { return s; }); var r = g[s].join() + Object.groupBy.length + Object.groupBy.name;", "r", "1,22groupBy"),
        ("var r = []; [[null, function () {}], [[1], 5], [{}, function () {}]].forEach(function (a) { try { Object.groupBy(a[0], a[1]); } catch (e) { r.push(e.name); } }); r = r.join();", "r", "TypeError,TypeError,TypeError"),
        ("var closed = 0, it = {[Symbol.iterator]() { return {next() { return {value: 1, done: false}; }, return() { closed++; return {}; }}; }}; try { Object.groupBy(it, function () { throw 1; }); } catch (e) {} var r = closed;", "r", "1"),
    ]);
}

#[test]
fn map_group_by_makes_a_map() {
    check(&[
        ("var m = Map.groupBy([1, 2, 3, 4], function (x) { return x % 2; }); var r = [m instanceof Map, m.size, m.get(1).join(), m.get(0).join('-'), Array.from(m.keys())].join();", "r", "true,2,1,3,2-4,1,0"),
        ("var o = {}, m = Map.groupBy([1, 2], function () { return o; }); var r = m.get(o).length + ',' + Map.groupBy([NaN, NaN], function (x) { return x; }).size + Map.groupBy.length + Map.groupBy.name;", "r", "2,12groupBy"),
        ("var m = Map.groupBy([1, 2], function (x) { return x === 1 ? -0 : 0; }); var r = m.size + ',' + Object.is(Array.from(m.keys())[0], 0);", "r", "1,true"),
        ("var get = Map.prototype.get; Map.prototype.get = null; var r = Map.groupBy([1], function () { return 1; }).size; Map.prototype.get = get;", "r", "1"),
    ]);
}
