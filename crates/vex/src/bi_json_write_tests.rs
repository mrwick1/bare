//! `JSON.stringify` reads a plain object by its shape and writes one byte for each unit while it can. The results must be the ones of the steps.
use crate::script::load;

fn check(source: &str, expected: &str) {
    let mut vm = load(source).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).expect("the script runs");
    assert_eq!(vm.global_text("r"), expected);
}

#[test]
fn random_values_read_back_and_agree_with_a_plain_writer() {
    check("
        var seed = 5, bad = [], r, C = ['a', 'b', ' ', '\"', '\\\\', '\\n', '\\u0001', '\\u007f', '\\u00e9', '\\u00ff', '\\u0100', '\\u8a9e', '\\ud83d\\ude00', '/', '\\0'];
        function rnd(n) { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
        function str() { var t = '', n = rnd(6) ? rnd(6) : rnd(90), k = rnd(2) ? 3 : rnd(4) ? 10 : C.length - 1; while (t.length < n) t += C[rnd(k)]; return t }
        function make(d) {
            var k = rnd(d > 3 ? 6 : 11), o, n, i;
            if (k == 0) return rnd(100000) - 50000; if (k == 1) return rnd(1000) / 7 * Math.pow(10, rnd(30)); if (k == 2) return str(); if (k == 3) return [null, true, false][rnd(3)]; if (k == 4) return rnd(9); if (k == 5) return str();
            n = rnd(6); if (k < 8) { o = []; for (i = 0; i < n; i++) o.push(make(d + 1)); return o }
            o = {}; for (i = 0; i < n; i++) o[rnd(8) ? 'k' + rnd(5) : rnd(2) ? 'x' + str() : rnd(40)] = make(d + 1); return o }
        function q(s) { var t = '\"'; for (var c of s) { var u = c.charCodeAt(0); t += c == '\"' ? '\\\\\"' : c == '\\\\' ? '\\\\\\\\' : c == '\\n' ? '\\\\n' : u < 32 ? '\\\\u00' + (u < 16 ? '0' : '') + u.toString(16) : c } return t + '\"' }
        function write(v, gap, ind) {
            var nl = gap ? '\\n' + ind + gap : '', end = gap ? '\\n' + ind : '', a;
            if (v === null || typeof v != 'object') return typeof v == 'string' ? q(v) : String(v);
            if (Array.isArray(v)) { a = v.map(function (x) { return nl + write(x, gap, ind + gap) }); return a.length ? '[' + a.join() + end + ']' : '[]' }
            a = Object.keys(v).map(function (k) { return nl + q(k) + (gap ? ': ' : ':') + write(v[k], gap, ind + gap) }); return a.length ? '{' + a.join() + end + '}' : '{}' }
        for (var i = 0; i < COUNT; i++) {
            var v = make(0), t = JSON.stringify(v), g = [undefined, '  ', '\\u8a9e', '\\u00e9'][rnd(4)];
            if (t != write(v, '', '')) bad.push('text' + i);
            if (JSON.stringify(JSON.parse(t)) != t) bad.push('back' + i);
            if (JSON.stringify(v, null, g) != write(v, g || '', '')) bad.push('gap' + i);
        }
        r = bad.slice(0, 5).join() || 'ok'".replace("COUNT", if cfg!(miri) { "20" } else { "3000" }).as_str(), "ok");
}

#[test]
fn a_value_that_changes_the_object_is_seen() {
    let calls = "function T(f) { this.f = f } T.prototype.toJSON = function () { this.f(); return 1 };";
    check(&format!("{calls} function s(f) {{ var o = {{ a: 0, b: 2, c: 3 }}; o.a = new T(function () {{ f(o) }}); return JSON.stringify(o) }}
        var r = [s(function (o) {{ delete o.b }}), s(function (o) {{ o.c = 9; o.d = 4 }}), s(function (o) {{ Object.defineProperty(o, 'c', {{ get: function () {{ return 'got' }} }}) }}),
            s(function (o) {{ Object.setPrototypeOf(o, {{ b: 'proto' }}); delete o.b }}), s(function (o) {{ o.b = o }}).length].join('|')").replace("s(function (o) { o.b = o }).length", "(function () { try { s(function (o) { o.b = o }) } catch (e) { return e.name } })()"),
        "{\"a\":1,\"c\":3}|{\"a\":1,\"b\":2,\"c\":9}|{\"a\":1,\"b\":2,\"c\":\"got\"}|{\"a\":1,\"b\":\"proto\",\"c\":3}|TypeError");
}

#[test]
fn a_to_json_that_comes_later_is_called() {
    check("var P = {}, A = [], o = { x: { y: [1] }, z: { get g() { Object.prototype.toJSON = function (k) { return 'J' + k }; return 5 } }, w: { v: 1 }, n: [2], d: 7 };
        var r = JSON.stringify(o); delete Object.prototype.toJSON; r += JSON.stringify({ w: { v: 1 }, n: [2] });
        Array.prototype.toJSON = function () { return this.length }; r += JSON.stringify([[1, 2], { a: [] }]); delete Array.prototype.toJSON; r += JSON.stringify([[1]]);
        class K { constructor() { this.p = 1 } } r += JSON.stringify([new K, new K]); K.prototype.toJSON = function () { return 'k' }; r += JSON.stringify([new K, new K]);
        var own = [1]; own.toJSON = function () { return 'own' }; r += JSON.stringify([own, { toJSON: function () { return 'mine' } }, { toJSON: 1 }])",
        "{\"x\":{\"y\":[1]},\"z\":{\"g\":5},\"w\":\"Jw\",\"n\":\"Jn\",\"d\":7}{\"w\":{\"v\":1},\"n\":[2]}2[[1]][{\"p\":1},{\"p\":1}][\"k\",\"k\"][\"own\",\"mine\",{\"toJSON\":1}]");
}

#[test]
fn odd_objects_and_values_keep_the_steps() {
    check("var s = Symbol('s'), h = { a: undefined, b: function () {}, c: s, d: 1 }; h[s] = 2; Object.defineProperty(h, 'e', { value: 3 });
        var big = {}; for (var i = 0; i < 300; i++) big['k' + i] = i; delete big.k5;
        var r = [h, [undefined, function () {}, s], { 2: 'b', 1: 'a', z: 0 }, Object.create({ p: 1 }), Object.assign(Object.create(null), { n: 1 }), new Map([[1, 2]]), /x/, new Error('e'), new String('w'), Object(1), Object(true), new Date(0), [, 1], -0, NaN, 1e21, 1.5, 'a\\ud800b\\udc00', new Proxy({ a: 1 }, {}), new Proxy([1], {}), new Uint8Array(2), (function () { return arguments })(4)].map(function (v) { return JSON.stringify(v) }).join('|')
            + JSON.stringify({ a: 1, b: { a: 2, c: 3 } }, ['b', 'a']) + JSON.stringify({ a: 1, b: { a: 2 } }, function (k, v) { return k == 'a' ? v + 1 : v }) + (JSON.stringify(big) == JSON.stringify(JSON.parse(JSON.stringify(big)))) + Object.keys(JSON.parse(JSON.stringify(big))).length
            + JSON.stringify(undefined) + JSON.stringify({}, null, 2) + JSON.stringify([], null, 2) + JSON.stringify({ u: undefined }, null, 1)",
        "{\"d\":1}|[null,null,null]|{\"1\":\"a\",\"2\":\"b\",\"z\":0}|{}|{\"n\":1}|{}|{}|{}|\"w\"|1|true|\"1970-01-01T00:00:00.000Z\"|[null,1]|0|null|1e+21|1.5|\"a\\ud800b\\udc00\"|{\"a\":1}|[1]|{\"0\":0,\"1\":0}|{\"0\":4}{\"b\":{\"a\":2},\"a\":1}{\"a\":2,\"b\":{\"a\":3}}true299undefined{}[]{}");
}

#[test]
fn a_cycle_and_a_deep_value_throw() {
    check("var a = {}, r = ''; a.b = [{ a: a }]; try { JSON.stringify(a) } catch (e) { r += e.name } var d = {}, i; for (i = 0; i < 2000; i++) d = { d: d }; try { JSON.stringify(d) } catch (e) { r += e.name } var x = { x: 1 }; r += JSON.stringify([x, x])", "TypeErrorRangeError[{\"x\":1},{\"x\":1}]");
}
