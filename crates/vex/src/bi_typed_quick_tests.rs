//! `a[i]` and `a[i] = v` of a typed array take a short path (`typed_get_quick`, `typed_set_quick`). Each answer must be the one of
//! `Reflect.get` and `Reflect.set`, which take all the steps.
use crate::script;

const LIB: &str = r#"
    var bad = '';
    function same(x, y) { return Object.is(x, y) && typeof x === typeof y; }
    function check(what, a, n) {
        for (var i = 0; i < n; i++) {
            var q = a[i], s = Reflect.get(a, i);
            if (!same(q, s) && !bad) bad = what + ' ' + i + ': ' + String(q) + ' not ' + String(s);
        }
    }
    var kinds = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float16Array, Float32Array,
        Float64Array, BigInt64Array, BigUint64Array];
"#;

fn result(js: &str) -> String {
    script::run(&format!("{LIB}{js}; var result = bad || 'ok';")).unwrap().global_text("result")
}

#[test]
fn a_read_of_each_type_at_each_offset_equals_reflect_get() {
    assert_eq!(result(r#"
        var bytes = new Uint8Array(96), r = 7;
        for (var i = 0; i < 96; i++) { r = (r * 1103515245 + 12345) % 2147483648; bytes[i] = r >> 8; }
        // NaN with a payload, -0, infinity and the largest values.
        bytes.set([1, 0, 0, 0, 0, 0, 248, 255, 0, 0, 0, 0, 0, 0, 0, 128, 255, 255, 255, 255, 255, 255, 255, 127, 255, 255, 255, 127, 0, 0, 128, 127], 0);
        kinds.forEach(function (K) {
            var w = K.BYTES_PER_ELEMENT;
            for (var off = 0; off + w <= 40; off += w) {
                check(K.name + '+' + off, new K(bytes.buffer, off, 5), 7);
                check(K.name + ' to the end +' + off, new K(bytes.buffer, off, (96 - off) / w | 0), 96 / w + 2);
            }
        });
    "#), "ok");
}

#[test]
fn a_write_of_each_value_leaves_the_bytes_of_reflect_set() {
    assert_eq!(result(r#"
        var values = [0, -0, 1, -1, 1.5, 2.5, -2.5, 127, 128, 255, 256, 300, -300, 32768, 65535, 65536, 2147483647, -2147483648, 2147483648,
            4294967295, 4294967296, 1e20, -1e20, 1e300, NaN, Infinity, -Infinity, 5e-324, 0.1, true, null, undefined, '7', 'x',
            { valueOf: function () { return 9; } }];
        kinds.slice(0, 10).forEach(function (K) {
            var a = new K(8), b = new K(8);
            values.forEach(function (v) {
                for (var i = 0; i < 10; i += 3) { a[i] = v; if (!Reflect.set(b, i, v) && i < 8 && !bad) bad = 'set'; }
                var x = new Uint8Array(a.buffer).join(), y = new Uint8Array(b.buffer).join();
                if (x !== y && !bad) bad = K.name + ' = ' + String(v) + ': ' + x + ' not ' + y;
                check(K.name, a, 10);
            });
        });
        var big = new BigInt64Array(1), threw = false;
        try { big[0] = 1; } catch (e) { threw = e instanceof TypeError; }
        big[0] = -5n;
        if (!threw || big[0] !== -5n) bad = bad || 'bigint';
    "#), "ok");
}

#[test]
fn a_view_that_is_out_of_bounds_detached_or_immutable_takes_all_the_steps() {
    assert_eq!(result(r#"
        kinds.slice(0, 10).forEach(function (K) {
            var w = K.BYTES_PER_ELEMENT, buf = new ArrayBuffer(8 * w, { maxByteLength: 16 * w });
            var fixed = new K(buf, w, 4), free = new K(buf, w);
            for (var i = 0; i < 7; i++) free[i] = i + 1;
            [8, 5, 4, 1, 0, 3, 16, 9].forEach(function (n) {
                buf.resize(n * w);
                check(K.name + ' fixed at ' + n, fixed, 6);
                check(K.name + ' free at ' + n, free, 17);
                var wants = n >= 5 ? 4 : 0;
                if (fixed.length !== wants && !bad) bad = 'length';
                fixed[2] = 77; free[n - 1] = 88;
                if ((fixed[2] === undefined) !== (n < 5) && !bad) bad = K.name + ' wrote out of bounds at ' + n;
                if (free[n - 1] !== undefined && !bad) bad = 'past the end at ' + n;
                if (n > 1 && free[n - 2] === undefined && !bad) bad = 'the last one at ' + n;
            });
            var d = new K(4); d[0] = 5;
            d.buffer.transfer();
            d[0] = 6;
            if (d[0] !== undefined && !bad) bad = 'detached';
            var im = new K(new K([1, 2, 3]).buffer.transferToImmutable());
            var refused = false;
            (function () { 'use strict'; try { im[1] = 9; } catch (e) { refused = true; } })();
            if ((im[1] !== 2 || !refused) && !bad) bad = 'immutable ' + im[1] + refused;
            check('immutable', im, 4);
        });
        // The value is converted before the bounds are looked at.
        var g = new ArrayBuffer(4, { maxByteLength: 8 }), u = new Uint8Array(g);
        u[6] = { valueOf: function () { g.resize(8); return 3; } };
        if (u[6] !== 3) bad = bad || 'grown in valueOf';
    "#), "ok");
}
