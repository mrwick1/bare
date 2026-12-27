//! `Range.toString()` and `Selection.toString()`: the text of the Text nodes that the range holds, cut at its two ends. The reference is
//! written in JS with `comparePoint`, which the change does not touch.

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

/// A tree with text, comments, nested elements and empty elements. `ref(r)` is the text by the standard.
const TREE: &str = "
var seed = SEED;
function rnd(n) { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >> 8) % n; }
var root = document.createElement('div'); document.body.appendChild(root);
var count = 0;
function fill(p, depth) {
  for (var k = 1 + rnd(4); k > 0; k--) {
    var w = rnd(7);
    if (w < 3) p.appendChild(document.createTextNode('t' + (count++) + 'abc'.slice(0, rnd(4))));
    else if (w === 3) p.appendChild(document.createComment('c' + (count++)));
    else if (w === 4 && depth < 4) { var e = document.createElement('b'); p.appendChild(e); fill(e, depth + 1); }
    else if (w === 5 && depth < 4) { var e = document.createElement('i'); p.appendChild(e); fill(e, depth + 1); }
    else p.appendChild(document.createElement('u'));
  }
}
fill(root, 0);
var all = [];
(function walk(n) { all.push(n); for (var c = n.firstChild; c; c = c.nextSibling) walk(c); })(root);
function lenOf(n) { return n.nodeType === 1 ? n.childNodes.length : n.data.length; }
function ref(r) {
  var sc = r.startContainer, ec = r.endContainer, out = '';
  if (sc === ec && sc.nodeType === 3) return sc.data.slice(r.startOffset, r.endOffset);
  for (var i = 0; i < all.length; i++) {
    var n = all[i];
    if (n.nodeType !== 3) continue;
    if (n === sc) out += n.data.slice(r.startOffset);
    else if (n === ec) out += n.data.slice(0, r.endOffset);
    else if (r.comparePoint(n, 0) === 0 && r.comparePoint(n, n.data.length) === 0 && r.commonAncestorContainer.contains(n)) out += n.data;
  }
  return out;
}
";

fn all_pairs(seed: u32) -> String {
    format!(
        "(function () {{ var SEED = {seed};{TREE}
        var pts = [];
        all.forEach(function (n) {{ var l = lenOf(n); for (var o = 0; o <= l; o += (n.nodeType === 1 ? 1 : 2)) pts.push([n, o]); }});
        var r = document.createRange(), sel = getSelection(), bad = '', k = 0;
        for (var i = 0; i < pts.length; i++) for (var j = 0; j < pts.length; j += 1 + (i % 2)) {{
          r.setStart(pts[i][0], pts[i][1]); r.setEnd(pts[j][0], pts[j][1]);
          var want = ref(r), got = r.toString(); k++;
          if (got !== want) {{ bad = 'range ' + all.indexOf(pts[i][0]) + ':' + pts[i][1] + ' to ' + all.indexOf(pts[j][0]) + ':' + pts[j][1] + ' got ' + JSON.stringify(got) + ' want ' + JSON.stringify(want); break; }}
          if (k % 7 === 0) {{ sel.removeAllRanges(); sel.addRange(r); if (sel.toString() !== want) {{ bad = 'selection ' + k; break; }} }}
        }}
        return bad || 'ok ' + k + ' ' + all.length; }})()"
    )
}

#[test]
fn every_pair_of_points_gives_the_text_by_the_standard() {
    for seed in [1, 2, 3, 4, 5, 6] {
        let r = js(&all_pairs(seed));
        assert!(r.starts_with("ok "), "seed {seed}: {r}");
    }
}

#[test]
fn the_ends_are_cut_and_the_middle_is_whole() {
    let r = js("(function () {
        var d = document.createElement('div'); document.body.appendChild(d);
        d.innerHTML = 'one<b>two<!--no-->three</b>four<i><u>five</u></i>six';
        var r = document.createRange(), out = [];
        var t = function (path) { var n = d; path.forEach(function (i) { n = n.childNodes[i]; }); return n; };
        r.setStart(t([0]), 1); r.setEnd(t([4]), 2); out.push(r.toString());
        r.setStart(t([1, 0]), 2); r.setEnd(t([2]), 3); out.push(r.toString());
        r.setStart(d, 1); r.setEnd(d, 3); out.push(r.toString());
        r.setStart(d, 0); r.setEnd(t([3, 0, 0]), 2); out.push(r.toString());
        r.setStart(t([1]), 1); r.setEnd(d, 5); out.push(r.toString());
        r.selectNodeContents(d); out.push(r.toString());
        r.selectNode(t([3])); out.push(r.toString());
        r.setStart(t([1, 1]), 1); r.setEnd(t([1, 1]), 2); out.push(JSON.stringify(r.toString()));
        r.collapse(true); out.push(JSON.stringify(r.toString()));
        r.setStart(d, 2); r.setEnd(d, 2); out.push(JSON.stringify(r.toString()));
        return out.join('|');
    })()");
    assert_eq!(r, "netwothreefourfivesi|othreefou|twothreefour|onetwothreefourfi|threefourfivesix|onetwothreefourfivesix|five|\"\"|\"\"|\"\"");
}

#[test]
fn a_detached_range_and_a_range_in_a_fragment_read_their_text() {
    let r = js("(function () {
        var d = document.createElement('div'); d.innerHTML = 'a<b>bc</b>de';
        var r = document.createRange(); r.setStart(d.firstChild, 1); r.setEnd(d.lastChild, 1);
        var f = document.createDocumentFragment(); f.appendChild(document.createTextNode('xy')); f.appendChild(document.createElement('p')).textContent = 'zw';
        var q = document.createRange(); q.selectNodeContents(f);
        var e = document.createRange(); e.selectNodeContents(document.createElement('div'));
        return [r.toString(), q.toString(), JSON.stringify(e.toString())].join('|');
    })()");
    assert_eq!(r, "bcd|xyzw|\"\"");
}

#[test]
fn a_range_cut_in_a_pair_is_pinned() {
    let r = js("(function () {
        var d = document.createElement('div'); document.body.appendChild(d);
        d.innerHTML = 'a\\ud83d\\ude00b<i>c</i>d';
        var r = document.createRange(); r.setStart(d.firstChild, 2); r.setEnd(d.lastChild, 1);
        return Array.from(r.toString()).map(function (c) { return c.codePointAt(0).toString(16) }).join('.');
    })()");
    assert_eq!(r, "fffd.62.63.64");
}

#[test]
fn a_range_over_many_text_nodes_is_not_quadratic() {
    let start = std::time::Instant::now();
    let r = js("(function () {
        var d = document.createElement('div'); document.body.appendChild(d);
        for (var i = 0; i < 8000; i++) { d.appendChild(document.createTextNode('x')); d.appendChild(document.createElement('br')); }
        var r = document.createRange(); r.setStart(d.firstChild, 0); r.setEnd(d.lastChild, 0);
        var a = r.toString().length; var s = getSelection(); s.removeAllRanges(); s.addRange(r);
        return a + ',' + s.toString().length;
    })()");
    assert_eq!(r, "8000,8000");
    assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());
}
