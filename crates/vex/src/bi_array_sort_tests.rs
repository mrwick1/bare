//! `Array.prototype.sort` and `toSorted`: the behavior that must not change, and the number of comparator calls.
use crate::script;

fn run(src: &str) -> String {
    let mut vm = script::run(src).unwrap();
    vm.global_text("result")
}

/// A stable reference sort and a seeded generator, in the scripts that need them.
const HELPERS: &str = r#"
    var seed = 12345;
    function rnd(n) { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n; }
    function refSort(items, lt) {
        var r = [];
        for (var i = 0; i < items.length; i++) {
            var j = r.length;
            while (j > 0 && lt(items[i], r[j - 1])) j--;
            r.splice(j, 0, items[i]);
        }
        return r;
    }
    function same(a, b) {
        if (a.length !== b.length) return false;
        for (var i = 0; i < a.length; i++) if (a[i] !== b[i] && !(a[i] !== a[i] && b[i] !== b[i])) return false;
        return true;
    }
"#;

#[test]
fn random_arrays_match_a_stable_reference_sort() {
    let src = format!("{HELPERS}{}", r#"
        var bad = '';
        for (var n = 0; n <= 200 && !bad; n++) {
            for (var round = 0; round < 3 && !bad; round++) {
                var spread = round === 0 ? 3 : round === 1 ? 20 : 100000;
                var items = [];
                for (var i = 0; i < n; i++) items.push({k: rnd(spread), i: i});
                var cmp = function (x, y) { return x.k - y.k; };
                var want = refSort(items, function (x, y) { return x.k < y.k; });
                var got = items.slice().sort(cmp);
                var ts = items.toSorted(cmp);
                if (!same(got, want)) bad = 'sort ' + n + ' ' + round;
                else if (!same(ts, want)) bad = 'toSorted ' + n + ' ' + round;
                // partly sorted input
                var part = want.slice();
                for (var m = 0; m < n / 20; m++) { var p = rnd(n), q = rnd(n), t = part[p]; part[p] = part[q]; part[q] = t; }
                var want2 = refSort(part, function (x, y) { return x.k < y.k; });
                if (!same(part.slice().sort(cmp), want2)) bad = 'part ' + n + ' ' + round;
                if (!same(part.slice().reverse().sort(cmp), refSort(part.slice().reverse(), function (x, y) { return x.k < y.k; }))) bad = 'rev ' + n + ' ' + round;
            }
        }
        // default sort: mixed values, holes, undefined
        for (n = 0; n <= 200 && !bad; n++) {
            var pool = [0, -0, 1, 2, 10, 9, 100, -1, 1.5, NaN, Infinity, 'a', 'B', 'ab', '', '10', '\uffff', '\u{10000}', '\ud800', null, true, false, [1, 2], {}, 1e21, 1e-7];
            var arr = [];
            for (i = 0; i < n; i++) { var r = rnd(30); if (r === 28) arr.length++; else if (r === 29) arr.push(undefined); else arr.push(pool[r % pool.length]); }
            var defs = 0, vals = [];
            for (i = 0; i < arr.length; i++) { if (i in arr) { if (arr[i] === undefined) defs++; else vals.push(arr[i]); } }
            want = refSort(vals, function (x, y) { return String(x) < String(y); });
            for (i = 0; i < defs; i++) want.push(undefined);
            var holes = arr.length - want.length;
            got = arr.slice(); got.sort();
            if (got.length !== arr.length || !same(got.slice(0, want.length), want)) bad = 'default ' + n;
            for (i = want.length; i < arr.length && !bad; i++) if (i in got) bad = 'hole ' + n;
            ts = arr.toSorted();
            for (i = 0; i < arr.length && !bad; i++) {
                var w = i < want.length ? want[i] : undefined;
                if (ts[i] !== w && !(w !== w && ts[i] !== ts[i])) bad = 'toSorted default ' + n;
            }
        }
        var result = bad || 'ok';
    "#);
    assert_eq!(run(&src), "ok");
}

#[test]
fn sorted_and_reversed_input_needs_n_minus_one_comparisons() {
    let src = format!("{HELPERS}{}", r#"
        var out = [];
        [0, 1, 2, 5, 16, 100, 1000].forEach(function (n) {
            var asc = [], desc = [], eq = [];
            for (var i = 0; i < n; i++) { asc.push(i); desc.push(n - i); eq.push(7); }
            [asc, desc, eq].forEach(function (a) {
                var calls = 0;
                var s = a.slice().sort(function (x, y) { calls++; return x - y; });
                var want = a.slice().sort(function (x, y) { return x - y; });
                out.push(n + ':' + (n === 0 ? 0 : calls <= n - 1 ? 'lin' : calls) + ':' + same(s, want));
            });
        });
        var result = out.join(' ');
    "#);
    let r = run(&src);
    assert!(!r.contains("false"), "{r}");
    assert_eq!(r.matches(":lin:").count(), 18, "{r}");
}

/// Every line is one case. The expected text was made by the code before the change (the natural merge sort and the native default sort).
#[test]
fn edge_cases_keep_their_results() {
    let src = r#"
        var log = [];
        function t(name, f) {
            var r;
            try { r = f(); } catch (e) { r = 'throws ' + e.name; }
            log.push(name + ': ' + r);
        }
        function j(a) { var s = []; for (var i = 0; i < a.length; i++) s.push(i in a ? (a[i] === undefined ? 'u' : String(a[i])) : '-'); return s.join(',') + '/' + a.length; }
        t('stable', function () { var a = []; for (var i = 0; i < 20; i++) a.push({k: i % 3, i: i}); a.sort(function (x, y) { return x.k - y.k; }); return a.map(function (x) { return x.k + '.' + x.i; }).join(' '); });
        t('undefined and holes', function () { var a = [3, undefined, 1, , 2, undefined, , 0]; var seen = []; a.sort(function (x, y) { seen.push(x + '|' + y); return x - y; }); return j(a) + ' ' + (seen.join().indexOf('undefined') < 0); });
        t('toSorted holes', function () { var a = [3, , 1, undefined, 2]; return j(a.toSorted()) + ' ' + j(a.toSorted(function (x, y) { return y - x; })); });
        t('nan comparator', function () { return j([3, 1, 2, 5, 4].sort(function () { return NaN; })); });
        t('string comparator', function () { return j([3, 1, 2, 5, 4].sort(function (x, y) { return String(x - y); })); });
        t('undefined comparator result', function () { return j([3, 1, 2].sort(function () {})); });
        t('boolean comparator', function () { return j([3, 1, 2, 9, 0, 7, 8].sort(function (x, y) { return x > y; })); });
        t('valueOf result', function () { return j([3, 1, 2, 5, 4].sort(function (x, y) { return {valueOf: function () { return x - y; }}; })); });
        t('throwing valueOf', function () { var a = [3, 1, 2]; try { a.sort(function () { return {valueOf: function () { throw new RangeError('x'); }}; }); } catch (e) { return e.name + ' ' + j(a); } });
        t('throw keeps array', function () { var a = [5, 4, 3, 2, 1, 0]; var n = 0; try { a.sort(function (x, y) { if (++n === 4) throw new Error('stop'); return x - y; }); } catch (e) { return e.message + ' ' + j(a); } });
        t('throw in toString', function () { var a = [3, {toString: function () { throw new TypeError('s'); }}, 1]; try { a.sort(); } catch (e) { return e.name + ' ' + a.length + ' ' + a[0] + ' ' + a[2]; } });
        t('toString calls', function () { var n = 0, o = {toString: function () { n++; return 'b'; }}; var a = [o, 'a', 'c']; a.sort(); return n > 0 && a[1] === o; });
        t('symbol', function () { return [Symbol('a'), 1].sort().length; });
        t('bad comparator arg', function () { return [1].sort(null); });
        t('bad comparator arg 2', function () { return [1].toSorted(5); });
        t('comparator pushes', function () { var a = [5, 3, 4, 1, 2]; a.sort(function (x, y) { a.push(0); return x - y; }); return j(a); });
        t('comparator shrinks', function () { var a = [5, 3, 4, 1, 2]; a.sort(function (x, y) { a.length = 2; return x - y; }); return j(a); });
        t('comparator edits', function () { var a = [5, 3, 4, 1, 2]; a.sort(function (x, y) { a[0] = 99; a[4] = 98; return x - y; }); return j(a); });
        t('comparator deletes', function () { var a = [5, 3, 4, 1, 2]; a.sort(function (x, y) { delete a[1]; return x - y; }); return j(a); });
        t('comparator freezes', function () { var a = [5, 3, 4, 1, 2]; a.sort(function (x, y) { Object.freeze(a); return x - y; }); return j(a); });
        t('toSorted comparator edits', function () { var a = [5, 3, 4, 1, 2]; var r = a.toSorted(function (x, y) { a[0] = 99; a.length = 1; return x - y; }); return j(r) + ' ' + j(a); });
        t('always 1', function () { return j([5, 3, 4, 1, 2, 9, 8, 7, 6, 0].sort(function () { return 1; })); });
        t('always -1', function () { return j([5, 3, 4, 1, 2, 9, 8, 7, 6, 0].sort(function () { return -1; })); });
        t('random-like keeps members', function () { var s = 7; var a = []; for (var i = 0; i < 50; i++) a.push(i); a.sort(function () { s = (s * 31 + 17) % 101; return s - 50; }); var sum = 0; for (i = 0; i < 50; i++) sum += a[i]; return a.length + ' ' + sum + ' ' + new Set(a).size; });
        t('array-like', function () { var o = {0: 'c', 1: 'a', 2: 'b', length: 3}; var r = Array.prototype.sort.call(o); return r === o && o[0] + o[1] + o[2]; });
        t('array-like holes', function () { var o = {0: 'c', 2: 'a', length: 4}; Array.prototype.sort.call(o); return Object.keys(o).join() + ' ' + o[0] + o[1]; });
        t('array-like toSorted', function () { return j(Array.prototype.toSorted.call({0: 'c', 1: 'a', length: 3})); });
        t('string receiver', function () { return Array.prototype.toSorted.call('cab').join(''); });
        t('string receiver sort', function () { return Array.prototype.sort.call('cab'); });
        t('null receiver', function () { return Array.prototype.sort.call(null); });
        t('frozen', function () { var a = Object.freeze([3, 1, 2]); try { a.sort(); } catch (e) { return e.name + ' ' + j(a); } });
        t('frozen sorted', function () { var a = Object.freeze([1, 2, 3]); try { a.sort(); } catch (e) { return e.name + ' ' + j(a); } return 'no throw'; });
        t('frozen empty', function () { return j(Object.freeze([]).sort()); });
        t('frozen toSorted', function () { return j(Object.freeze([3, 1, 2]).toSorted()); });
        t('non-writable index', function () { var a = [3, 1, 2]; Object.defineProperty(a, 1, {writable: false}); try { a.sort(); } catch (e) { return e.name + ' ' + j(a); } });
        t('getter', function () { var n = 0, a = [3, 1, 2]; Object.defineProperty(a, 0, {get: function () { n++; return 3; }, set: function (v) { this.v = v; }, configurable: true}); a.sort(); return n + ' ' + j(a); });
        t('proxy', function () { var log = []; var p = new Proxy([3, 1, 2], {get: function (t, k, r) { log.push('g' + String(k)); return Reflect.get(t, k, r); }, set: function (t, k, v, r) { log.push('s' + String(k)); return Reflect.set(t, k, v, r); }}); p.sort(); return log.join(); });
        t('proxy toSorted', function () { var p = new Proxy([3, 1, 2], {}); return j(p.toSorted()); });
        t('typed', function () { return new Int8Array([3, -1, 2]).sort().join() + ' ' + new Int8Array([3, -1, 2]).sort(function (a, b) { return b - a; }).join(); });
        t('proto elements', function () { Array.prototype[1] = 'p'; try { var a = [3, , 1]; a.sort(); return j(a); } finally { delete Array.prototype[1]; } });
        t('proto elements toSorted', function () { Array.prototype[1] = 'p'; try { return j([3, , 1].toSorted()); } finally { delete Array.prototype[1]; } });
        t('length over 2^32', function () { var o = {length: 4294967296}; try { Array.prototype.toSorted.call(o); } catch (e) { return e.name; } });
        t('default numbers', function () { return j([10, 9, 1, 100, -1, 1.5, 0, -0, NaN, Infinity, -Infinity, 1e21, 1e-7, 2, 20]); });
        t('default numbers sorted', function () { return j([10, 9, 1, 100, -1, 1.5, 0, -0, NaN, Infinity, -Infinity, 1e21, 1e-7, 2, 20].sort()); });
        t('default strings', function () { return j(['b', 'a', '', 'B', 'ab', 'a ', 'é', 'z', 'Z', '10', '9'].sort()); });
        t('utf-16 order', function () { return ['\uffff', '\u{10000}', '\ud7ff', '\ue000', '\ud800', '\udc00', 'a\u{1f600}', 'a\uffff', '\u{10000}\u{10000}', '\u{10000}'].sort().map(function (s) { return s.length + ':' + s.charCodeAt(0).toString(16) + ':' + s.charCodeAt(s.length - 1).toString(16); }).join(' '); });
        t('two-byte and one-byte', function () { return ['é', 'e', 'f', 'ĕ', 'ÿ', 'Ā', 'z'].sort().join(''); });
        t('ropes', function () { var a = []; var s = ''; for (var i = 0; i < 12; i++) { s += String.fromCharCode(122 - i); a.push(s + 'x'); } a.sort(); return a[0].length + ' ' + a[11].length + ' ' + a[0]; });
        t('mixed default', function () { return j([true, 'true', null, 'null', undefined, 3, '3', [3], {}, 'b'].sort()); });
        t('equal strings stay stable', function () { var o1 = new String('a'), o2 = new String('a'), o3 = new String('a'); var a = [o2, o1, o3, 'a', o1]; a.sort(); return (a[0] === o2) + ' ' + (a[1] === o1) + ' ' + (a[2] === o3) + ' ' + (a[3] === 'a') + ' ' + (a[4] === o1); });
        t('default after change of String.prototype', function () { var o = String.prototype.toString; String.prototype.toString = function () { return 'x'; }; try { return j(['b', 'a'].sort()); } finally { String.prototype.toString = o; } });
        t('sort returns this', function () { var a = [2, 1]; return a.sort() === a; });
        t('length and name', function () { return Array.prototype.sort.length + ' ' + Array.prototype.toSorted.length + ' ' + Array.prototype.sort.name; });
        t('big sparse', function () { var a = [3, 1, 2]; a[1000] = 0; a.length = 2000; a.sort(); return j(a.slice(0, 6)) + ' ' + a.length; });
        t('this as comparator thisArg', function () { var self; [2, 1].sort(function (x, y) { self = this; return x - y; }); return self === undefined || self === globalThis; });
        t('comparator args', function () { var seen = []; [1, 2, 3].sort(function (x, y) { seen.push(arguments.length); return x - y; }); return seen.every(function (n) { return n === 2; }); });
        t('deep recursion in comparator', function () { function f(n) { return n === 0 ? 0 : [2, 1].sort(function (a, b) { return f(n - 1) + a - b; })[0]; } return f(50); });
        var result = log.join('\n');
    "#;
    let want = "stable: 0.0 0.3 0.6 0.9 0.12 0.15 0.18 1.1 1.4 1.7 1.10 1.13 1.16 1.19 2.2 2.5 2.8 2.11 2.14 2.17\n\
        undefined and holes: 0,1,2,3,u,u,-,-/8 true\n\
        toSorted holes: 1,2,3,u,u/5 3,2,1,u,u/5\n\
        nan comparator: 3,1,2,5,4/5\n\
        string comparator: 1,2,3,4,5/5\n\
        undefined comparator result: 3,1,2/3\n\
        boolean comparator: 3,1,2,9,0,7,8/7\n\
        valueOf result: 1,2,3,4,5/5\n\
        throwing valueOf: RangeError 3,1,2/3\n\
        throw keeps array: stop 5,4,3,2,1,0/6\n\
        throw in toString: TypeError 3 3 1\n\
        toString calls: true\n\
        symbol: throws TypeError\n\
        bad comparator arg: throws TypeError\n\
        bad comparator arg 2: throws TypeError\n\
        comparator pushes: 1,2,3,4,5,0,0,0,0,0,0,0,0,0/14\n\
        comparator shrinks: 1,2,3,4,5/5\n\
        comparator edits: 1,2,3,4,5/5\n\
        comparator deletes: 1,2,3,4,5/5\n\
        comparator freezes: throws TypeError\n\
        toSorted comparator edits: 1,2,3,4,5/5 99/1\n\
        always 1: 5,3,4,1,2,9,8,7,6,0/10\n\
        always -1: 0,6,7,8,9,2,1,4,3,5/10\n\
        random-like keeps members: 50 1225 50\n\
        array-like: abc\n\
        array-like holes: 0,1,length ac\n\
        array-like toSorted: a,c,u/3\n\
        string receiver: abc\n\
        string receiver sort: throws TypeError\n\
        null receiver: throws TypeError\n\
        frozen: TypeError 3,1,2/3\n\
        frozen sorted: TypeError 1,2,3/3\n\
        frozen empty: /0\n\
        frozen toSorted: 1,2,3/3\n\
        non-writable index: TypeError 1,1,2/3\n\
        getter: 1 3,2,3/3\n\
        proxy: gsort,glength,g0,g1,g2,s0,s1,s2\n\
        proxy toSorted: 1,2,3/3\n\
        typed: -1,2,3 3,2,-1\n\
        proto elements: 1,3,p/3\n\
        proto elements toSorted: 1,3,p/3\n\
        length over 2^32: RangeError\n\
        default numbers: 10,9,1,100,-1,1.5,0,0,NaN,Infinity,-Infinity,1e+21,1e-7,2,20/15\n\
        default numbers sorted: -1,-Infinity,0,0,1,1.5,10,100,1e+21,1e-7,2,20,9,Infinity,NaN/15\n\
        default strings: ,10,9,B,Z,a,a ,ab,b,z,é/11\n\
        utf-16 order: 3:61:de00 2:61:ffff 1:d7ff:d7ff 1:d800:d800 2:d800:dc00 2:d800:dc00 4:d800:dc00 1:dc00:dc00 1:e000:e000 1:ffff:ffff\n\
        two-byte and one-byte: efzéÿĀĕ\n\
        ropes: 2 4 zx\n\
        mixed default: 3,3,3,[object Object],b,null,null,true,true,u/10\n\
        equal strings stay stable: true true true true true\n\
        default after change of String.prototype: a,b/2\n\
        sort returns this: true\n\
        length and name: 1 1 sort\n\
        big sparse: 0,1,2,3,-,-/6 2000\n\
        this as comparator thisArg: true\n\
        comparator args: true\n\
        deep recursion in comparator: 2";
    assert_eq!(run(src), want);
}

/// A setter or a read-only element on `Array.prototype` must not reach the lists that the sort makes for itself.
#[test]
fn elements_of_the_prototype_do_not_reach_the_lists_of_the_sort() {
    let src = r#"
        var a = [], b = [], hits = 0;
        for (var i = 0; i < 200; i++) { a.push((i * 37) % 211); b.push(a[i]); }
        Object.defineProperty(Array.prototype, 0, {get: function () { return 'P'; }, set: function () { hits++; }, configurable: true});
        Object.defineProperty(Array.prototype, 1, {value: 'q', writable: false, configurable: true});
        a.sort(function (x, y) { return x - y; });
        b.sort();
        delete Array.prototype[0];
        delete Array.prototype[1];
        var ok = 0;
        for (i = 1; i < 200; i++) if (a[i - 1] <= a[i] && String(b[i - 1]) <= String(b[i])) ok++;
        var result = ok + ' ' + hits;
    "#;
    assert_eq!(run(src), "199 0");
}
