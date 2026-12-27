// Differential tests of substring results (`Str::slice`). A long substring may be a view of its parent. Each program cuts strings
// with `substring`, `slice` and `substr`, and checks every result against a reference that is built from the code units with
// `String.fromCharCode`, so the reference never goes through a cut. The tests pass on the code before the views too.
use crate::heap::Trigger;
use crate::script::load;

/// The helpers of every program: a seeded random source, the units of a string, a string from units, and `chk`, which compares the
/// string `v` with the string `r` of the same units in many ways and records each difference in `bad`.
const LIB: &str = r#"
var seed = SEED, bad = [], checks = 0, MIRI = MIRIFLAG;
function rnd(n) { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return (seed >> 4) % n; }
function codes(s) { var a = []; for (var i = 0; i < s.length; i++) a.push(s.charCodeAt(i)); return a; }
function fromCodes(a) { var s = ''; for (var i = 0; i < a.length; i += 1000) s += String.fromCharCode.apply(null, a.slice(i, i + 1000)); return s; }
function T(f) { try { return String(f()); } catch (e) { return 'throw ' + e.name; } }
function eq(label, x, y) { checks++; if (!Object.is(x, y)) bad.push(label + ': ' + String(x).slice(0, 40) + ' != ' + String(y).slice(0, 40)); }
function chk(tag, v, r) {
  eq(tag + ' ===', v === r, true);
  eq(tag + ' ==', v == r, true);
  eq(tag + ' len', v.length, r.length);
  eq(tag + ' !==', v !== r + 'x', true);
  eq(tag + ' lt', v < r + 'x', true);
  eq(tag + ' cmp', v.localeCompare(r), 0);
  var n = v.length;
  for (var k = 0; k < 6 && n > 0; k++) {
    var i = rnd(n);
    eq(tag + ' charCodeAt', v.charCodeAt(i), r.charCodeAt(i));
    eq(tag + ' [i]', v[i], r[i]);
    eq(tag + ' at', v.at(i - n), r.at(i - n));
    eq(tag + ' codePointAt', v.codePointAt(i), r.codePointAt(i));
  }
  eq(tag + ' charCodeAt oob', v.charCodeAt(n), r.charCodeAt(n));
  for (var p of ['a', 'e', ' ', 'zz', '\u00e9', '\u20ac', 'ab ']) {
    eq(tag + ' indexOf ' + p, v.indexOf(p), r.indexOf(p));
    eq(tag + ' lastIndexOf ' + p, v.lastIndexOf(p), r.lastIndexOf(p));
    eq(tag + ' includes ' + p, v.includes(p), r.includes(p));
  }
  eq(tag + ' indexOf from', v.indexOf('a', n >> 1), r.indexOf('a', n >> 1));
  eq(tag + ' startsWith', v.startsWith(r.slice(0, 3)), true);
  eq(tag + ' endsWith', v.endsWith(r.slice(-3)), true);
  var re = /[aeiou]+/g, re2 = /[aeiou]+/g;
  re.lastIndex = re2.lastIndex = n >> 2;
  var m = re.exec(v), m2 = re2.exec(r);
  eq(tag + ' exec', m && m.index + ':' + m[0] + ':' + re.lastIndex, m2 && m2.index + ':' + m2[0] + ':' + re2.lastIndex);
  var y = /(?<w>[a-z]+)( )?/y, y2 = /(?<w>[a-z]+)( )?/y;
  y.lastIndex = y2.lastIndex = n >> 1;
  var g = y.exec(v), g2 = y2.exec(r);
  eq(tag + ' sticky', g && g.index + ':' + g[0] + ':' + g.groups.w + ':' + g[2] + ':' + y.lastIndex, g2 && g2.index + ':' + g2[0] + ':' + g2.groups.w + ':' + g2[2] + ':' + y2.lastIndex);
  eq(tag + ' match', T(() => v.match(/b[a-z]/g)), T(() => r.match(/b[a-z]/g)));
  eq(tag + ' search', v.search(/[0-9]/), r.search(/[0-9]/));
  eq(tag + ' split', JSON.stringify(v.split(' ')), JSON.stringify(r.split(' ')));
  eq(tag + ' split re', JSON.stringify(v.split(/[ae]/, 20)), JSON.stringify(r.split(/[ae]/, 20)));
  eq(tag + ' replace', v.replace(/a/g, 'b'), r.replace(/a/g, 'b'));
  eq(tag + ' replace fn', v.replace(/[0-9]+/g, function (d) { return '<' + d + '>'; }), r.replace(/[0-9]+/g, function (d) { return '<' + d + '>'; }));
  eq(tag + ' replace str', v.replace('e', '$&$&'), r.replace('e', '$&$&'));
  var mp = new Map(), st = new Set(), ob = {};
  mp.set(v, 1); st.add(v); ob[v] = 2;
  eq(tag + ' map', mp.get(r), 1);
  eq(tag + ' set', st.has(r), true);
  eq(tag + ' obj', ob[r], 2);
  eq(tag + ' in', r in ob, true);
  eq(tag + ' keys', Object.keys(ob)[0] === r, true);
  mp.set(r, 3);
  eq(tag + ' map size', mp.size, 1);
  var o2 = {}; o2[r] = 1; o2[v] = 2;
  eq(tag + ' obj size', Object.keys(o2).length, 1);
  if (MIRI) return;
  eq(tag + ' upper', v.toUpperCase(), r.toUpperCase());
  eq(tag + ' lower', v.toLowerCase(), r.toLowerCase());
  eq(tag + ' trim', v.trim(), r.trim());
  eq(tag + ' trimEnd', v.trimEnd(), r.trimEnd());
  eq(tag + ' trimStart', v.trimStart(), r.trimStart());
  eq(tag + ' json', JSON.stringify(v), JSON.stringify(r));
  eq(tag + ' json parse', JSON.parse(JSON.stringify(v)) === r, true);
  eq(tag + ' uri', T(() => encodeURIComponent(v)), T(() => encodeURIComponent(r)));
  eq(tag + ' uri2', T(() => encodeURI(v)), T(() => encodeURI(r)));
  eq(tag + ' decode', T(() => decodeURIComponent(escape(v))), T(() => decodeURIComponent(escape(r))));
  eq(tag + ' normalize', v.normalize('NFD'), r.normalize('NFD'));
  eq(tag + ' normalize c', v.normalize('NFC'), r.normalize('NFC'));
  eq(tag + ' repeat', v.slice(0, 5).repeat(2), r.slice(0, 5).repeat(2));
  eq(tag + ' pad', v.slice(0, 3).padStart(40, v.slice(-2)), r.slice(0, 3).padStart(40, r.slice(-2)));
  eq(tag + ' concat', v + 'x', r + 'x');
  eq(tag + ' concat l', 'x' + v, 'x' + r);
  eq(tag + ' concat vr', v + r, r + v);
  eq(tag + ' template', `<${v}>`, '<' + r + '>');
  eq(tag + ' join', [v, v].join('-'), [r, r].join('-'));
  eq(tag + ' number', Number(v.slice(0, 3)) + '', Number(r.slice(0, 3)) + '');
  eq(tag + ' iter', [...v.slice(0, 50)].length, [...r.slice(0, 50)].length);
  var cu = 0; for (var ch of v) { cu += ch.length; } eq(tag + ' for-of', cu, n);
  eq(tag + ' codes', codes(v).join() === codes(r).join(), true);
  eq(tag + ' array from', Array.from(v.slice(0, 30)).join('|'), Array.from(r.slice(0, 30)).join('|'));
  eq(tag + ' sw', switchOn(v), switchOn(r));
  eq(tag + ' wellformed', T(() => v.isWellFormed()), T(() => r.isWellFormed()));
}
function switchOn(x) { switch (x) { case 'abc': return 1; default: return x.length; } }
"#;

/// A source text of `n` units from `alphabet`.
const MAKE: &str = r#"
function make(n, alphabet) { var a = []; for (var i = 0; i < n; i++) a.push(alphabet.charCodeAt(rnd(alphabet.length))); return a; }
"#;

const ONE: &str = "abcdefghij klmnopqrstuvwxyz   0123456789\n\u{e9}\u{e8}\u{ff}eeaaoo  ";
const TWO: &str = "abcdefghij klmnopqrstuvwxyz   0123456789\n\u{e9}\u{20ac}\u{4e2d}aeiou  ";
const SURR: &str = "abcdef ghijkl \\ud83d\\ude00 \\ude00 \\ud83d xyz0123 ";

fn program(seed: u32, body: &str) -> String {
    format!("{}{}{}", LIB.replace("SEED", &seed.to_string()).replace("MIRIFLAG", &cfg!(miri).to_string()), MAKE, body)
}

fn run_checked(src: &str, gc: bool) -> String {
    let mut vm = load(src).unwrap_or_else(|e| panic!("{e}"));
    if gc {
        let k = if cfg!(miri) { 8 << 10 } else { 1 << 10 };
        vm.realm.heap.set_trigger(Trigger { min: k, slack: k });
    }
    if let Err(e) = vm.run_main(0) {
        panic!("uncaught {e:?}");
    }
    if gc && !cfg!(miri) {
        assert!(vm.realm.collections > 0, "no collection ran");
    }
    vm.global_text("r")
}

/// Both a plain run and a run with a collection at each step; `want_checks` is the least number of comparisons that must run.
fn both(src: &str, want_checks: usize) {
    for gc in [false, true] {
        let r = run_checked(src, gc);
        let (bad, checks) = r.split_once('#').expect("a report");
        assert_eq!(bad, "", "differences (gc {gc})");
        let want_checks = if cfg!(miri) { want_checks / 40 } else { want_checks };
        assert!(checks.parse::<usize>().unwrap() >= want_checks, "only {checks} checks ran");
    }
}

const FRONT: usize = if cfg!(miri) { 2600 } else { 9000 };
const KEYS_LEN: usize = if cfg!(miri) { 2600 } else { 8000 };
const KEYS: usize = if cfg!(miri) { 6 } else { 40 };
const KEPT_LEN: usize = if cfg!(miri) { 3000 } else { 20000 };
const KEPT: usize = if cfg!(miri) { 4 } else { 30 };

const REPORT: &str = "var r = bad.slice(0, 5).join(' ; ') + '#' + checks;";

/// Random cuts of random cuts: a view of a view, a short copy, and each of the three methods, with the alphabet of the text.
fn chain(alphabet: &str, len: usize, rounds: usize) -> String {
    let body = format!(
        r#"
var alphabet = {alphabet:?};
var base = make({len}, alphabet), cur = fromCodes(base), curCodes = base;
for (var step = 0; step < {rounds}; step++) {{
  var n = curCodes.length, a, b, kind = rnd(4), next;
  if (kind == 0) {{ a = rnd(Math.min(n, 40)); b = n; next = cur.substring(a); curCodes = curCodes.slice(a, b); }}
  else if (kind == 1) {{ a = rnd(n + 1); b = a + rnd(n - a + 1); next = cur.slice(a, b); curCodes = curCodes.slice(a, b); }}
  else if (kind == 2) {{ a = rnd(n + 1); var c = rnd(n - a + 1); next = cur.substr(a, c); curCodes = curCodes.slice(a, a + c); }}
  else {{ a = rnd(n); b = rnd(n); next = cur.substring(b, a); curCodes = curCodes.slice(Math.min(a, b), Math.max(a, b)); }}
  cur = next;
  if (curCodes.length < 30) {{ cur = fromCodes(base); curCodes = base; continue; }}
  if (step % 3 == 0 || curCodes.length > 1000) chk('step' + step + ' k' + kind, cur, fromCodes(curCodes));
}}
{REPORT}
"#
    );
    program(7 + len as u32, &body)
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn one_byte_random_cuts_equal_the_reference() {
    let (len, rounds, want) = if cfg!(miri) { (2200, 5, 15) } else { (6000, 60, 1000) };
    both(&chain(ONE, len, rounds), want);
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn one_byte_front_eating_equals_the_reference() {
    let body = format!(
        r#"
var base = make({FRONT}, {ONE:?}), cur = fromCodes(base), off = 0;
while (cur.length > 40) {{
  var cut = 1 + rnd(300);
  cur = cur.substring(cut); off += cut;
  if (off % 7 < 3 || cur.length < 3000) chk('off' + off, cur, fromCodes(base.slice(off)));
}}
{REPORT}
"#
    );
    both(&program(11, &body), 500);
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn two_byte_random_cuts_equal_the_reference() {
    let (len, rounds, want) = if cfg!(miri) { (2200, 5, 15) } else { (5000, 60, 1000) };
    both(&chain(TWO, len, rounds), want);
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn a_one_byte_tail_of_a_two_byte_text_is_narrow() {
    // The head has two-byte units and the tail has none: the tail is one-byte, so it equals a string made from its units, and
    // it hashes the same as a key.
    let body = format!(
        r#"
var head = fromCodes(make(1200, {TWO:?}) .concat([0x20ac])), tail = fromCodes(make(5000, {ONE:?}));
var s = head + tail;
var t = s.substring(head.length), t2 = s.slice(head.length + 10);
chk('tail', t, tail);
chk('tail2', t2, tail.slice(10));
var wide = s.substring(10);
chk('wide', wide, s.slice(10));
{REPORT}
"#
    );
    both(&program(5, &body), 100);
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn surrogates_cut_apart_stay_the_same() {
    let alphabet = SURR;
    let body = format!(
        r#"
var alphabet = '{alphabet}';
var base = make(4000, alphabet), cur = fromCodes(base), curCodes = base;
for (var step = 0; step < 40; step++) {{
  var a = rnd(30), n = curCodes.length;
  cur = cur.slice(a); curCodes = curCodes.slice(a);
  if (curCodes.length < 100) break;
  chk('s' + step, cur, fromCodes(curCodes));
}}
{REPORT}
"#
    );
    both(&program(3, &body), 200);
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn views_as_keys_values_and_arguments_stay_equal() {
    let body = format!(
        r#"
var base = make({KEYS_LEN}, {ONE:?}), s = fromCodes(base), views = [], refs = [];
for (var i = 0; i < {KEYS}; i++) {{ views.push(s.substring(i * 3)); refs.push(fromCodes(base.slice(i * 3))); }}
var mp = new Map(), st = new Set(), ob = Object.create(null);
for (var i = 0; i < {KEYS}; i++) {{ mp.set(views[i], i); st.add(views[i]); ob[views[i]] = i; }}
for (var i = 0; i < {KEYS}; i++) {{
  eq('map' + i, mp.get(refs[i]), i); eq('set' + i, st.has(refs[i]), true); eq('ob' + i, ob[refs[i]], i);
  eq('same' + i, views[i] === refs[i], true);
}}
// a view held by an array, an object, a closure and a bound function survives collections
var held = {{ v: views[5], a: [views[6], views[7]] }}, f = (function (x) {{ return function () {{ return x; }}; }})(views[8]);
var junk = []; for (var i = 0; i < 3000; i++) junk.push({{ i: i, s: 'k' + i }});
eq('held', held.v === refs[5] && held.a[0] === refs[6] && held.a[1] === refs[7] && f() === refs[8], true);
eq('sort', views.slice().sort().join('|') === refs.slice().sort().join('|'), true);
eq('array eq', JSON.stringify(views) === JSON.stringify(refs), true);
eq('indexOf', views.indexOf(refs[9]), 9);
eq('includes', views.includes(refs[39]), true);
eq('apply', String.prototype.toUpperCase.call(views[3]) === refs[3].toUpperCase(), true);
eq('fromCharCode', String.fromCharCode(views[2].charCodeAt(0)), refs[2][0]);
eq('Symbol desc', Symbol(views[1]).description === refs[1], true);
eq('Symbol.for', Symbol.for(views[1]) === Symbol.for(refs[1]), true);
eq('RegExp src', new RegExp(views[4].slice(0, 5).replace(/[^a-z]/g, 'q')).source, new RegExp(refs[4].slice(0, 5).replace(/[^a-z]/g, 'q')).source);
eq('Function body', new Function('return ' + JSON.stringify(views[0].slice(0, 20)))() === refs[0].slice(0, 20), true);
eq('eval', eval(JSON.stringify(views[0])) === refs[0], true);
eq('error', new Error(views[0]).message === refs[0], true);
eq('Intl', views[0].localeCompare(refs[1]) === refs[0].localeCompare(refs[1]), true);
{REPORT}
"#
    );
    both(&program(9, &body), 150);
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn lengths_near_the_cut_off_and_the_half_rule() {
    // Lengths around 1,024 units and around half of the parent, so that both sides of each rule are cut.
    let body = format!(
        r#"
var base = make(4096, {ONE:?}), s = fromCodes(base);
for (var len of [1, 2, 1000, 1023, 1024, 1025, 2047, 2048, 2049, 3000, 4095, 4096]) {{
  for (var from of [0, 1, 2, 7, 1024, 2048]) {{
    if (from + len > 4096) continue;
    var v = s.substring(from, from + len);
    chk('l' + len + 'f' + from, v, fromCodes(base.slice(from, from + len)));
    var w = v.substring(len >> 1);
    chk('w' + len + 'f' + from, w, fromCodes(base.slice(from + (len >> 1), from + len)));
  }}
}}
{REPORT}
"#
    );
    both(&program(13, &body), 300);
}

#[test]
#[cfg_attr(miri, ignore = "the JS interpreter under Miri takes minutes for this program")]
fn a_collection_with_views_then_the_parent_dropped() {
    let body = format!(
        r#"
var base = make({KEPT_LEN}, {ONE:?}), kept = [], expect = [];
(function () {{
  var s = fromCodes(base);
  for (var i = 0; i < {KEPT}; i++) {{ var a = rnd({KEPT_LEN} / 6 | 0); kept.push(s.substring(a)); expect.push(a); }}
}})();
var junk = []; for (var i = 0; i < 5000; i++) junk.push([i, 'x' + i]);
junk = null;
for (var i = 0; i < {KEPT}; i++) chk('kept' + i, kept[i], fromCodes(base.slice(expect[i])));
{REPORT}
"#
    );
    both(&program(17, &body), 300);
}

/// A small program: views of 1,100 units made by `substring`, `slice` and `substr`, a view of a view, a rope of views,
/// and the keys of a `Map`, each compared with the reference. The checks that need long loops are off (`MIRI` in `chk`).
#[test]
fn small_cuts_equal_the_reference() {
    let body = format!(
        r#"
var base = make(1500, {ONE:?}), s = fromCodes(base);
var v = s.substring(100), w = v.slice(5), x = s.substr(0, 1200), y = x.substring(1);
chk('v', v, fromCodes(base.slice(100)));
chk('w', w, fromCodes(base.slice(105)));
chk('x', x, fromCodes(base.slice(0, 1200)));
chk('y', y, fromCodes(base.slice(1, 1200)));
var r = v + y, rr = fromCodes(base.slice(100)) + fromCodes(base.slice(1, 1200));
eq('rope', r === rr, true);
eq('rope hash', ({{ [r]: 1 }})[rr], 1);
var u = fromCodes(make(1200, {TWO:?})), t = (u + 'z').substring(1);
chk('wide', t, fromCodes(codes(u).slice(1)) + 'z');
{REPORT}
"#
    );
    let r = run_checked(&program(21, &body), false);
    let (bad, checks) = r.split_once('#').expect("a report");
    assert_eq!(bad, "");
    assert!(checks.parse::<usize>().unwrap() > 60);
}
