//! Typed array copies that change the element type, and the sort of a typed array: the results of every pair of types, NaN, -0,
//! clamping, BigInt, aliased and shared buffers, and a buffer that a script resizes or detaches in the middle.

use crate::script;

const HEAD: &str = r#"
    var out = [];
    function show(a) { return Array.from(a, x => Object.is(x, -0) ? '-0' : String(x)).join(); }
    function t(name, f) { try { out.push(name + '=' + f()); } catch (e) { out.push(name + '!' + e.constructor.name); } }
    var vals = [0, -0, 1, -1, 1.5, -1.5, 254.5, 255.5, 256, -129, 65535, 65536, 2 ** 31, 2 ** 32 + 3, NaN, Infinity, -Infinity, 1e10, 0.1, 65519, 65520, 1e-8];
    function digest(rows) { const s = rows.join('|'); let h = 2166136261; for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619) >>> 0; return s.length + ':' + h; }
    var names = ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array', 'Uint32Array', 'Float16Array', 'Float32Array', 'Float64Array'];
"#;

fn run(body: &str) -> String {
    let mut vm = script::load(&format!("{HEAD}{body}\nvar result = out.join('|');")).unwrap();
    vm.realm.install_test262_shared_memory(true);
    vm.run_main(0).unwrap();
    vm.global_text("result")
}

#[test]
fn set_and_constructor_convert_between_every_pair_of_types() {
    let r = run(r#"
        const rows = [];
        for (const S of names) for (const D of names) {
            try {
                const s = new self[S](vals);
                const d = new self[D](vals.length + 2);
                d.set(s, 1);
                rows.push(S + '>' + D + '=' + show(d) + ';' + show(new self[D](s)) + ';' + show(self[D].from(s)));
            } catch (e) { rows.push(S + '>' + D + '!' + e.constructor.name); }
        }
        out.push(rows.length + ' ' + digest(rows));
        for (const k of [1, 11, 21, 32, 38, 46, 57, 68, 79, 89, 99]) out.push(rows[k]);
    "#);
    assert_eq!(r, EXPECTED_ALL);
}

#[test]
fn bigint_arrays_copy_bits_and_refuse_numbers() {
    let r = run(r#"
        const big = new BigInt64Array([-1n, 0n, 5n, -(2n ** 63n), 2n ** 63n - 1n]);
        const ubig = new BigUint64Array(5);
        ubig.set(big);
        t('big>ubig', () => show(ubig));
        t('ubig>big', () => { const c = new BigInt64Array(5); c.set(ubig); return show(c); });
        t('new', () => show(new BigUint64Array(big)));
        t('num>big', () => new BigInt64Array(2).set(new Uint8Array(2)));
        t('big>num', () => new Float64Array(5).set(big));
        t('new num>big', () => new BigInt64Array(new Uint8Array(2)));
        t('new big>num', () => new Uint8Array(big));
    "#);
    assert_eq!(
        r,
        "big>ubig=18446744073709551615,0,5,9223372036854775808,9223372036854775807|\
         ubig>big=-1,0,5,-9223372036854775808,9223372036854775807|\
         new=18446744073709551615,0,5,9223372036854775808,9223372036854775807|\
         num>big!TypeError|big>num!TypeError|new num>big!TypeError|new big>num!TypeError"
    );
}

#[test]
fn set_into_the_same_buffer_reads_the_source_first() {
    let r = run(r#"
        t('u8>u16 overlap', () => { const b = new ArrayBuffer(16); const u8 = new Uint8Array(b); u8.set([1, 2, 3, 4, 5, 6, 7, 8]); const u16 = new Uint16Array(b, 2, 4); u16.set(u8.subarray(0, 4)); return show(u8); });
        t('f64>u8 overlap', () => { const b = new ArrayBuffer(24); const f = new Float64Array(b); f.set([1.5, 2.5, 3.5]); const u8 = new Uint8Array(b, 1); u8.set(f); return show(u8.subarray(0, 4)); });
        t('i16>f32 overlap', () => { const b = new ArrayBuffer(16); const s = new Int16Array(b, 0, 4); s.set([-1, 2, -3, 4]); const f = new Float32Array(b, 4, 3); f.set(s.subarray(1)); return show(new Uint8Array(b)); });
        t('offset', () => { const d = new Int8Array(6); d.set(new Float64Array([200, -200, 3.9]), 2); return show(d); });
        t('range', () => new Uint8Array(2).set(new Float64Array(3)));
        t('range offset', () => new Uint8Array(4).set(new Float64Array(3), 2));
        t('empty', () => { const d = new Uint8Array(2); d.set(new Float64Array(0), 2); return show(d); });
    "#);
    assert_eq!(r, EXPECTED_OVERLAP);
}

#[test]
fn shared_and_resizable_buffers_copy_between_types() {
    let r = run(r#"
        t('shared dst', () => { const d = new Int16Array(new SharedArrayBuffer(8)); d.set(new Float64Array([1.5, -2.5, 70000, NaN])); return show(d); });
        t('shared src', () => { const s = new Float32Array(new SharedArrayBuffer(16)); s.set([1.5, -2.5, 3, 1e10]); return show(new Uint8Array(s)) + ';' + show(new Int32Array(4).fill(9).subarray(0, 4)); });
        t('shared both', () => { const s = new Uint8Array(new SharedArrayBuffer(4)); s.set([250, 251, 252, 253]); const d = new Int8Array(new SharedArrayBuffer(4)); d.set(s); return show(d); });
        t('shared same buffer', () => { const b = new SharedArrayBuffer(16); const a = new Uint8Array(b); a.set([1, 2, 3, 4, 5, 6, 7, 8]); const c = new Uint16Array(b, 2, 4); c.set(a.subarray(0, 4)); return show(a); });
        t('length-tracking src', () => { const rab = new ArrayBuffer(4, { maxByteLength: 8 }); const s = new Uint8Array(rab); s.set([1, 2, 3, 4]); rab.resize(6); return show(new Float32Array(s)); });
        t('length-tracking dst', () => { const rab = new ArrayBuffer(4, { maxByteLength: 8 }); const d = new Int16Array(rab); d.set(new Float64Array([1, 2]), 0); rab.resize(8); return show(d); });
        t('offset resizes', () => { const rab = new ArrayBuffer(8, { maxByteLength: 8 }); const d = new Uint8Array(rab); d.set(new Float64Array([1, 2]), { valueOf() { rab.resize(1); return 0; } }); return show(d); });
        t('offset detaches', () => { const b = new ArrayBuffer(8); const d = new Uint8Array(b); d.set(new Float64Array([1, 2]), { valueOf() { b.transfer(); return 0; } }); return show(d); });
    "#);
    assert_eq!(r, EXPECTED_SHARED);
}

#[test]
fn sort_orders_every_type() {
    let r = run(r#"
        const rows = [];
        for (const S of names.concat(['BigInt64Array', 'BigUint64Array'])) {
            try {
                const big = S.startsWith('Big');
                const v = big ? [3n, -1n, 0n, 2n ** 63n - 1n, -(2n ** 63n), 7n, 7n, 1n] : vals.concat(vals.slice().reverse());
                const a = new self[S](v);
                const sorted = a.toSorted();
                const same = a.sort();
                rows.push(S + '=' + show(a) + ';' + show(sorted) + ';' + (same === a) + ';' + show(new self[S](v).sort((x, y) => (y > x) - (y < x))));
            } catch (e) { rows.push(S + '!' + e.constructor.name); }
        }
        out.push(rows.length + ' ' + digest(rows));
        out.push(rows[2].split('=')[1].slice(0, 80), rows[9].split(';')[0].slice(-60), rows[10].slice(0, 120), rows[11].slice(0, 100));
        t('empty', () => show(new Uint8Array(0).sort()) + show(new Float64Array(0).toSorted()));
        t('one', () => show(new Float64Array([NaN]).sort()));
        t('zeros', () => show(new Float64Array([0, -0, 0, -0, NaN, -Infinity, Infinity]).sort()));
        t('subarray', () => { const a = new Uint8Array([9, 8, 7, 6, 5, 4]); a.subarray(1, 5).sort(); return show(a); });
        t('f16', () => show(new Float16Array([3, -1, NaN, 0.5, -0]).toSorted()));
    "#);
    assert_eq!(r, EXPECTED_SORT);
}

#[test]
fn sort_writes_only_what_is_left_after_the_comparator_shrinks_or_detaches_the_buffer() {
    let r = run(r#"
        t('shrinks', () => { const rab = new ArrayBuffer(6, { maxByteLength: 8 }); const a = new Uint8Array(rab); a.set([5, 4, 3, 2, 1, 0]); let done = false; a.sort((x, y) => { if (!done) { done = true; rab.resize(3); } return x - y; }); return show(a) + ';' + rab.byteLength; });
        t('shrinks wide', () => { const rab = new ArrayBuffer(24, { maxByteLength: 24 }); const a = new Float64Array(rab); a.set([3, 2, 1]); let done = false; a.sort((x, y) => { if (!done) { done = true; rab.resize(8); } return x - y; }); return show(a); });
        t('detaches', () => { const b = new ArrayBuffer(4); const a = new Uint8Array(b); a.set([3, 2, 1, 0]); a.sort((x, y) => { b.transfer(); return x - y; }); return a.length + ':' + b.detached; });
        t('toSorted shrinks', () => { const rab = new ArrayBuffer(4, { maxByteLength: 8 }); const a = new Uint8Array(rab); a.set([3, 2, 1, 0]); let done = false; const r = a.toSorted((x, y) => { if (!done) { done = true; rab.resize(2); } return x - y; }); return show(r); });
        t('grows', () => { const rab = new ArrayBuffer(3, { maxByteLength: 8 }); const a = new Uint8Array(rab); a.set([3, 2, 1]); let done = false; a.sort((x, y) => { if (!done) { done = true; rab.resize(8); } return x - y; }); return show(a); });
    "#);
    assert_eq!(r, EXPECTED_SORT_RESIZE);
}

const EXPECTED_ALL: &str = "100 26027:713457608|Int8Array>Uint8Array=0,0,0,1,255,1,255,254,255,0,127,255,0,0,3,0,0,0,0,0,239,240,0,0;0,0,1,255,1,255,254,255,0,127,255,0,0,3,0,0,0,0,0,239,240,0;0,0,1,255,1,255,254,255,0,127,255,0,0,3,0,0,0,0,0,239,240,0|Uint8Array>Uint8Array=0,0,0,1,255,1,255,254,255,0,127,255,0,0,3,0,0,0,0,0,239,240,0,0;0,0,1,255,1,255,254,255,0,127,255,0,0,3,0,0,0,0,0,239,240,0;0,0,1,255,1,255,254,255,0,127,255,0,0,3,0,0,0,0,0,239,240,0|Uint8ClampedArray>Uint8Array=0,0,0,1,0,2,0,254,255,255,0,255,255,255,255,0,255,0,255,0,255,255,0,0;0,0,1,0,2,0,254,255,255,0,255,255,255,255,0,255,0,255,0,255,255,0;0,0,1,0,2,0,254,255,255,0,255,255,255,255,0,255,0,255,0,255,255,0|Int16Array>Uint8ClampedArray=0,0,0,1,0,1,0,254,255,255,0,0,0,0,3,0,0,0,0,0,0,0,0,0;0,0,1,0,1,0,254,255,255,0,0,0,0,3,0,0,0,0,0,0,0,0;0,0,1,0,1,0,254,255,255,0,0,0,0,3,0,0,0,0,0,0,0,0|Int16Array>Float32Array=0,0,0,1,-1,1,-1,254,255,256,-129,-1,0,0,3,0,0,0,-7168,0,-17,-16,0,0;0,0,1,-1,1,-1,254,255,256,-129,-1,0,0,3,0,0,0,-7168,0,-17,-16,0;0,0,1,-1,1,-1,254,255,256,-129,-1,0,0,3,0,0,0,-7168,0,-17,-16,0|Uint16Array>Uint32Array=0,0,0,1,65535,1,65535,254,255,256,65407,65535,0,0,3,0,0,0,58368,0,65519,65520,0,0;0,0,1,65535,1,65535,254,255,256,65407,65535,0,0,3,0,0,0,58368,0,65519,65520,0;0,0,1,65535,1,65535,254,255,256,65407,65535,0,0,3,0,0,0,58368,0,65519,65520,0|Int32Array>Float16Array=0,0,0,1,-1,1,-1,254,255,256,-129,Infinity,Infinity,-Infinity,3,0,0,0,Infinity,0,65504,Infinity,0,0;0,0,1,-1,1,-1,254,255,256,-129,Infinity,Infinity,-Infinity,3,0,0,0,Infinity,0,65504,Infinity,0;0,0,1,-1,1,-1,254,255,256,-129,Infinity,Infinity,-Infinity,3,0,0,0,Infinity,0,65504,Infinity,0|Uint32Array>Float32Array=0,0,0,1,4294967296,1,4294967296,254,255,256,4294967040,65535,65536,2147483648,3,0,0,0,1410065408,0,65519,65520,0,0;0,0,1,4294967296,1,4294967296,254,255,256,4294967040,65535,65536,2147483648,3,0,0,0,1410065408,0,65519,65520,0;0,0,1,4294967296,1,4294967296,254,255,256,4294967040,65535,65536,2147483648,3,0,0,0,1410065408,0,65519,65520,0|Float16Array>Float64Array=0,0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,Infinity,Infinity,Infinity,Infinity,NaN,Infinity,-Infinity,Infinity,0.0999755859375,65504,Infinity,0,0;0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,Infinity,Infinity,Infinity,Infinity,NaN,Infinity,-Infinity,Infinity,0.0999755859375,65504,Infinity,0;0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,Infinity,Infinity,Infinity,Infinity,NaN,Infinity,-Infinity,Infinity,0.0999755859375,65504,Infinity,0|Float32Array>Float64Array=0,0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,65535,65536,2147483648,4294967296,NaN,Infinity,-Infinity,10000000000,0.10000000149011612,65519,65520,9.99999993922529e-9,0;0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,65535,65536,2147483648,4294967296,NaN,Infinity,-Infinity,10000000000,0.10000000149011612,65519,65520,9.99999993922529e-9;0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,65535,65536,2147483648,4294967296,NaN,Infinity,-Infinity,10000000000,0.10000000149011612,65519,65520,9.99999993922529e-9|Float64Array>Float64Array=0,0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,65535,65536,2147483648,4294967299,NaN,Infinity,-Infinity,10000000000,0.1,65519,65520,1e-8,0;0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,65535,65536,2147483648,4294967299,NaN,Infinity,-Infinity,10000000000,0.1,65519,65520,1e-8;0,-0,1,-1,1.5,-1.5,254.5,255.5,256,-129,65535,65536,2147483648,4294967299,NaN,Infinity,-Infinity,10000000000,0.1,65519,65520,1e-8";
const EXPECTED_OVERLAP: &str = "u8>u16 overlap=1,2,1,0,2,0,3,0,4,0,0,0,0,0,0,0|f64>u8 overlap=1,2,3,0|i16>f32 overlap=255,255,2,0,0,0,0,64,0,0,64,192,0,0,128,64|offset=0,0,-56,56,3,0|range!RangeError|range offset!RangeError|empty=0,0";
const EXPECTED_SHARED: &str = "shared dst=1,-2,4464,0|shared src=1,254,3,0;9,9,9,9|shared both=-6,-5,-4,-3|shared same buffer=1,2,1,0,2,0,3,0,4,0,0,0,0,0,0,0|length-tracking src=1,2,3,4,0,0|length-tracking dst=1,2,0,0|offset resizes!RangeError|offset detaches!TypeError";
const EXPECTED_SORT: &str = "12 6323:3232520845|0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1,2,2,254,254,255,255,255,255,255,255,255,|4294967299,10000000000,10000000000,Infinity,Infinity,NaN,NaN|BigInt64Array=-9223372036854775808,-1,0,1,3,7,7,9223372036854775807;-9223372036854775808,-1,0,1,3,7,7,922337203685477580|BigUint64Array=0,1,3,7,7,9223372036854775807,9223372036854775808,18446744073709551615;0,1,3,7,7,9223|empty=|one=NaN|zeros=-Infinity,-0,-0,0,0,Infinity,NaN|subarray=9,5,6,7,8,4|f16=-1,-0,0.5,3,NaN";
const EXPECTED_SORT_RESIZE: &str = "shrinks=0,1,2;3|shrinks wide=1|detaches!TypeError|toSorted shrinks=0,1,2,3|grows=1,2,3,0,0,0,0,0";
