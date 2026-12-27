//! The built-ins that ask "is this an array?" (`IsArray`) see through a `Proxy`. Vue wraps each array of a page in one.
use super::tests::check;

#[test]
fn a_proxy_of_an_array_is_an_array_for_the_builtins() {
    check(&[
        ("var p = new Proxy([2, 3], {}); var r = [1].concat(p, 4).join() + '|' + p.concat([4]).join() + '|' + p.concat(p).length;", "r", "1,2,3,4|2,3,4|4"),
        ("var r = JSON.stringify({a: new Proxy([1, new Proxy([], {})], {}), b: new Proxy({c: 1}, {})});", "r", r#"{"a":[1,[]],"b":{"c":1}}"#),
        ("var r = JSON.stringify({a: 1, b: 2}, new Proxy(['b'], {}));", "r", r#"{"b":2}"#),
        ("var r = JSON.stringify(JSON.parse('[1]', function (k, v) { return k === '0' ? 5 : v; }));", "r", "[5]"),
        ("var r = Object.prototype.toString.call(new Proxy([], {})) + Object.prototype.toString.call(new Proxy({}, {}));", "r", "[object Array][object Object]"),
        ("var q = Proxy.revocable([], {}); q.revoke(); var r; try { [].concat(q.proxy); } catch (e) { r = e.name; }", "r", "TypeError"),
    ]);
}

#[test]
fn a_symbol_decides_if_concat_spreads_an_object() {
    check(&[
        ("var r = [1].concat({length: 2, 0: 'a', 1: 'b', [Symbol.isConcatSpreadable]: true}).join();", "r", "1,a,b"),
        ("var a = [1, 2]; a[Symbol.isConcatSpreadable] = false; var r = [].concat(a).length;", "r", "1"),
        ("var a = [1, 2]; a[Symbol.isConcatSpreadable] = undefined; var r = [].concat(a).length + String(Symbol.isConcatSpreadable);", "r", "2Symbol(Symbol.isConcatSpreadable)"),
    ]);
}
