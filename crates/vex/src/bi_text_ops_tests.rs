//! The text functions work on the bytes of a one-byte string. Each result must be the one of the units, for both forms of a string.
use crate::script::load;

fn check(source: &str, expected: &str) {
    let mut vm = load(source).unwrap_or_else(|err| panic!("{err}"));
    vm.run_main(0).expect("the script runs");
    assert_eq!(vm.global_text("r"), expected);
}

/// Functions with the plain steps, and texts of both forms with many matches.
const HEAD: &str = "
    var seed = 7, bad = [], r, i, SETS = ['ab', 'abAB', 'a\\u00e9\\u00c9\\u00f7\\u00d7\\u00fe\\u00de', 'ab\\u8a9e', '\\u8a9e\\u0101\\u0100', 'a\\ud83d\\ude00', '%&a \\u00e9'];
    function rnd(n) { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n }
    function text(set, n) { var t = ''; while (t.length < n) t += set[rnd(set.length)]; return t }
    function places(s, p, max) { var out = [], at = 0; while (at + p.length <= s.length && out.length < max) { var k = 0; while (k < p.length && s.charCodeAt(at + k) == p.charCodeAt(k)) k++; if (k == p.length) { out.push(at); at += p.length || 1 } else at++ } return out }
";

#[test]
fn split_and_replace_give_the_result_of_the_steps() {
    check(&format!("{HEAD}
        for (i = 0; i < 4000; i++) {{
            var s = text(SETS[i % 7], rnd(i % 50 ? 12 : 90)), p = text(SETS[rnd(3) ? i % 7 : rnd(7)], rnd(4)), lim = rnd(3) ? undefined : rnd(5);
            var want = [], at = 0, all = places(s, p, 1e9);
            if (p == '') for (var j = 0; j < s.length; j++) want.push(s.charAt(j));
            else {{ all.forEach(function (k) {{ want.push(s.slice(at, k)); at = k + p.length }}); want.push(s.slice(at)) }}
            if (lim !== undefined) want = want.slice(0, lim);
            if (JSON.stringify(s.split(p, lim)) != JSON.stringify(want)) bad.push('split' + i);
            for (var one = 0; one < 2; one++) {{
                var out = ''; at = 0; (one ? all.slice(0, 1) : all).forEach(function (k) {{ out += s.slice(at, k) + '<' + p + '>'; at = k + p.length }}); out += s.slice(at);
                if ((one ? s.replace(p, '<$&>') : s.replaceAll(p, '<$&>')) != out || (one ? s.replace(p, function (m) {{ return '<' + m + '>' }}) : s.replaceAll(p, function (m) {{ return '<' + m + '>' }})) != out) bad.push('replace' + i + one);
            }}
        }}
        r = bad.slice(0, 5).join() || 'ok'"), "ok");
    check("var log = '', r = 'a,b,c'.split({ toString() { log += 'sep'; return ',' } }, { valueOf() { log += 'lim'; return 2 } }).join('|') + log + [''.split(','), ''.split(''), 'a'.split(undefined, 0), 'ab'.split('ab')].map(function (x) { return x.length }) + 'x'.replace('x', '$$') + 'abc'.replace('b', \"$'$`\")", "a|blimsep1,0,0,2$acac");
}

#[test]
fn case_maps_keep_the_form_of_each_character() {
    check(&format!("{HEAD}
        for (i = 0; i < 0x10000; i++) {{
            var c = String.fromCharCode(i), lone = i >= 0xd800 && i < 0xe000;
            if (lone && (c.toLowerCase() != c || ('a' + c).toUpperCase() != 'A' + c)) bad.push(i);
            if (i < 256 && ((c + '\\u8a9e').toLowerCase() != c.toLowerCase() + '\\u8a9e' || (c + '\\u8a9e').toUpperCase() != c.toUpperCase() + '\\u8a9e' || c.toLocaleUpperCase() != c.toUpperCase() || c.toLocaleLowerCase() != c.toLowerCase())) bad.push('latin' + i);
        }}
        r = (bad.slice(0, 5).join() || 'ok') + ['Stra\\u00dfe \\u00b5\\u00ff', 'AbC', '\\u0391\\u03a3', '\\ud83d\\ude00x\\ud801\\udc00', '\\u0130'].map(function (s) {{ return s.toUpperCase() + s.toLowerCase() }})"),
        "okSTRASSE \u{39c}\u{178}stra\u{df}e \u{b5}\u{ff},ABCabc,\u{391}\u{3a3}\u{3b1}\u{3c2},\u{1f600}X\u{10400}\u{1f600}x\u{10428},\u{130}i\u{307}");
}

#[test]
fn compare_and_encode_agree_for_both_forms() {
    check(&format!("{HEAD}
        for (i = 0; i < 3000; i++) {{
            var a = text(SETS[i % 7], rnd(6)), b = rnd(3) ? text(SETS[rnd(7)], rnd(6)) : a, k = 0;
            while (k < a.length && k < b.length && a.charCodeAt(k) == b.charCodeAt(k)) k++;
            var d = k < a.length && k < b.length ? a.charCodeAt(k) - b.charCodeAt(k) : a.length - b.length;
            if (a < b != d < 0 || a > b != d > 0 || a <= b != d <= 0 || (a == b) != (d == 0)) bad.push('cmp' + i);
        }}
        r = (bad.slice(0, 5).join() || 'ok') + ['\\ud83dx\\u00e9', 'a\\u8a9e', ''].map(function (s) {{ return Array.from(new TextEncoder().encode(s)).join('.') }}).join('|')
            + encodeURIComponent('a/b \\u00e9\\u8a9e\\ud83d\\ude00~!') + encodeURI('a/b?c=%#') + ['repeat', 'padEnd'].map(function (k) {{ return '\\u00e9b'[k](5) }})"),
        "ok239.191.189.120.195.169|97.232.170.158|a%2Fb%20%C3%A9%E8%AA%9E%F0%9F%98%80~!a/b?c=%25#\u{e9}b\u{e9}b\u{e9}b\u{e9}b\u{e9}b,\u{e9}b   ");
}

#[test]
fn a_character_that_normalize_skips_does_not_change() {
    let mut run = String::new();
    for u in (0..=0xFFFFu16).filter(|&u| crate::bi_string_more::nfc_stays(u)) {
        let c = char::from_u32(u as u32).expect("not a surrogate");
        assert_eq!(bare_unicode::nfc(&c.to_string()), c.to_string(), "U+{u:04X}");
        run.push(c);
    }
    assert_eq!(bare_unicode::nfc(&run), run);
    // No character of the list joins the one before it.
    let bases: Vec<char> = ('A'..='z').chain(['か', 'は', '가', 'и', 'é']).collect();
    for c in run.chars() {
        let text: String = bases.iter().flat_map(|&b| [b, c]).collect();
        assert_eq!(bare_unicode::nfc(&text), text, "U+{:04X}", c as u32);
    }
    check("var r = ['e\\u0301', 'か\\u3099', '\\u1100\\u1161', '\\u212b', '語e', '\\ud800e\\u0301'].map(function (s) { return s.normalize().length + '' + s.normalize('NFD').length }).join(); try { ''.normalize('x') } catch (e) { r += e.name }", "12,12,12,12,22,23RangeError");
}

#[test]
fn to_fixed_agrees_with_the_exact_expansion() {
    // `BigInt` gives the exact value of the number, so the two ways to round have no code in common.
    check(&format!("{HEAD}
        function exact(x, d) {{
            var s = 0n; while (x != Math.floor(x)) {{ x *= 2; s++ }}
            var n = BigInt(x) * 10n ** BigInt(d), q = s ? (n >> s) + ((n >> (s - 1n)) & 1n) : n, t = String(q);
            if (d) {{ while (t.length <= d) t = '0' + t; t = t.slice(0, -d) + '.' + t.slice(-d) }}
            return t;
        }}
        var X = [0, 1, 0.5, 1.5, 2.5, 0.05, 1.005, 0.03125, 8.345, 99.995, 0.999999, 9007199254740991, 9007199254740992, 1e20, 123456789.987654321, 1e-7, 5e-324, 2e-30];
        for (i = 0; i < 3000; i++) {{
            var x = i < X.length ? X[i] : (rnd(32768) * 32768 + rnd(32768)) / Math.pow(rnd(2) ? 2 : 10, rnd(20)), d = i < X.length ? i % 7 : rnd(24);
            if (x > 1e-30 || x == 0) {{ if (x.toFixed(d) != exact(x, d)) bad.push(x + ':' + d); if ((-x).toFixed(d) != (x ? '-' : '') + exact(x, d)) bad.push('-' + x) }}
        }}
        r = (bad.slice(0, 5).join() || 'ok') + [(5e-324).toFixed(3), (1.45).toFixed(1), (-1.5).toFixed(0), (-1e-9).toFixed(2), (0).toFixed(20), (1e21).toFixed(2), (0.0625).toLocaleString(), (1234.5675).toLocaleString()].join()"),
        "ok0.000,1.4,-2,-0.00,0.00000000000000000000,1e+21,0.063,1,234.568");
}

#[test]
fn to_precision_rounds_as_the_exact_expansion() {
    check(&format!("{HEAD}
        for (i = 0; i < 1500; i++) {{
            var x = rnd(32768) * 32768 + rnd(32768) + 1, p = 1 + rnd(12), t = String(x), d = t.slice(0, p), k = Math.pow(2, rnd(12));
            // An integer has its own digits.
            if (t.length > p) {{ d = BigInt(d) + (t[p] >= '5' ? 1n : 0n); if (Number(x.toPrecision(p)) != Number(String(d) + '0'.repeat(t.length - p))) bad.push(x + ':' + p) }}
            // A sum of powers of two: exact with 30 digits.
            if (Number((x / k).toPrecision(30)) != x / k || Number((x / k).toExponential(29)) != x / k) bad.push(x / k);
        }}
        r = (bad.slice(0, 5).join() || 'ok') + [25..toExponential(0), 2.5.toPrecision(1), 1.45.toPrecision(2), 0.000001.toPrecision(3), 1e21.toPrecision(3), 99.99.toPrecision(3), 1.25.toPrecision(2), 123.456.toPrecision(4), 0.1.toPrecision(21)].join()"),
        "ok3e+1,3,1.4,0.00000100,1.00e+21,100,1.3,123.5,0.100000000000000005551");
}
