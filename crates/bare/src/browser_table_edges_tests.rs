//! `insertRow`, `deleteRow`, `insertCell` and `deleteCell` at the first and the last place: they must give what the list of rows gives
//! (`table.rows`, which this change does not touch), also for sections out of order, direct `tr` children, nested tables and junk nodes.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn js(src: &str) -> String {
    let mut b = Browser::new(tree::parse("<!doctype html><html><body></body></html>"), BrowserLimits::default(), EvalLimits::default(), HeapLimits::default()).expect("browser");
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

/// A random table (sections in any order, direct rows, junk, a nested table) and random edits. Each edit is checked against `table.rows`
/// as it was before. The answer is `ok` and a digest of all the markup, which the old code gave too.
const RANDOM: &str = "
var seed = SEED;
function rnd(n) { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >> 8) % n; }
function el(n) { return document.createElement(n); }
function junk(p) { var k = rnd(4); if (k === 0) p.appendChild(document.createTextNode(' ')); if (k === 1) p.appendChild(document.createComment('c')); }
function row(p) {
  var tr = el('tr'); p.appendChild(tr);
  for (var c = rnd(3); c > 0; c--) { var td = el(rnd(2) ? 'td' : 'th'); tr.appendChild(td); junk(tr);
    if (rnd(6) === 0) { var inner = el('table'); td.appendChild(inner); inner.insertRow(); inner.insertRow(0); } }
  junk(p);
  return tr;
}
function build() {
  var t = el('table'); document.body.appendChild(t);
  var kinds = ['thead', 'tbody', 'tfoot', 'tr', 'caption', 'colgroup'];
  for (var k = rnd(7); k > 0; k--) {
    var kind = kinds[rnd(6)];
    if (kind === 'tr') { row(t); continue; }
    var s = el(kind); t.appendChild(s); junk(t);
    if (kind === 'thead' || kind === 'tbody' || kind === 'tfoot') for (var r = rnd(4); r > 0; r--) row(s);
  }
  return t;
}
function names(rs) { return Array.from(rs); }
function same(a, b) { if (a.length !== b.length) return false; for (var i = 0; i < a.length; i++) if (a[i] !== b[i]) return false; return true; }
function hash(s) { var h = 5381; for (var i = 0; i < s.length; i++) h = (Math.imul(h, 33) + s.charCodeAt(i)) | 0; return h; }
var digest = '', tables = [];
for (var q = 0; q < 12; q++) tables.push(build());
for (var step = 0; step < STEPS; step++) {
  var t = tables[rnd(tables.length)], before = names(t.rows), len = before.length, op = rnd(6), why = '';
  var pickI = [-1, 0, 0, len, len - 1, 1, rnd(len + 1)][rnd(7)];
  if (op < 3) {
    var tbodies = Array.from(t.children).filter(function (c) { return c.tagName === 'TBODY'; });
    var bad = pickI < -1 || pickI > len;
    try { var r = t.insertRow(pickI); } catch (e) { if (!bad) return 'error for ' + pickI + ': ' + e.message; digest += e.name + ':' + e.message + ';'; continue; }
    if (bad) return 'no error for ' + pickI;
    var after = names(t.rows), at = pickI === -1 ? len : pickI;
    if (after.length !== len + 1 || after[at] !== r) why = 'position';
    else if (!same(after.slice(0, at).concat(after.slice(at + 1)), before)) why = 'others';
    else if (len === 0) { var want = tbodies.length ? tbodies[tbodies.length - 1] : t.lastChild; if (r.parentNode !== want || want.tagName !== 'TBODY') why = 'empty parent'; }
    else if (at === len) { if (r.parentNode !== before[len - 1].parentNode || r.nextSibling !== null) why = 'last parent'; }
    else if (r.parentNode !== before[at].parentNode || r.nextSibling !== before[at]) why = 'before parent';
    if (why) return 'step ' + step + ' insertRow(' + pickI + '): ' + why;
  } else if (op === 3) {
    var i2 = [-1, 0, len - 1, len, rnd(len + 1), -2][rnd(6)];
    try { t.deleteRow(i2); } catch (e) { digest += e.name + ':' + e.message + ';'; continue; }
    var after = names(t.rows), gone = i2 === -1 ? len - 1 : i2;
    if (len === 0 && i2 === -1) { if (after.length) return 'deleteRow on empty'; continue; }
    if (after.length !== len - 1 || !same(after, before.slice(0, gone).concat(before.slice(gone + 1))) || before[gone].parentNode) return 'step ' + step + ' deleteRow(' + i2 + ')';
  } else {
    var sec = Array.from(t.children).filter(function (c) { return c.tagName === 'THEAD' || c.tagName === 'TBODY' || c.tagName === 'TFOOT'; });
    if (!sec.length) continue;
    var s = sec[rnd(sec.length)], sb = Array.from(s.rows), sl = sb.length, si = [-1, 0, sl, sl - 1, rnd(sl + 1), sl + 1][rnd(6)];
    if (op === 4) {
      try { var r = s.insertRow(si); } catch (e) { digest += e.name + ':' + e.message + ';'; continue; }
      var sa = Array.from(s.rows), at = si === -1 ? sl : si;
      if (sa.length !== sl + 1 || sa[at] !== r || !same(sa.slice(0, at).concat(sa.slice(at + 1)), sb)) return 'step ' + step + ' section insertRow(' + si + ')';
    } else {
      var trs = Array.from(t.getElementsByTagName('tr')).filter(function (x) { return x.parentNode.parentNode === t || x.parentNode === t; });
      if (!trs.length) continue;
      var tr = trs[rnd(trs.length)], cb = Array.from(tr.cells), cl = cb.length, ci = [-1, 0, cl, cl - 1, rnd(cl + 1), -3][rnd(6)];
      try { if (rnd(2)) { var c = tr.insertCell(ci); var ca = Array.from(tr.cells), cat = ci === -1 ? cl : ci;
          if (ca.length !== cl + 1 || ca[cat] !== c || !same(ca.slice(0, cat).concat(ca.slice(cat + 1)), cb)) return 'step ' + step + ' insertCell(' + ci + ')'; }
        else { tr.deleteCell(ci); var ca = Array.from(tr.cells), cg = ci === -1 ? cl - 1 : ci;
          if (cl && !same(ca, cb.slice(0, cg).concat(cb.slice(cg + 1)))) return 'step ' + step + ' deleteCell(' + ci + ')'; }
      } catch (e) { digest += e.name + ':' + e.message + ';'; }
    }
  }
}
for (var q = 0; q < tables.length; q++) digest += tables[q].outerHTML;
";

fn random(seed: u32, steps: u32) -> String {
    format!("(function () {{ var SEED = {seed}, STEPS = {steps};{RANDOM} return 'ok ' + hash(digest) + ' ' + digest.length; }})()")
}

#[test]
fn random_tables_and_edits_match_the_list_of_rows() {
    let want = [
        (1, "ok -717292257 9702"),
        (2, "ok -1261817486 8985"),
        (3, "ok 410517895 7903"),
        (17, "ok 2073826515 6871"),
        (99, "ok 1593455875 9437"),
        (2024, "ok -1145010225 8063"),
    ];
    for (seed, digest) in want {
        assert_eq!(js(&random(seed, 300)), digest, "seed {seed}");
    }
}

#[test]
fn an_empty_table_gets_one_tbody() {
    let r = js("(function () {
        var t = document.createElement('table'); document.body.appendChild(t);
        t.insertRow(-1); t.insertRow(-1); t.insertRow(0);
        var u = document.createElement('table'); u.appendChild(document.createElement('tbody')); u.appendChild(document.createElement('tbody'));
        u.insertRow(0); u.insertRow(-1);
        var v = document.createElement('table'); v.appendChild(document.createElement('tfoot')); v.insertRow(-1);
        return [t.outerHTML, u.outerHTML, v.outerHTML].join('|');
    })()");
    assert_eq!(r, "<table><tbody><tr></tr><tr></tr><tr></tr></tbody></table>|<table><tbody></tbody><tbody><tr></tr><tr></tr></tbody></table>|<table><tfoot></tfoot><tbody><tr></tr></tbody></table>");
}

#[test]
fn rows_are_in_the_order_of_head_body_foot_whatever_the_source_order() {
    let r = js("(function () {
        var t = document.createElement('table'); document.body.appendChild(t);
        t.innerHTML = '<tfoot><tr id=f></tr></tfoot><tbody><tr id=b></tr></tbody><thead><tr id=h></tr></thead><tr id=d></tr>';
        var out = [];
        t.insertRow(-1).id = 'last'; t.insertRow(0).id = 'first'; t.insertRow(1).id = 'second';
        out.push(Array.from(t.rows).map(function (r) { return r.id + '@' + r.parentNode.tagName }).join());
        t.deleteRow(-1); t.deleteRow(0); out.push(Array.from(t.rows).map(function (r) { return r.id }).join());
        return out.join('|');
    })()");
    assert_eq!(r, "first@THEAD,second@THEAD,h@THEAD,b@TBODY,d@TBODY,f@TFOOT,last@TFOOT|second,h,b,d,f");
}

#[test]
fn a_nested_table_does_not_count() {
    let r = js("(function () {
        var t = document.createElement('table'); document.body.appendChild(t);
        t.innerHTML = '<tbody><tr><td><table><tbody><tr id=in1></tr><tr id=in2></tr></tbody></table></td></tr></tbody>';
        var r = t.insertRow(-1), r0 = t.insertRow(0);
        return [t.rows.length, t.querySelectorAll('table')[0].rows.length, r.parentNode === t.tBodies[0], r0 === t.rows[0]].join();
    })()");
    assert_eq!(r, "3,2,true,true");
}

#[test]
fn the_errors_are_the_same() {
    let r = js("(function () {
        var t = document.createElement('table'); document.body.appendChild(t); t.insertRow(); t.insertRow();
        var out = [];
        [function () { t.insertRow(3) }, function () { t.insertRow(-2) }, function () { t.deleteRow(2) }, function () { t.deleteRow(-2) },
         function () { t.tBodies[0].insertRow(3) }, function () { t.rows[0].insertCell(1) }, function () { t.rows[0].deleteCell(0) }].forEach(function (f) {
          try { f(); out.push('none') } catch (e) { out.push(e.name + ':' + e.message) } });
        return out.join('|');
    })()");
    assert_eq!(r, "IndexSizeError:Failed to execute 'insertRow' on 'HTMLTableElement': The index provided (3) is outside the range [-1, 2].|IndexSizeError:Failed to execute 'insertRow' on 'HTMLTableElement': The index provided (-2) is outside the range [-1, 2].|IndexSizeError:Failed to execute 'deleteRow' on 'HTMLTableElement': The index provided (2) is outside the range [-1, 2).|IndexSizeError:Failed to execute 'deleteRow' on 'HTMLTableElement': The index provided (-2) is outside the range [-1, 2).|IndexSizeError:Failed to execute 'insertRow' on 'HTMLTableSectionElement': The index provided (3) is outside the range [-1, 2].|IndexSizeError:Failed to execute 'insertCell' on 'HTMLTableRowElement': The index provided (1) is outside the range [-1, 0].|IndexSizeError:Failed to execute 'deleteCell' on 'HTMLTableRowElement': The index provided (0) is outside the range [-1, 0).");
}

#[test]
fn building_a_big_table_row_by_row_is_not_quadratic() {
    let start = std::time::Instant::now();
    let r = js("(function () { var t = document.createElement('table'); document.body.appendChild(t);
        for (var i = 0; i < 6000; i++) { t.insertRow(-1); t.insertRow(0); } return t.rows.length; })()");
    assert_eq!(r, "12000");
    assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());
}
