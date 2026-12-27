//! `appendData` and the other data methods: the results do not change when the text of a node grows in place, and the text buffer of the
//! document grows linearly. A JS model (strings) is the reference for the text. Fixed cases hold the live ranges, the selection and the
//! mutation records.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn page(html: &str) -> Browser {
    Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser")
}

fn run(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

fn js(src: &str) -> String {
    run(&mut page("<!doctype html><html><body></body></html>"), src)
}

const MODEL: &str = "
var seed = SEED;
function rnd(n) { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >> 8) % n; }
var alphabets = [['a', 'b', ' ', 'xyz', '1'], ['\\u00e9', '\\u00fc', 'a'], ['\\u4e2d', '\\u20ac', 'b'], ['\\ud83d\\ude00', '\\ud835\\udcb3', 'c']];
function chunk() {
  var al = alphabets[rnd(4)], k = 1 + rnd(4), s = '';
  while (k--) s += al[rnd(al.length)];
  return s;
}
function cuts(s) {
  var o = [0], i = 0;
  while (i < s.length) { var c = s.charCodeAt(i); i += (c >= 0xd800 && c < 0xdc00 && i + 1 < s.length) ? 2 : 1; o.push(i); }
  return o;
}
function pick(a) { return a[rnd(a.length)]; }
var p = document.createElement('p');
document.body.appendChild(p);
var items = [];
for (var i = 0; i < 3; i++) {
  var t = (KIND === 'comment' ? document.createComment('') : document.createTextNode(''));
  var s0 = chunk();
  t.data = s0;
  p.appendChild(t);
  if (KIND !== 'comment') p.appendChild(document.createElement('i'));
  items.push({ n: t, m: s0, sep: true });
}
function check(step) {
  for (var i = 0; i < items.length; i++) {
    var it = items[i];
    if (it.n.data !== it.m) return 'step ' + step + ' item ' + i + ': ' + JSON.stringify(it.n.data) + ' != ' + JSON.stringify(it.m);
    if (it.n.length !== it.m.length) return 'step ' + step + ' length ' + it.n.length + ' != ' + it.m.length;
  }
  return '';
}
function normalizeModel() {
  var out = [], cur = null;
  for (var i = 0; i < items.length; i++) {
    var it = items[i];
    if (it.m === '') { if (cur) cur.sep = cur.sep || it.sep; continue; }
    if (cur && !cur.sep) { cur.m += it.m; cur.sep = it.sep; continue; }
    out.push(it); cur = it;
  }
  items = out;
}
var log = [];
for (var step = 0; step < STEPS; step++) {
  var idx = rnd(items.length), it = items[idx], n = it.n, op = rnd(KIND === 'comment' ? 8 : 10), d = chunk();
  if (op < 3) { n.appendData(d); it.m += d; }
  else if (op === 3) { var o = pick(cuts(it.m)); n.insertData(o, d); it.m = it.m.slice(0, o) + d + it.m.slice(o); }
  else if (op === 4) { var c = cuts(it.m), a = pick(c), b = pick(c); if (a > b) { var x = a; a = b; b = x; } n.deleteData(a, b - a); it.m = it.m.slice(0, a) + it.m.slice(b); }
  else if (op === 5) { var c = cuts(it.m), a = pick(c), b = pick(c); if (a > b) { var x = a; a = b; b = x; } n.replaceData(a, b - a, d); it.m = it.m.slice(0, a) + d + it.m.slice(b); }
  else if (op === 6) { n.replaceData(it.m.length, 5, d); it.m += d; }
  else if (op === 7) { n.data = d; it.m = d; }
  else if (op === 8 && items.length < 8) { var o = pick(cuts(it.m)), nn = n.splitText(o); items.splice(idx + 1, 0, { n: nn, m: it.m.slice(o), sep: it.sep }); it.m = it.m.slice(0, o); it.sep = false; }
  else if (op === 9) { p.normalize(); normalizeModel(); }
  var bad = check(step);
  if (bad) return bad;
}
";

fn model(seed: u32, steps: u32, kind: &str) -> String {
    format!("(function () {{ var SEED = {seed}, STEPS = {steps}, KIND = '{kind}';{MODEL} return 'ok ' + items.length; }})()")
}

#[test]
fn random_edits_of_several_nodes_match_the_string_model() {
    for seed in [1, 2, 3, 7, 42, 99, 12345, 777] {
        let r = js(&model(seed, 400, "text"));
        assert!(r.starts_with("ok "), "seed {seed}: {r}");
    }
}

#[test]
fn random_edits_of_comments_match_the_string_model() {
    for seed in [5, 6, 8] {
        let r = js(&model(seed, 300, "comment"));
        assert!(r.starts_with("ok "), "seed {seed}: {r}");
    }
}

#[test]
fn the_page_after_random_edits_serializes_the_model() {
    let src = "(function () { var SEED = 31, STEPS = 300, KIND = 'text';".to_string()
        + MODEL
        + " var want = ''; for (var i = 0; i < items.length; i++) { want += items[i].m; if (items[i].sep) want += '<i></i>'; }
          var got = p.cloneNode(true).innerHTML, tc = p.textContent, wt = ''; for (var i = 0; i < items.length; i++) wt += items[i].m;
          return (got === want ? 'ok' : 'html ' + got + ' != ' + want) + (tc === wt ? '' : ' textContent') + (p.innerHTML === want ? '' : ' live'); })()";
    assert_eq!(js(&src), "ok");
}

#[test]
fn an_edit_of_a_clone_leaves_the_original() {
    let r = js("(function () {
        var p = document.createElement('p'); document.body.appendChild(p);
        var a = document.createTextNode('x'.repeat(200)); p.appendChild(a);
        for (var i = 0; i < 30; i++) a.appendData('ab');
        var c = a.cloneNode(); p.appendChild(document.createElement('b')); p.appendChild(c);
        a.appendData('Q'); c.appendData('Z'); c.appendData('Z'); a.appendData('Q');
        var d = p.cloneNode(true); d.firstChild.appendData('!');
        return [a.data.length, a.data.slice(-4), c.data.length, c.data.slice(-4), d.firstChild.data.slice(-3), a.data.slice(-3)].join();
    })()");
    assert_eq!(r, "262,abQQ,262,abZZ,QQ!,bQQ");
}

#[test]
fn a_node_that_is_set_and_grown_again_reads_right() {
    let r = js("(function () {
        var t = document.createTextNode('y'.repeat(300)); document.body.appendChild(t);
        var u = document.createTextNode('u'.repeat(300)); document.body.appendChild(u);
        var out = [];
        for (var i = 0; i < 5; i++) { t.appendData('1'); u.appendData('2'); }
        t.data = 'short'; t.appendData('a'); u.appendData('b'); t.appendData('c');
        out.push(t.data, u.data.slice(-7), t.length, u.length);
        t.nodeValue = ''; t.appendData('é'); t.appendData('😀'); t.appendData('x');
        out.push(t.data, t.length);
        t.deleteData(0, 1); t.appendData('1'); out.push(t.data, t.length);
        return out.join('|');
    })()");
    assert_eq!(r, format!("shortac|u22222b|7|306|{}|{}|{}|{}", "é😀x", 4, "😀x1", 4));
}

#[test]
fn a_pair_split_over_two_appends_is_refused_and_a_whole_pair_is_kept() {
    // The document is UTF-8: a lone surrogate throws when it enters, so a pair cannot be split over two appends. Same as before the change.
    let r = js("(function () {
        var t = document.createTextNode('a'); document.body.appendChild(t);
        var out = [];
        try { t.appendData('\\ud83d') } catch (e) { out.push(e.name) }
        try { t.appendData('\\ude00') } catch (e) { out.push(e.name) }
        t.appendData('b');
        out.push(t.length, t.data);
        var u = document.createTextNode('a'); u.appendData('\\ud83d\\ude00'); u.appendData('c');
        out.push(u.length, u.data === 'a\\ud83d\\ude00c');
        return out.join('|');
    })()");
    assert_eq!(r, "NotSupportedError|NotSupportedError|2|ab|4|true");
}

#[test]
fn an_edit_in_the_middle_of_a_pair_is_pinned() {
    let r = js("(function () {
        var t = document.createTextNode('a\\ud83d\\ude00b'); t.insertData(2, 'X');
        var u = document.createTextNode('a\\ud83d\\ude00b'); u.deleteData(2, 1);
        return [Array.from(t.data).map(function (c) { return c.codePointAt(0).toString(16); }).join('.'), u.length, t.length].join('|');
    })()");
    assert_eq!(r, "61.fffd.58.fffd.62|3|5");
}

#[test]
fn an_offset_past_the_end_throws_and_changes_nothing() {
    let r = js("(function () {
        var t = document.createTextNode('abc'); t.appendData('d');
        var out = [];
        try { t.insertData(5, 'x') } catch (e) { out.push(e.name) }
        try { t.replaceData(9, 0, 'x') } catch (e) { out.push(e.name) }
        try { t.appendData() } catch (e) { out.push(e.name) }
        t.replaceData(4, 100, 'e'); t.insertData(5, 'f'); t.appendData(null); t.appendData(12);
        out.push(t.data); return out.join('|');
    })()");
    assert_eq!(r, "IndexSizeError|IndexSizeError|TypeError|abcdefnull12");
}

#[test]
fn live_ranges_follow_the_edits() {
    let r = js("(function () {
        var t = document.createTextNode('0123456789'); document.body.appendChild(t);
        var a = document.createRange(), b = document.createRange(), c = document.createRange();
        a.setStart(t, 3); a.setEnd(t, 8); b.setStart(t, 10); b.collapse(true); c.setStart(t, 0); c.setEnd(t, 10);
        var out = [];
        function s() { out.push([a.startOffset, a.endOffset, b.startOffset, c.startOffset, c.endOffset].join(',')); }
        t.appendData('abc'); s();
        t.insertData(5, 'XY'); s();
        t.deleteData(0, 1); s();
        t.replaceData(2, 3, 'Q'); s();
        t.insertData(t.length, '!!'); s();
        t.appendData('z'); s();
        return out.join('|');
    })()");
    assert_eq!(r, "3,8,10,0,10|3,10,12,0,12|2,9,11,0,11|2,7,9,0,9|2,7,9,0,9|2,7,9,0,9");
}

#[test]
fn the_selection_follows_an_append_and_an_edit() {
    let r = js("(function () {
        var p = document.createElement('p'); document.body.appendChild(p);
        var t = document.createTextNode('hello world'); p.appendChild(t);
        var s = getSelection(); s.setBaseAndExtent(t, 2, t, 11);
        var out = [];
        t.appendData(' again'); out.push([s.anchorOffset, s.focusOffset, s.toString()].join(','));
        t.insertData(0, '>>'); out.push([s.anchorOffset, s.focusOffset, s.toString()].join(','));
        t.deleteData(0, 4); out.push([s.anchorOffset, s.focusOffset, s.toString()].join(','));
        return out.join('|');
    })()");
    assert_eq!(r, "2,11,llo world|4,13,llo world|0,9,llo world");
}

#[test]
fn mutation_records_carry_the_old_value_only_when_asked() {
    let r = js("(function () {
        var p = document.createElement('p'); document.body.appendChild(p);
        var t = document.createTextNode('a'.repeat(100)); p.appendChild(t);
        var w = new MutationObserver(function () {}), n = new MutationObserver(function () {});
        w.observe(p, { subtree: true, characterData: true, characterDataOldValue: true });
        n.observe(p, { subtree: true, characterData: true });
        t.appendData('b'); t.appendData(''); t.insertData(0, 'c'); t.data = 'd'; t.appendData('e');
        var rw = w.takeRecords(), rn = n.takeRecords();
        return [rw.length, rn.length, rw.map(function (r) { return r.type + ':' + (r.oldValue === null ? 'null' : r.oldValue.length) + ':' + (r.target === t) }).join(' '),
          rn.map(function (r) { return String(r.oldValue) }).join(' ')].join('|');
    })()");
    assert_eq!(r, "5|5|characterData:100:true characterData:101:true characterData:101:true characterData:102:true characterData:1:true|null null null null null");
}

#[test]
fn the_new_text_is_laid_out_and_painted() {
    let r = js("(function () {
        var e = document.createElement('span'); e.style.font = '16px monospace'; document.body.appendChild(e);
        var t = document.createTextNode('abc'); e.appendChild(t);
        var f = document.createElement('span'); f.style.font = '16px monospace'; document.body.appendChild(f);
        var out = [], w0 = e.getBoundingClientRect().width;
        for (var i = 0; i < 25; i++) { t.appendData('xy'); if (i % 5 === 4) { f.textContent = t.data; out.push(e.getBoundingClientRect().width === f.getBoundingClientRect().width); } }
        out.push(e.getBoundingClientRect().width > w0, e.textContent.length, e.innerHTML.length);
        return out.join();
    })()");
    assert_eq!(r, "true,true,true,true,true,true,53,53");
}

#[test]
fn the_buffer_of_the_document_grows_linearly() {
    let mut b = page("<!doctype html><html><body><p id=p></p></body></html>");
    let r = run(&mut b, "(function () { var t = document.createTextNode('seed'); document.getElementById('p').appendChild(t);
        for (var i = 0; i < 3000; i++) t.appendData('0123456789'); return t.length; })()");
    assert_eq!(r, "30004");
    let doc = b.document();
    let bytes = doc.borrow().text_bytes();
    assert!(bytes < 4 * 30004 + 4096, "one node: {bytes} bytes in the buffer for 30004 live");
}

#[test]
fn the_buffer_grows_linearly_when_nodes_take_turns() {
    let mut b = page("<!doctype html><html><body><p id=p></p></body></html>");
    let r = run(&mut b, "(function () { var p = document.getElementById('p'), ts = [];
        for (var k = 0; k < 4; k++) { var t = document.createTextNode('s'); p.appendChild(t); p.appendChild(document.createElement('i')); ts.push(t); }
        for (var i = 0; i < 3000; i++) ts[i % 4].appendData('0123456789'); return ts.map(function (t) { return t.length }).join(); })()");
    assert_eq!(r, "7501,7501,7501,7501");
    let doc = b.document();
    let bytes = doc.borrow().text_bytes();
    assert!(bytes < 8 * 30004 + 4096, "four nodes: {bytes} bytes in the buffer for 30004 live");
}
