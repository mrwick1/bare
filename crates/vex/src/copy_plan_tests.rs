//! `{...src}` and `Object.assign` between plain objects go by a plan of the two shapes. Each case runs four times, so the first copy, the one that
//! makes the plan and the ones that use it must all give the same.
use crate::script::load;

fn check(source: &str, expected: &str) {
    let mut vm = load(source).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).expect("the script runs");
    assert_eq!(vm.global_text("r"), expected);
}

/// `body` is a function body. Every one of four runs gives `expected`.
fn four(before: &str, body: &str, expected: &str) {
    let source = format!("{before}; function f() {{ {body} }} var all = [], i; for (i = 0; i < 4; i++) {{ try {{ all.push(String(f())) }} catch (e) {{ all.push(e.name) }} }} var r = all.join('~')");
    check(&source, &[expected; 4].join("~"));
}

const TEXT: &str = "function t(o) { return Reflect.ownKeys(o).map(function (k) { var d = Object.getOwnPropertyDescriptor(o, k); return String(k) + (d.get ? '()' : '=' + d.value) + (d.writable ? 'w' : '') + (d.enumerable ? 'e' : '') + (d.configurable ? 'c' : '') }).join() }";

#[test]
fn a_copy_has_the_values_and_the_order_of_the_steps() {
    four(TEXT, "var a = { x: 1, y: 'two' }; return t({ ...a, z: 3 }) + t({ y: 0, ...a }) + t(Object.assign({}, a, { x: 9, w: 0 }))", "x=1wec,y=twowec,z=3wecy=twowec,x=1wecx=9wec,y=twowec,w=0wec");
    four(TEXT, "var s = Symbol('s'), a = { b: 1, 7: 7, 2: 2, a: 0 }; a[s] = 's'; return t({ ...a }) + t(Object.assign({ a: 5 }, a))", "2=2wec,7=7wec,b=1wec,a=0wec,Symbol(s)=swec2=2wec,7=7wec,a=0wec,b=1wec,Symbol(s)=swec");
    four(TEXT, "var a = { x: 1 }; Object.defineProperty(a, 'h', { value: 2 }); Object.defineProperty(a, 'g', { get: function () { return 3 } }); return t({ ...a }) + t(Object.assign({}, a))", "x=1wecx=1wec");
    four(TEXT, "var a = Object.freeze({ x: 1, y: 2 }); return t({ ...a }) + t(Object.assign({}, a))", "x=1wec,y=2wecx=1wec,y=2wec");
    four(TEXT, "var a = { x: 1 }; return t(Object.assign(a, a)) + (Object.assign(a, { y: 2 }) === a) + t(a)", "x=1wectruex=1wec,y=2wec");
    four(TEXT, "return t({ ...null, ...undefined, ...'ab', ...[7], ...5 }) + t(Object.assign({}, null, 'ab', undefined, { z: 1 }))", "0=7wec,1=bwec0=awec,1=bwec,z=1wec");
}

#[test]
fn random_objects_of_each_size_copy_the_same() {
    let n = if cfg!(miri) { 40 } else { 6000 };
    check(&"
        var seed = 3, bad = [], r;
        function rnd(n) { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
        function make(n, from) { var o = rnd(3) ? {} : Object.create(null); for (var i = 0; i < n; i++) o['k' + (from + i)] = rnd(1000); return o }
        function steps(a, b) { for (var k in b) Object.defineProperty(a, k, { value: b[k], writable: true, enumerable: true, configurable: true }); return a }
        for (var i = 0; i < COUNT; i++) {
            var n = i % 37 == 0 ? 126 + rnd(8) : rnd(i % 2 ? 6 : 24), a = make(n, rnd(3)), b = make(rnd(9), rnd(12)), want = JSON.stringify(steps(steps({}, a), b));
            if (JSON.stringify({ ...a, ...b }) != want) bad.push('spread' + i);
            if (JSON.stringify(Object.assign({}, a, b)) != want) bad.push('assign' + i);
            if (rnd(2)) { delete a['k' + rnd(5)]; want = JSON.stringify(steps({}, a)); if (JSON.stringify({ ...a }) != want) bad.push('deleted' + i) }
            var c = { ...a }; c.more = 1; c.k0 = 2; if ('more' in a) bad.push('shared' + i);
        }
        r = bad.slice(0, 5).join() || 'ok'".replace("COUNT", &n.to_string()), "ok");
}

#[test]
fn assign_calls_setters_and_refuses_what_set_refuses() {
    four("var log = ''", "log = ''; var t = { set x(v) { log += 'set' + v } }; Object.assign(t, { x: 1, y: 2 }); return log + t.y", "set12");
    four("", "var t = Object.freeze({ x: 0 }); return Object.assign(t, { x: 1 })", "TypeError");
    four("", "var t = Object.preventExtensions({ x: 0 }); Object.assign(t, { x: 1 }); var s = t.x; Object.assign(t, { y: 1 }); return s", "TypeError");
    four("", "var t = Object.create({ set p(v) { this.q = v } }); Object.assign(t, { p: 5 }); return Object.keys(t) + t.q", "q5");
    four("var log = ''", "log = ''; var s = { a: 1, get b() { log += 'get'; return 2 }, c: 3 }; return JSON.stringify(Object.assign({}, s)) + JSON.stringify({ ...s }) + log", "{\"a\":1,\"b\":2,\"c\":3}{\"a\":1,\"b\":2,\"c\":3}getget");
    four("", "return JSON.stringify(Object.assign({}, { toString: 1, valueOf: 2 }))", "{\"toString\":1,\"valueOf\":2}");
    // `__proto__` as an own key: a spread defines it, `Object.assign` calls the setter.
    four("", "var s = JSON.parse('{\"__proto__\": {\"z\": 1}, \"a\": 2}'), t = Object.assign({}, s), u = { ...s }; return [Object.keys(t), t.z, Object.keys(u), u.z]", "a,1,__proto__,a,");
    four("var n = 0", "return Object.assign(new Proxy({}, { set: function (t, k, v) { n++; t[k] = v; return true } }), { a: 1, b: 2 }).b", "2");
}

#[test]
fn assign_keeps_the_attributes_of_the_target() {
    four(TEXT, "var a = { y: 0 }; Object.defineProperty(a, 'x', { value: 0, writable: true }); return t(Object.assign(a, { x: 1, y: 2 }))", "y=2wec,x=1w");
    four("", "var a = {}; Object.defineProperty(a, 'x', { value: 0, configurable: true }); return Object.assign(a, { x: 1 }).x", "TypeError");
}

#[test]
fn a_later_change_of_the_prototype_is_seen() {
    check("var r = '', i; function f() { return Object.assign({}, { late: 1, b: 2 }) }
        for (i = 0; i < 4; i++) r += Object.keys(f());
        Object.defineProperty(Object.prototype, 'late', { set: function (v) { r += '|set' + v }, configurable: true });
        for (i = 0; i < 2; i++) { var k = Object.keys(f()); r += k }
        delete Object.prototype.late; r += '|' + Object.keys(f());
        Object.defineProperty(Object.prototype, 'late', { value: 0, configurable: true });
        try { f(); r += 'no' } catch (e) { r += '|' + e.name }
        r += Object.keys({ ...{ late: 1 } })", "late,blate,blate,blate,b|set1b|set1b|late,b|TypeErrorlate");
}

#[test]
fn a_copy_after_a_collection_has_its_own_shape() {
    check("var r = 0, keep = []; for (var i = 0; i < 60000; i++) { var o = {}; o['a' + i % 500] = i; o['b' + i % 7] = 1; var c = Object.assign({ z: 1 }, o), d = { ...o, y: 2 }; if (c['a' + i % 500] !== i || d['a' + i % 500] !== i || d.y !== 2 || Object.keys(c).length != 3) r++; if (i % 100 == 0) keep.push(c) } r += '/' + keep.length + keep[599].z", "0/6001");
}
