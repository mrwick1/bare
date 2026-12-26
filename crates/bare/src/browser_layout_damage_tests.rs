//! The layout of a read stays after an edit that moves no box (`Dom::layout_shared`, `Document::layout_revision`). The random test makes edits
//! on pages with many kinds of layout, and after each edit it compares what a read gives from the kept layout with what a new layout gives.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 2_000_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.set_viewport(400.0, 300.0).expect("viewport");
    b.set_document_url("http://localhost/damage.html").expect("url");
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

fn js(p: &mut Page, src: &str) -> String {
    let b = p.browser().unwrap();
    let v = b.run_script(&format!("(function () {{ try {{ return String({src}) }} catch (e) {{ return 'ERR ' + e + ' ' + e.stack }} }})()")).unwrap_or_else(|e| panic!("{src}: {e:?}"));
    let out = b.it.display(v);
    assert!(!out.starts_with("ERR "), "{src}: {out}");
    out
}

fn layouts(p: &mut Page) -> u64 {
    p.browser().unwrap().geometry_stats().layouts
}

fn fresh(p: &mut Page) {
    p.browser().unwrap().dom.geometry.shared.borrow_mut().take();
}

/// Every kind of layout that the cache has to keep right. Classes `a` to `q` change the boxes or only the paint.
const CSS: &str = "
body { margin: 0; font: 14px/18px sans-serif }
.a { width: 50px } .b { color: #c00; background: #eee } .c { opacity: .5 } .d { transform: rotate(20deg) translate(3px, 2px) } .e { display: none }
.f { position: relative; top: 4px; left: 3px } .g { padding: 5px; border: 2px solid #000 } .h { float: left; width: 30px } .i { overflow: auto; height: 30px }
.j { visibility: hidden; z-index: 3 } .k { perspective: 100px; backface-visibility: hidden; transform-style: preserve-3d; transform: rotateY(180deg) }
.l { box-shadow: 0 0 3px #000; filter: blur(1px); mix-blend-mode: multiply; outline: 1px solid red; clip-path: inset(2px) } .m { font-size: 20px }
.n { margin-left: 10px } .o { display: inline-block; width: 20px } .p { display: flex } .q { display: grid; grid-template-columns: 1fr 2fr }
.r { position: absolute; top: 20px; left: 10px } .s { position: sticky; top: 0 } .t { height: 40px } .u { text-decoration: underline; letter-spacing: 1px }
.v { width: var(--w, 20px) } .w { translate: 5px 5px; rotate: 10deg } .x { contain: size; width: 10px; height: 10px } .y { will-change: transform }
.z { background: linear-gradient(#fff, #000); border-radius: 4px }
[data-x='1'] { width: 60px } [data-x='on'] { margin-top: 3px } [aria-selected='true'] { height: 40px } [title='t'] { margin-bottom: 2px } [role='x'] { padding-left: 4px }
#x1 { width: 40px } #x2 { height: 25px } #x3 { color: #060 }
.a + div { margin-top: 2px } div:has(> .e) { padding-top: 6px } div:has(.a) > span { color: #00c } .b ~ p { margin-left: 7px }
#sc1 { height: 40px; overflow: auto; width: 120px } #sc1 > .tall { height: 100px } #sc1 > .stick { position: sticky; top: 3px; height: 10px }
#b1::first-line { font-size: 18px } #b1 { width: 200px }
#cq1 { container-type: inline-size; width: 150px } #cq2 { color: #555 } @container (min-width: 100px) { #cq2 { padding-left: 9px; font-size: 16px } }
#cq1.a { width: 80px }
ol { counter-reset: n } ol li::before { counter-increment: n; content: counter(n) '. ' }
#f1 { display: flex } #f1 > div { flex: 1 } #g1 { display: grid; grid-template-columns: repeat(3, 1fr) } td { padding: 2px; border: 1px solid #999 }
#r1 { position: relative; height: 30px } #a1 { position: absolute; right: 0; top: 2px }
";

const BODY: &str = "
<div id=b1 class=blk>text <span id=s1>inline <b id=s2>bold</b></span> more text that goes on for a while to wrap<br>second</div>
<div id=f1><div id=f2>a</div><div id=f3>bb bb</div><div id=f4>c</div></div>
<div id=g1><div id=g2>1</div><div id=g3>2</div><div id=g4>3</div></div>
<table id=t1><tr><td id=td1>x</td><td id=td2>yy</td></tr></table>
<div id=r1><div id=a1>abs</div></div>
<div id=sc1><div class=tall id=tl1>tall</div><div class=stick id=st1>sticky</div></div>
<div id=tf1>transformed</div>
<ol><li id=l1>item</li><li id=l2>item</li></ol>
<img id=im1 width=30 height=20 src='data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7'>
<input id=in1 value=abc size=8><details id=d1><summary id=sm1>sum</summary><p id=dp1>body</p></details>
<svg id=sv1 width=50 height=20 viewBox='0 0 50 20'><rect id=rc1 width=10 height=10></rect></svg>
<div id=cq1><div id=cq2>in container</div></div>
<ol id=o2 start=3><li id=l3 value=7>seven</li><li id=l4>next</li></ol>
<select id=se1><option id=op1>a</option><option id=op2 selected label='a long label'>b</option></select><textarea id=ta1 rows=2 cols=10>some text</textarea>
<table id=t2><tr><td id=td3>1</td><td id=td4>2</td></tr><tr><td id=td5>3</td><td id=td6>4</td></tr></table>
<p id=h1>first</p><p id=sib1>second</p><p id=sib2>third</p><div id=e1><span id=e2>x</span></div>
";

/// Edits and reads, in the page. `E(op, i, k)` edits the element `i` of those with an `id`; `S()` reads every box and some points.
const LIB: &str = "
var CL = ['', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z'];
var ST = [['color', '#00f'], ['opacity', '.4'], ['width', '37px'], ['height', '33px'], ['transform', 'rotate(30deg)'], ['display', 'none'], ['display', 'block'], ['position', 'relative'],
  ['--w', '55px'], ['margin-left', '9px'], ['visibility', 'hidden'], ['overflow', 'hidden'], ['float', 'left'], ['font-size', '19px'], ['background', '#abc'], ['z-index', '2'],
  ['perspective', '50px'], ['backface-visibility', 'hidden'], ['transform-style', 'preserve-3d'], ['filter', 'blur(2px)'], ['clip-path', 'inset(1px)'], ['box-shadow', '0 0 2px #000'], ['content-visibility', 'hidden']];
var AT = [['hidden', ''], ['dir', 'rtl'], ['lang', 'ml'], ['value', 'abcdefghijkl'], ['size', '3'], ['width', '45'], ['height', '35'], ['open', ''], ['colspan', '2'], ['type', 'password'], ['contenteditable', 'true'], ['start', '5'], ['name', 'q'], ['slot', 's']];
var n = 0;
function all() { return Array.prototype.slice.call(document.querySelectorAll('[id]')); }
function E(op, i, k) {
  var a = all(), el = a[i % a.length];
  switch (op) {
    case 0: el.dataset.x = ['1', 'on', 'off', 'y'][k % 4]; break;
    case 1: if (k % 3 == 2) el.removeAttribute('aria-selected'); else el.setAttribute('aria-selected', k % 3 ? 'true' : 'false'); break;
    case 2: el.className = CL[k % CL.length] + ' ' + CL[(k * 7 + 3) % CL.length]; break;
    case 3: el.classList.toggle(CL[1 + k % (CL.length - 1)]); break;
    case 4: { var s = ST[k % ST.length]; if (k % 5 == 4) el.style.removeProperty(s[0]); else el.style.setProperty(s[0], s[1]); break; }
    case 5: el.setAttribute(['title', 'role', 'tabindex'][k % 3], ['t', 'x', '0', 'z'][(k >> 2) % 4]); break;
    case 6: { var t = AT[k % AT.length]; if (k % 2) el.removeAttribute(t[0]); else el.setAttribute(t[0], t[1]); break; }
    case 7: if (el.firstChild && el.firstChild.nodeType == 3) el.firstChild.nodeValue = 'new text ' + 'word '.repeat(k % 9); break;
    case 8: { var d = document.createElement(k % 2 ? 'span' : 'div'); d.id = 'n' + (n++); d.className = CL[k % CL.length]; d.textContent = 'added ' + k; el.appendChild(d); break; }
    case 9: if (el.id.charAt(0) == 'n') el.remove(); break;
    case 10: el.id = ['x1', 'x2', 'x3', 'b1', 'y' + k][k % 5]; break;
    case 11: el.style.cssText = ['', 'color: red', 'width: 20px; height: 9px', 'display: inline-block; opacity: .3'][k % 4]; break;
    case 12: el.setAttribute('data-x', 'v' + k); break;
  }
}
function S() {
  var out = [], a = Array.prototype.slice.call(document.querySelectorAll('*'));
  for (var i = 0; i < a.length; i++) {
    var e = a[i], r = e.getBoundingClientRect();
    out.push(i + ':' + [r.x, r.y, r.width, r.height, e.offsetLeft, e.offsetTop, e.offsetWidth, e.offsetHeight, e.scrollWidth, e.scrollHeight, e.clientWidth, e.scrollTop].join(','));
  }
  var d = document.documentElement;
  out.push('doc:' + [d.scrollWidth, d.scrollHeight, d.clientWidth, d.clientHeight].join(','));
  for (var y = 3; y < 300; y += 29) for (var x = 3; x < 400; x += 41) { var h = document.elementFromPoint(x, y); out.push('@' + x + ',' + y + '=' + (h ? a.indexOf(h) : -1)); }
  return out.join('\\n');
}
";

fn rng(seed: u64) -> impl FnMut(u64) -> u64 {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    move |n| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) % n
    }
}

/// Edit, and read from the kept layout and from a new one. The reads must be the same.
fn check(p: &mut Page, what: &str, edit: &str) {
    js(p, edit);
    let got = js(p, "S()");
    fresh(p);
    let want = js(p, "S()");
    if got != want {
        let at = got.lines().zip(want.lines()).find(|(a, b)| a != b);
        panic!("{what} after {edit}: the kept layout differs from a new one\n  kept: {:?}\n  new:  {:?}", at.map(|x| x.0), at.map(|x| x.1));
    }
}

fn lib_page(extra_css: &str) -> Page {
    let mut p = page(&format!("<!doctype html><style>{CSS}{extra_css}</style>{BODY}"));
    p.browser().unwrap().run_script(LIB).expect("lib");
    fresh(&mut p);
    js(&mut p, "S()");
    p
}

/// Edit `steps` times at random.
fn differential(extra_css: &str, seed: u64, steps: usize, ops: u64) {
    let mut p = lib_page(extra_css);
    let mut next = rng(seed);
    for step in 0..steps {
        let (op, i, k) = (next(ops), next(1000), next(1000));
        check(&mut p, &format!("seed {seed} step {step}"), &format!("E({op}, {i}, {k})"));
    }
}

/// Edits that the classes of the styles can get wrong: layout reads these properties in a way that is not the size of a box.
#[test]
fn a_kept_layout_after_an_edit_that_layout_reads_in_a_hidden_way() {
    let mut p = lib_page("");
    let on = |id: &str, css: &str| format!("document.getElementById('{id}').style.cssText = '{css}'");
    for (id, css) in [
        // `::first-line` does not reach a text with a color of its own.
        ("s1", "color: red"),
        ("s1", ""),
        ("s1", "opacity: .5"),
        ("s1", "box-shadow: 0 0 2px #000"),
        ("s1", "outline: 1px solid red"),
        ("s1", "filter: blur(1px)"),
        ("s1", "background-image: linear-gradient(#fff, #000)"),
        ("s1", "mix-blend-mode: multiply"),
        ("s1", ""),
        ("tf1", "transform: rotateY(180deg)"),
        ("tf1", "transform: rotateY(180deg); backface-visibility: hidden"),
        ("tf1", "transform: rotateY(180deg); backface-visibility: hidden; perspective: 50px"),
        ("tf1", "transform: rotate(20deg); transform-style: preserve-3d"),
        ("tf1", "will-change: transform; position: fixed; top: 5px"),
        ("sc1", "scroll-snap-type: y mandatory; scroll-padding-top: 5px"),
        ("sc1", "resize: both; overflow: auto"),
        ("st1", "scroll-margin-top: 4px; z-index: 3"),
        ("rc1", "fill: red; stroke: blue"),
        ("in1", "field-sizing: content"),
        ("im1", "object-position: 0 0; object-fit: cover"),
        ("f2", "visibility: hidden"),
        ("f3", "pointer-events: none; cursor: pointer"),
        ("a1", "clip-path: inset(3px)"),
        ("l1", "list-style-image: linear-gradient(#000, #fff)"),
        ("b1", "color: #00f"),
    ] {
        check(&mut p, id, &on(id, css));
    }
}

/// The attributes that layout reads by itself, not through a style: each one must move the layout.
#[test]
fn a_kept_layout_after_an_attribute_that_layout_reads() {
    let mut p = lib_page("");
    let at = |id: &str, set: &str| format!("(function () {{ var e = document.getElementById('{id}'); {set} }})()");
    for (id, set) in [
        ("d1", "e.setAttribute('open', '')"),
        ("d1", "e.removeAttribute('open')"),
        ("o2", "e.setAttribute('start', '100')"),
        ("l3", "e.setAttribute('value', '1000')"),
        ("td3", "e.setAttribute('colspan', '2')"),
        ("td5", "e.setAttribute('rowspan', '2')"),
        ("in1", "e.setAttribute('size', '30')"),
        ("in1", "e.setAttribute('type', 'checkbox')"),
        ("in1", "e.setAttribute('type', 'text'); e.setAttribute('value', 'a much longer value than before')"),
        ("ta1", "e.setAttribute('rows', '6')"),
        ("ta1", "e.setAttribute('cols', '40')"),
        ("op2", "e.setAttribute('label', 'x')"),
        ("op1", "e.setAttribute('selected', '')"),
        ("im1", "e.setAttribute('width', '90')"),
        ("im1", "e.setAttribute('height', '90')"),
        ("sv1", "e.setAttribute('width', '120')"),
        ("sv1", "e.setAttribute('viewBox', '0 0 10 10')"),
        ("rc1", "e.setAttribute('width', '30')"),
        ("b1", "e.setAttribute('hidden', '')"),
        ("b1", "e.removeAttribute('hidden'); e.setAttribute('contenteditable', 'true')"),
        ("f2", "e.setAttribute('dir', 'rtl')"),
    ] {
        check(&mut p, id, &at(id, set));
    }
}

#[test]
fn a_kept_layout_is_what_a_new_layout_gives() {
    for seed in 1..=3 {
        differential("", seed, 40, 13);
    }
}

/// `content: attr(data-x)` reads the attribute in the layout, not in the style: such a page keeps to the old key.
#[test]
fn a_kept_layout_follows_an_attribute_that_a_content_reads() {
    for seed in 11..=12 {
        differential("#e1::before { content: attr(data-x) ' ' attr(title); display: block } #e2::after { content: '[' attr(aria-selected) ']' }", seed, 30, 13);
    }
}

/// Edits of the list that move no box, and a read of a block: every read comes from the kept layout.
#[test]
fn a_kept_layout_after_edits_that_move_no_box() {
    let mut p = page(&format!("<!doctype html><style>{CSS}</style>{BODY}"));
    p.browser().unwrap().run_script(LIB).expect("lib");
    js(&mut p, "all()[3].offsetWidth");
    let before = layouts(&mut p);
    for k in 0..40 {
        let edit = ["setAttribute('data-x', 'v' + k)", "setAttribute('aria-selected', 'false')", "setAttribute('title', 'q' + k)", "setAttribute('role', 'r')", "className = 'zz'"][k % 5];
        js(&mut p, &format!("(function (k) {{ all()[k % 20].{edit} }})({k})"));
        js(&mut p, "all()[3].offsetWidth");
    }
    assert_eq!(layouts(&mut p) - before, 0);
}

fn rows(n: usize, css: &str, more: &str) -> Page {
    let list: String = (0..n).map(|i| format!("<div class=r id=r{i}>row {i} <span>text</span></div>")).collect();
    page(&format!("<!doctype html><style>body {{ margin: 0 }} .r {{ height: 20px }} .sz {{ height: 30px }} {css}</style><div id=u>{list}</div>{more}"))
}

/// Edit the row 7, then read a size, as UI code does. Gives the layouts that the edit made.
fn made(p: &mut Page, edit: &str) -> u64 {
    js(p, "document.getElementById('u').offsetHeight");
    let before = layouts(p);
    js(p, &format!("(function () {{ var e = document.getElementById('r7'); {edit}; return document.getElementById('u').offsetHeight }})()"));
    layouts(p) - before
}

#[test]
fn an_edit_that_moves_no_box_makes_no_layout() {
    for edit in [
        "e.dataset.x = 1",
        "e.setAttribute('aria-selected', 'true')",
        "e.className = 'r none'",
        "e.setAttribute('title', 't'); e.setAttribute('role', 'x'); e.setAttribute('tabindex', '0'); e.id = 'other'",
        "e.style.color = 'red'",
        "e.style.opacity = '.5'",
        "e.style.setProperty('--w', '3px')",
    ] {
        let mut p = rows(200, "", "");
        assert_eq!(made(&mut p, edit), 0, "{edit}");
    }
}

#[test]
fn an_edit_that_moves_a_box_makes_one_layout() {
    for edit in [
        "e.style.width = '50px'",
        "e.style.height = '50px'",
        "e.firstChild.nodeValue = 'longer text'",
        "e.appendChild(document.createElement('b'))",
        "e.remove()",
        "e.className = 'sz'",
        "e.setAttribute('hidden', '')",
        "e.setAttribute('lang', 'ml')",
        "e.setAttribute('dir', 'rtl')",
        "e.style.transform = 'rotate(5deg)'",
        "e.style.display = 'none'",
        "e.style.perspective = '10px'",
        "e.style.setProperty('perspective-origin', '10px 10px')",
        "e.style.backfaceVisibility = 'hidden'",
    ] {
        let mut p = rows(200, "", "");
        assert_eq!(made(&mut p, edit), 1, "{edit}");
    }
}

#[test]
fn a_width_attribute_of_an_image_makes_one_layout() {
    let mut p = rows(50, "", "<img id=im width=10 height=10>");
    js(&mut p, "document.getElementById('im').offsetWidth");
    let before = layouts(&mut p);
    js(&mut p, "document.getElementById('im').setAttribute('width', '40')");
    assert_eq!(js(&mut p, "document.getElementById('im').offsetWidth"), "40");
    assert_eq!(layouts(&mut p) - before, 1);
}

#[test]
fn a_page_whose_content_reads_an_attribute_makes_a_layout_for_it() {
    let mut p = rows(50, "#r7::before { content: attr(data-x); display: block }", "");
    js(&mut p, "document.getElementById('u').offsetHeight");
    assert_eq!(made(&mut p, "e.dataset.x = 'hello'"), 1);
}
