//! Spread, `fill`, `reverse` and a call with a spread copy the elements as one block when they can. The result must be that of the steps.
use crate::script::load;

fn check(source: &str, expected: &str) {
    let mut vm = load(source).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).expect("the script runs");
    assert_eq!(vm.global_text("r"), expected);
}

/// The steps of the specification, and arrays of each kind: dense, with holes, sparse, longer than its elements, empty.
const HEAD: &str = "
    var r, seed = 7;
    function rnd(n) { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
    function make(kind) {
        var n = rnd(12), a = [], i;
        if (kind == 0) for (i = 0; i < n; i++) a.push('v' + i);
        if (kind == 1) for (i = 0; i < n; i++) if (rnd(3)) a[i] = i;
        if (kind == 2) { a[rnd(9)] = 'x'; a[1100 + n] = 'far' }
        if (kind == 3) a = new Array(n);
        if (kind == 4) { a = [1, 2, 3]; a.length = 3 + n }
        if (kind == 5) { for (i = 0; i < 40; i++) a.push({}.x); a.length = n }
        return a;
    }
    function text(a) { var s = a.length + ':'; Object.keys(a).forEach(function (k) { s += k + '=' + a[k] + ',' }); return s }
    function twin(a) { var b = []; Object.keys(a).forEach(function (k) { Object.defineProperty(b, k, { value: a[k], writable: true, enumerable: true, configurable: true }) }); b.length = a.length; return b }
    function fill(o, v, s, e) {
        var len = o.length, k = s < 0 ? Math.max(len + s, 0) : Math.min(s, len), f = e === undefined ? len : e < 0 ? Math.max(len + e, 0) : Math.min(e, len);
        for (; k < f; k++) o[k] = v;
        return o;
    }
    function reverse(o) {
        for (var lo = 0, hi = o.length - 1; lo < hi; lo++, hi--) {
            var a = lo in o, b = hi in o, x = o[lo], y = o[hi];
            if (b) o[lo] = y; else delete o[lo];
            if (a) o[hi] = x; else delete o[hi];
        }
        return o;
    }
    function spread(o) { var b = []; for (var i = 0; i < o.length; i++) b[i] = o[i]; return b }
    function count() { return arguments.length + [].join.call(arguments) }
";

fn random(setup: &str) {
    let n = if cfg!(miri) { 12 } else { 600 };
    check(&format!("{HEAD}{setup}
        var bad = [];
        for (var i = 0; i < {n}; i++) {{
            var a = make(i % 6), t = twin(a), s = rnd(20) - 10, e = rnd(4) ? rnd(20) - 10 : undefined;
            if (a.length > 100 && i % 25) continue;
            if (text(a.fill('f', s, e)) != text(fill(t, 'f', s, e))) bad.push('fill' + i);
            a = make(i % 6), t = twin(a);
            if (text(a.reverse()) != text(reverse(t))) bad.push('reverse' + i);
            a = make(i % 6);
            var want = spread(a);
            if (text([...a]) != text(want)) bad.push('spread' + i);
            if (text([0, ...a, 1, ...a]) != text(spread([0].concat(want, [1], want)))) bad.push('twice' + i);
            if (count(...a, 'z') != want.length + 1 + want.concat('z').join()) bad.push('call' + i);
            var b = [...a]; b.push(1, 2); if (b.length != a.length + 2 || b[a.length + 1] !== 2) bad.push('push' + i);
        }}
        r = bad.slice(0, 5).join() || 'ok'"), "ok");
}

#[test]
fn random_arrays_give_the_result_of_the_steps() {
    random("");
}

#[test]
fn an_index_on_the_prototype_is_seen() {
    random("Array.prototype[3] = 'proto';");
    random("Object.prototype[1] = 'object';");
    check("var r = ''; Object.defineProperty(Array.prototype, 2, { set: function (v) { r += 'set' + v }, configurable: true }); var a = new Array(4).fill(7); r += ' ' + (2 in Object.assign({}, a)) + a[3]", "set7 false7");
}

#[test]
fn an_array_that_refuses_a_write_throws() {
    for (call, text) in [("fill(9)", "1,2,3"), ("reverse()", "1,2,3")] {
        check(&format!("var r, a = Object.freeze([1, 2, 3]); try {{ a.{call}; r = 'no' }} catch (e) {{ r = e.name + a }}"), &format!("TypeError{text}"));
    }
    check("var r, a = [1, 2, 3], log = ''; Object.defineProperty(a, 1, { get: function () { return 'g' }, set: function (v) { log += v } }); a.fill(9); a.reverse(); r = a.join() + log", "9,g,99");
    check("var r, a = Object.preventExtensions(new Array(3)); try { a.fill(1); r = 'no' } catch (e) { r = e.name + a.length }", "TypeError3");
}

#[test]
fn a_length_that_changes_in_the_arguments_is_seen() {
    check("var a = [1, 2, 3, 4], r; a.fill(0, { valueOf() { a.length = 2; return 1 } }); r = a.join() + a.length", "1,0,0,04");
    check("var a = [1, 2], r; a.fill(0, 0, { valueOf() { a.push(3, 4); return 2 } }); r = a.join()", "0,0,3,4");
}

#[test]
fn other_receivers_take_the_steps() {
    check("var r = JSON.stringify([Array.prototype.fill.call({ length: 2 }, 1), Array.prototype.reverse.call({ length: 2, 0: 'a' })]) + (function () { [].fill.call(arguments, 5); return [].join.call(arguments) })(1, 2)", "[{\"0\":1,\"1\":1,\"length\":2},{\"1\":\"a\",\"length\":2}]5,5");
    check("class L extends Array {} var l = L.from([1, 2, 3]), r = [l.fill(4, 1) === l, l.join(), l.reverse().join(), [...l] instanceof L].join('|')", "true|1,4,4|4,4,1|false");
}

#[test]
fn a_long_array_and_a_small_part_of_a_long_one() {
    check("var a = new Array(100000).fill(0), b = [...a, 1], c = new Array(1e8).fill(1, 5, 7), r = [a.length, a[99999], b.length, b[100000], c.length, c[6], 7 in c, Math.max(...b)].join()", "100000,0,100001,1,100000000,1,false,1");
    check("var a = [], r; for (var i = 0; i < 300; i++) a = [...a, 'k' + i]; var j = []; for (i = 0; i < 2000; i++) j = [...a, { i: i }]; r = a.length + a[299] + j[300].i", "300k2991999");
}
