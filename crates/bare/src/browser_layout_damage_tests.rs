//! The layout of a read stays after an edit that moves no box (`Dom::layout_shared`, `Document::layout_revision`). The random test makes edits
//! on pages with many kinds of layout, and after each edit it compares what a read gives from the kept layout with what a new layout gives.

use crate::browser::*;
use crate::eng_new::Peek;
use crate::js_limits::{EvalLimits, HeapLimits};
use crate::page::{Page, Source};
use bare_html::tree;
use bare_window::{App, Event, Mods};

const NO: Mods = Mods { shift: false, ctrl: false, alt: false, meta: false };

fn page(html: &str) -> Page {
    let mut b = Browser::new(tree::parse(html), BrowserLimits::default(), EvalLimits { max_steps: 2_000_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    b.use_virtual_clock();
    b.set_viewport(400.0, 300.0).expect("viewport");
    b.set_document_url("http://localhost/damage.html").expect("url");
    Page::new(Source::Browser(Box::new(b.into())), (400, 300))
}

fn js(p: &mut Page, src: &str) -> String {
    try_js(p, src).unwrap_or_else(|e| panic!("{src}: {e}"))
}

/// `Err` when the engine stops the script with a limit of its own (`Limit(...)`): the page is out of what it may do, which is not a layout error.
fn try_js(p: &mut Page, src: &str) -> Result<String, String> {
    let b = p.browser().unwrap();
    let v = b.run_script(&format!("(function () {{ try {{ return String({src}) }} catch (e) {{ return 'ERR ' + e + ' ' + e.stack }} }})()")).map_err(|e| format!("{e:?}"))?;
    let out = b.it.display(v);
    assert!(!out.starts_with("ERR "), "{src}: {out}");
    Ok(out)
}

fn restyles(p: &mut Page) -> u64 {
    p.browser().unwrap().computed_stats().restyles
}

fn layouts(p: &mut Page) -> u64 {
    p.browser().unwrap().geometry_stats().layouts
}

/// Forget the layout and the cascade of the reads: the next read makes both from nothing.
fn fresh(p: &mut Page) {
    p.browser().unwrap().dom.forget_reads();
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
.a + div { margin-top: 2px } div:has(> .e) { padding-top: 6px } .b ~ p { margin-left: 7px }
#sc1 { height: 40px; overflow: auto; width: 120px } #sc1 > .tall { height: 100px } #sc1 > .stick { position: sticky; top: 3px; height: 10px }
#b1 { width: 200px }
#cq1 { container-type: inline-size; width: 150px } #cq2 { color: #555 } @container (min-width: 100px) { #cq2 { padding-left: 9px; font-size: 16px } }
#cq1.a { width: 80px }
ol { counter-reset: n } ol li::before { counter-increment: n; content: counter(n) '. ' }
#f1 { display: flex } #f1 > div { flex: 1 } #g1 { display: grid; grid-template-columns: repeat(3, 1fr) } td { padding: 2px; border: 1px solid #999 }
#r1 { position: relative; height: 30px } #a1 { position: absolute; right: 0; top: 2px }
.ba::before { content: 'before text that is long enough to wrap around' } .bb::after { content: 'y'; display: block; height: 5px } .bc::before { content: ''; display: inline-block; width: 10px; height: 12px }
.an { animation: grow 1s linear forwards } @keyframes grow { from { width: 10px } to { width: 90px } } .tr { transition: width .5s linear, height .5s linear } .tr.a { width: 70px } .tr.t { height: 44px }
@media (max-width: 350px) { .m { font-size: 12px } #b1 { width: 100px } #f1 { flex-direction: column } }
#cq3 { container-type: inline-size; width: 60vw } @container (min-width: 200px) { #cq4 { padding-left: 12px; font-size: 17px } }
#in1:focus { width: 200px } #ta1:focus { height: 90px } div:focus-within { padding-left: 4px } #b1:hover { padding-top: 3px } #f2:hover { flex: 3 } #bt1:active { padding: 6px }
#ta1 { field-sizing: content } #ck1:checked + #ck2 { margin-left: 8px } #in1:disabled { width: 20px } :target { margin-left: 6px } :lang(ml) { letter-spacing: 1px } :dir(rtl) > #ck2 { padding: 2px }
#sh1 { display: block } #dg1 { width: 90px } #po1 { width: 50px } #if1 { border: 1px solid #000 } #l5 { list-style-image: url(m.png); list-style-position: inside } #l5 + #im2 { margin-left: 2px }
";

/// A `:has()` that is not at the subject of its compound makes each class change restyle the whole page: a page without it restyles in place.
const HAS: &str = "div:has(.a) > span { color: #00c }";

/// With a `::first-line` rule a change of color counts as a layout change (`browser_computed.rs`): a page with one never keeps its layout after a style change.
const FIRST_LINE: &str = "#b1::first-line { font-size: 18px }";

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
<input id=ck1 type=checkbox><span id=ck2>after check</span><input id=ra1 type=radio name=g><input id=ra2 type=radio name=g>
<dialog id=dg1>dialog</dialog><div id=po1 popover>pop</div><div id=sh1><span id=sh2 slot=x>light</span><b id=sh3>other</b></div>
<iframe id=if1 width=80 height=40 srcdoc='<p>in frame</p>'></iframe><div id=tg1>target</div><style id=st1>.sty { width: 77px }</style>
<div id=cq3><div id=cq4>cq text</div></div><a id=an1 href='#tg1'>link</a><button id=bt1>button</button><ul id=ul1><li id=l5>marker</li></ul><img id=im2 alt=''>
";

/// Edits and reads, in the page. `E(op, i, k)` edits the element `i` of those with an `id`; `S()` reads every box and some points.
const LIB: &str = r#"
var CL = ['', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', 'ba', 'bb', 'bc', 'an', 'tr', 'tr a', 'tr t'];
var ST = [['color', '#00f'], ['opacity', '.4'], ['width', '37px'], ['height', '33px'], ['transform', 'rotate(30deg)'], ['display', 'none'], ['display', 'block'], ['position', 'relative'],
  ['--w', '55px'], ['margin-left', '9px'], ['visibility', 'hidden'], ['overflow', 'hidden'], ['float', 'left'], ['font-size', '19px'], ['background', '#abc'], ['z-index', '2'],
  ['perspective', '50px'], ['backface-visibility', 'hidden'], ['transform-style', 'preserve-3d'], ['filter', 'blur(2px)'], ['clip-path', 'inset(1px)'], ['box-shadow', '0 0 2px #000'], ['content-visibility', 'hidden'],
  ['content', "'x'"], ['zoom', '1.5'], ['writing-mode', 'vertical-rl'], ['list-style-image', 'url(m.png)'], ['display', 'inline'], ['display', 'contents'], ['text-overflow', 'ellipsis'], ['pointer-events', 'none']];
var AT = [['hidden', ''], ['dir', 'rtl'], ['lang', 'ml'], ['value', 'abcdefghijkl'], ['size', '3'], ['width', '45'], ['height', '35'], ['open', ''], ['colspan', '2'], ['type', 'password'], ['contenteditable', 'true'], ['start', '5'], ['name', 'q'], ['slot', 's']];
var SH = '<style>:host(.a) { width: 50px } p { margin: 2px } ::slotted(span) { color: red; padding-left: 3px }</style><slot name=x></slot><p id=sp>shadow</p><slot></slot>';
var SHS = [':host { display: block; padding: 3px } p { margin: 9px }', 'p { font-size: 20px } ::slotted(*) { margin-left: 5px }', ''];
var FO = ['in1', 'ta1', 'se1', 'bt1', 'an1', 'sm1', 'ck1'];
var n = 0, ins = 0, RO = {}, IO = {};
var C = {};
function $(id) { return C[id] || (C[id] = document.getElementById(id)); }
function T(f) { try { f() } catch (e) {} }
function all() { return Array.prototype.slice.call(document.querySelectorAll('[id]')); }
all().forEach(function (e) { C[e.id] = e; });
function E(op, i, k) {
  var a = all(), el = a[i % a.length];
  switch (op) {
    case 0: el.dataset.x = ['1', 'on', 'off', 'y'][k % 4]; break;
    case 1: if (k % 3 == 2) el.removeAttribute('aria-selected'); else el.setAttribute('aria-selected', k % 3 ? 'true' : 'false'); break;
    case 2: el.className = CL[k % CL.length] + ' ' + CL[(k * 7 + 3) % CL.length]; break;
    case 3: el.classList.toggle(CL[1 + k % (CL.length - 1)].split(' ')[0]); break;
    case 4: { var s = ST[k % ST.length]; if (k % 5 == 4) el.style.removeProperty(s[0]); else el.style.setProperty(s[0], s[1]); break; }
    case 5: el.setAttribute(['title', 'role', 'tabindex'][k % 3], ['t', 'x', '0', 'z'][(k >> 2) % 4]); break;
    case 6: { var t = AT[k % AT.length]; if (k % 2) el.removeAttribute(t[0]); else el.setAttribute(t[0], t[1]); break; }
    case 7: if (el.firstChild && el.firstChild.nodeType == 3) el.firstChild.nodeValue = 'new text ' + 'word '.repeat(k % 9); break;
    case 8: { var d = document.createElement(k % 2 ? 'span' : 'div'); d.id = 'n' + (n++); d.className = CL[k % CL.length]; d.textContent = 'added ' + k; el.appendChild(d); break; }
    case 9: if (el.id.charAt(0) == 'n') el.remove(); break;
    case 10: if (el == $('im1') || el == $('im2')) break; el.id = ['x1', 'x2', 'x3', 'b1', 'y' + k][k % 5]; break;
    case 11: el.style.cssText = ['', 'color: red', 'width: 20px; height: 9px', 'display: inline-block; opacity: .3'][k % 4]; break;
    case 12: el.setAttribute('data-x', 'v' + k); break;
    case 13: { var f = $(FO[i % FO.length]); if (k % 3 == 0) f.blur(); else f.focus(); break; }
    case 14: switch (k % 10) {
      case 0: $('in1').value = 'x'.repeat(k % 40); break;
      case 1: $('ck1').checked = !$('ck1').checked; break;
      case 2: $('ck1').indeterminate = !$('ck1').indeterminate; break;
      case 3: $('se1').selectedIndex = k % 2; break;
      case 4: $('op1').selected = !!(k & 1); break;
      case 5: $('ta1').value = 'line\n'.repeat(k % 7); break;
      case 6: $('ra' + (1 + k % 2)).checked = true; break;
      case 7: $('in1').disabled = !!(k & 1); break;
      case 8: $('ck1').disabled = !!(k & 1); break;
      case 9: $('in1').readOnly = !!(k & 1); break;
    } break;
    case 15: switch (k % 6) {
      case 0: $('d1').open = !$('d1').open; break;
      case 1: T(function () { $('dg1').show(); }); break;
      case 2: T(function () { $('dg1').close(); }); break;
      case 3: T(function () { $('dg1').showModal(); }); break;
      case 4: T(function () { $('po1').showPopover(); }); break;
      case 5: T(function () { $('po1').hidePopover(); }); break;
    } break;
    case 16: if (k % 3 == 0) $('sc1').scrollTop = k % 80; else if (k % 3 == 1) window.scrollTo(0, k % 60); else $('sc1').scrollLeft = k % 30; break;
    case 17: { var h = $('sh1'); if (!h.shadowRoot) { h.attachShadow({ mode: 'open' }).innerHTML = SH; break; }
      var r = h.shadowRoot;
      switch (k % 6) {
        case 0: $('sh2').setAttribute('slot', ['x', 'y', ''][(k >> 3) % 3]); break;
        case 1: r.querySelector('slot').setAttribute('name', ['x', 'y', 'z'][(k >> 3) % 3]); break;
        case 2: r.querySelector('p').className = CL[k % CL.length]; break;
        case 3: r.querySelector('style').textContent = SHS[(k >> 3) % SHS.length]; break;
        case 4: h.className = CL[k % CL.length]; break;
        case 5: r.querySelector('p').textContent = 'shadow ' + 'word '.repeat(k % 8); break;
      } break; }
    case 18: { var sh = document.styleSheets[0];
      switch (k % 8) {
        case 0: T(function () { sh.insertRule('.' + CL[1 + k % 26] + ' { width: ' + (10 + k % 80) + 'px }', 0); ins++; }); break;
        case 1: if (ins) T(function () { sh.deleteRule(0); ins--; }); break;
        case 2: if (ins) T(function () { sh.cssRules[0].style.setProperty(['width', 'height', 'color', 'margin-left', 'display'][(k >> 3) % 5], ['30px', '12px', 'red', '7px', 'none'][(k >> 3) % 5]); }); break;
        case 3: $('st1').textContent = ['.sty { width: 77px }', '.sty { color: red }', '#r1 { height: 50px }', ''][(k >> 3) % 4]; break;
        case 4: T(function () { var q = new CSSStyleSheet(); q.replaceSync('#r1 { height: ' + (10 + k % 50) + 'px } .y { width: 33px }'); document.adoptedStyleSheets = (k & 8) ? [q] : []; }); break;
        case 5: $('st1').disabled = !!(k & 8); break;
        case 6: $('st1').setAttribute('media', ['', '(max-width: 100px)', 'print'][(k >> 3) % 3]); break;
        case 7: T(function () { sh.media.mediaText = ['', '(max-width: 100px)'][(k >> 3) % 2]; }); break;
      } break; }
    case 19: { var fr = $('if1'); switch (k % 5) {
        case 0: fr.setAttribute('width', 50 + k % 100); break;
        case 1: fr.setAttribute('height', 20 + k % 80); break;
        case 2: fr.style.display = ['', 'none', 'block'][(k >> 3) % 3]; break;
        case 3: fr.setAttribute('srcdoc', '<p style="height:' + (k % 90) + 'px">frame ' + k + '</p>'); break;
        case 4: fr.setAttribute('scrolling', 'no'); fr.setAttribute('frameborder', k & 8 ? '0' : '1'); break; } break; }
    case 20: location.hash = ['#tg1', '#sc1', '#nope', ''][k % 4]; break;
    case 21: switch (k % 6) {
        case 0: document.documentElement.dir = ['ltr', 'rtl'][k >> 3 & 1]; break;
        case 1: document.documentElement.lang = ['en', 'ml', 'ar'][(k >> 3) % 3]; break;
        case 2: document.body.dir = ['rtl', 'ltr', ''][(k >> 3) % 3]; break;
        case 3: document.documentElement.style.setProperty('--w', (10 + k % 90) + 'px'); break;
        case 4: document.body.style.zoom = ['1', '1.5', '.8'][(k >> 3) % 3]; break;
        case 5: document.documentElement.className = CL[k % CL.length]; break;
    } break;
  }
}
// Set (or take away) one property on one of the elements that stand for each kind of box. One element at a time: an edit of all of them makes the
// cascade of the whole page again, and the layout is not kept then.
var TG = ['s1', 'f2', 'a1', 'st1', 'tf1', 'b1', 'l1', 'in1', 'im1', 'td1', 'g2', 'sc1', 'sv1', 'rc1', 'e2', 'ck2', 'sh1', 'if1', 'cq4', 'l5', 'dp1', 'se1'];
function P(name, value, j) { var e = $(TG[j % TG.length]); if (value === null) e.style.removeProperty(name); else e.style.setProperty(name, value); }
['f2', 'b1', 'r1', 'cq4', 'sh1'].forEach(function (id) { new ResizeObserver(function (es) { es.forEach(function (e) { RO[id] = e.contentRect.width + 'x' + e.contentRect.height; }); }).observe($(id)); });
['b1', 'tl1', 'l5'].forEach(function (id) { new IntersectionObserver(function (es) { es.forEach(function (e) { IO[id] = e.intersectionRatio.toFixed(3) + ' ' + e.boundingClientRect.top; }); }).observe($(id)); });
function R(f) { try { return f() } catch (e) { return 'ERR ' + e.message } }
function S() {
  var out = [], a = Array.prototype.slice.call(document.querySelectorAll('*'));
  if ($('sh1').shadowRoot) a = a.concat(Array.prototype.slice.call($('sh1').shadowRoot.querySelectorAll('*')));
  for (var i = 0; i < a.length; i++) {
    var e = a[i];
    out.push(i + ':' + R(function () { var r = e.getBoundingClientRect(), c = i % 6 ? {} : getComputedStyle(e);
      return [r.x, r.y, r.width, r.height, e.offsetLeft, e.offsetTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.scrollTop, c.width, c.height].join(','); }));
  }
  var d = document.documentElement;
  out.push('doc:' + R(function () { return [d.scrollWidth, d.scrollHeight, d.clientWidth, d.clientHeight, window.scrollX, window.scrollY].join(','); }));
  for (var y = 5; y < 300; y += 61) for (var x = 5; x < 400; x += 79) { out.push('@' + x + ',' + y + '=' + R(function () { var h = document.elementFromPoint(x, y); return h ? a.indexOf(h) : -1; })); }
  out.push('RO ' + JSON.stringify(RO) + ' IO ' + JSON.stringify(IO));
  return out.join('\n');
}
"#;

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

fn bitmap(w: u32, h: u32) -> bare_html::dom::Bitmap {
    (w, h, bare_html::dom::Pixels::from(vec![0xff00_00ff; (w * h) as usize]))
}

fn by_id(p: &mut Page, id: &str) -> bare_html::dom::NodeId {
    let doc = p.browser().unwrap().document();
    let doc = doc.borrow();
    let want = doc.find_atom("id").expect("id");
    let mut stack = vec![doc.root()];
    while let Some(n) = stack.pop() {
        if doc.attr(n, want) == Some(id) {
            return n;
        }
        stack.extend(doc.children(n));
    }
    panic!("no #{id}")
}

/// The number of kinds of edit: `0..=21` run in the page (`E`), the others here.
const KINDS: u64 = 29;

/// One edit of kind `op`. The kinds `22..` are the ones that come from the host: a resize, a picture that arrives, the clock, the pointer.
fn edit(p: &mut Page, op: u64, i: u64, k: u64) {
    match op {
        0..=21 => drop(try_js(p, &format!("E({op}, {i}, {k})"))),
        22 => {
            let (w, h) = [(400, 300), (300, 300), (520, 200), (340, 500)][k as usize % 4];
            p.resize(w, h);
        }
        23 => {
            let id = by_id(p, ["im1", "im2"][k as usize % 2]);
            let image = (k % 5 != 4).then(|| bitmap(1 + k as u32 % 40, 1 + (k as u32 >> 3) % 30));
            p.browser().unwrap().document().borrow_mut().set_image(id, image);
        }
        24 => p.browser().unwrap().document().borrow_mut().set_css_image(bare_css::urls::intern("m.png"), bitmap(1 + k as u32 % 40, 1 + (k as u32 >> 3) % 30)),
        25 => {
            let _ = p.browser().unwrap().advance_time((k % 6) as f64 * 150.0, 100);
        }
        26 => drop(p.handle(Event::PointerMove { x: 5.0 + (i % 5) as f64 * 79.0, y: 5.0 + (k % 5) as f64 * 61.0, buttons: 0, mods: NO })),
        27 => {
            let (x, y) = (5.0 + (i % 5) as f64 * 79.0, 5.0 + (k % 5) as f64 * 61.0);
            for pressed in [true, false] {
                p.handle(Event::PointerButton { x, y, button: 0, buttons: pressed as u16, pressed, mods: NO });
            }
        }
        _ => p.scale([1.0, 1.5, 2.0][k as usize % 3]),
    }
}

/// The numbers of a line, and the line with them taken out.
fn numbers(line: &str) -> (String, Vec<f64>) {
    let (mut text, mut found, mut cur) = (String::new(), Vec::new(), String::new());
    for c in line.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() || c == '.' || (c == '-' && cur.is_empty()) {
            cur.push(c);
            continue;
        }
        match cur.parse::<f64>() {
            Ok(n) => found.push(n),
            Err(_) => text.push_str(&cur),
        }
        cur.clear();
        text.push(c);
    }
    (text, found)
}

/// Are two reads the same? The sizes that an observer got (`RO`, `IO`) come from the frame in which it ran, and a frame of a running animation is
/// not at the same instant in two pages (seen: 11.265625 and 11.28125 in one test run, never in another run of the same edits): they may differ by a
/// pixel. Every other read must be the same.
fn close(got: &str, want: &str) -> bool {
    if got == want {
        return true;
    }
    if !got.starts_with("RO ") {
        return false;
    }
    let (a, b) = (numbers(got), numbers(want));
    a.0 == b.0 && a.1.len() == b.1.len() && a.1.iter().zip(&b.1).all(|(x, y)| (x - y).abs() <= 1.0)
}

/// The reads of a page that kept its layout, and of a twin that made everything again before each edit and each read. `false`: a page ran into a
/// limit of the engine (too many live animations), so the run ends there.
fn same(kept: &mut Page, twin: &mut Page, what: &str) -> bool {
    fresh(twin);
    let (Ok(got), Ok(want)) = (try_js(kept, "S()"), try_js(twin, "S()")) else { return false };
    let at = got.lines().zip(want.lines()).find(|(a, b)| !close(a, b));
    if at.is_some() || got.lines().count() != want.lines().count() {
        panic!("{what}: the kept layout differs from a new one\n  kept: {:?}\n  new:  {:?}", at.map(|x| x.0), at.map(|x| x.1));
    }
    true
}

/// Edit two pages the same way `steps` times at random (the kinds in turn, so each one comes up): one keeps its layout and its cascade, the
/// other forgets them before each edit and each read. An even seed adds `HAS` and `FIRST_LINE` to the page: then most edits restyle the whole page, and the
/// kept page keeps no cascade. Gives the edits made, and the restyles in place of the kept page.
fn differential(extra_css: &str, seed: u64, steps: usize, kinds: u64) -> (usize, u64) {
    let css = if seed % 2 == 0 { format!("{HAS}{FIRST_LINE}{extra_css}") } else { extra_css.to_string() };
    let (mut kept, mut twin) = (lib_page(&css), lib_page(&css));
    let mut next = rng(seed);
    for step in 0..steps {
        let (op, i, k) = ((step as u64 + seed) % kinds, next(1000), next(1000));
        fresh(&mut twin);
        // With `DAMAGE_TWIN` both pages forget: the two must agree then, or the test itself is not steady.
        if std::env::var("DAMAGE_TWIN").is_ok() {
            fresh(&mut kept);
        }
        edit(&mut kept, op, i, k);
        edit(&mut twin, op, i, k);
        if !same(&mut kept, &mut twin, &format!("seed {seed} step {step}: E({op}, {i}, {k})")) {
            return (step, restyles(&mut kept));
        }
    }
    (steps, restyles(&mut kept))
}

/// Edits that the classes of the styles can get wrong: layout reads these properties in a way that is not the size of a box.
#[test]
fn a_kept_layout_after_an_edit_that_layout_reads_in_a_hidden_way() {
    for css in ["", FIRST_LINE] {
        hidden(css);
    }
}

fn hidden(css: &str) {
    let mut p = lib_page(css);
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
    let (_, restyled) = differential("", 1, KINDS as usize, KINDS);
    assert!(restyled >= 8, "the kept page restyled in place {restyled} times: the test does not reach the path that it is for");
}

/// The same test for a number of seeds that `DAMAGE_SEEDS` gives (from `DAMAGE_FROM`, `DAMAGE_STEPS` edits each), to run by hand.
#[test]
fn a_kept_layout_is_what_a_new_layout_gives_for_many_seeds() {
    let var = |name: &str, default: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
    let (from, seeds, steps) = (var("DAMAGE_FROM", 100), var("DAMAGE_SEEDS", 2), var("DAMAGE_STEPS", 25));
    let done: Vec<(usize, u64)> = (from..from + seeds).map(|seed| differential("", seed, steps as usize, KINDS)).collect();
    report(&format!("{seeds} seeds from {from}, {} edits, {} restyles in place", done.iter().map(|d| d.0).sum::<usize>(), done.iter().map(|d| d.1).sum::<u64>()));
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

/// The picture of a `list-style-image` gives its size to the marker (`layout::boxes::marker_image`), so the text after it moves when the picture arrives.
#[test]
fn a_list_picture_that_arrives_moves_the_text_after_its_marker() {
    let mut p = page("<!doctype html><style>body { margin: 0 } ul { margin: 0; padding: 0; list-style-image: url(m.png); list-style-position: inside }</style><ul><li><span id=t>text</span></li></ul>");
    let x = "document.getElementById('t').getBoundingClientRect().x";
    let before: f64 = js(&mut p, x).parse().unwrap();
    p.browser().unwrap().document().borrow_mut().set_css_image(bare_css::urls::intern("m.png"), bitmap(40, 10));
    let after: f64 = js(&mut p, x).parse().unwrap();
    assert!(after >= before + 30.0, "the text stays at {before} after a marker of 40 pixels");
}

/// An inline box with no paint has no fragment of its own (`layout::inline::inline_box`): a paint that it gets makes a layout.
#[test]
fn an_inline_box_that_gets_paint_makes_a_layout() {
    for edit in [
        "e.firstElementChild.style.opacity = '.5'",
        "e.firstElementChild.style.boxShadow = '0 0 2px #000'",
        "e.firstElementChild.style.outline = '1px solid red'",
        "e.firstElementChild.style.filter = 'blur(1px)'",
        "e.firstElementChild.style.mixBlendMode = 'multiply'",
        "e.firstElementChild.style.clipPath = 'inset(1px)'",
        "e.firstElementChild.style.backgroundImage = 'linear-gradient(#fff, #000)'",
        "e.firstElementChild.style.backgroundColor = 'red'",
    ] {
        let mut p = rows(200, "", "");
        assert_eq!(made(&mut p, edit), 1, "{edit}");
    }
}

/// A block draws all of these without a new layout.
#[test]
fn a_paint_that_only_the_display_list_reads_makes_no_layout() {
    for edit in [
        "e.style.opacity = '.5'",
        "e.style.boxShadow = '0 0 2px #000'",
        "e.style.outline = '1px solid red'",
        "e.style.filter = 'blur(1px)'",
        "e.style.mixBlendMode = 'multiply'",
        "e.style.clipPath = 'inset(1px)'",
        "e.style.backgroundImage = 'linear-gradient(#fff, #000)'",
        "e.style.backgroundColor = 'red'",
        "e.style.borderRadius = '4px'",
        "e.style.textDecoration = 'underline'",
        "e.style.visibility = 'hidden'",
        "e.style.cursor = 'pointer'",
        "e.style.zIndex = '4'",
        "e.style.maskImage = 'linear-gradient(#fff, #000)'",
    ] {
        let mut p = rows(200, "", "");
        assert_eq!(made(&mut p, edit), 0, "{edit}");
    }
}

/// A property that no rule of the class list knows has to make a layout: the rule is closed.
#[test]
fn a_content_that_changes_makes_a_layout() {
    let mut p = rows(50, "#r7.ba::before { content: 'a long text before' }", "");
    assert_eq!(made(&mut p, "e.className = 'r ba'"), 1);
    let mut p = rows(50, "#r7::before { content: 'x' } #r7.ba::before { content: 'a long text before the row that wraps' }", "");
    assert_eq!(made(&mut p, "e.className = 'r ba'"), 1);
}

/// Each kind of state of the user that a rule reads: the pointer, a press, the focus.
#[test]
fn a_kept_layout_after_a_state_of_the_user() {
    let mut p = lib_page("");
    for (what, op, i, k) in [("hover", 26, 0, 0), ("hover", 26, 1, 1), ("hover", 26, 2, 2), ("press", 27, 0, 0), ("press", 27, 3, 4), ("focus", 13, 0, 1), ("focus", 13, 1, 1), ("blur", 13, 1, 0), ("focus", 13, 3, 4)] {
        for _ in 0..2 {
            edit(&mut p, op, i, k);
            let got = js(&mut p, "S()");
            fresh(&mut p);
            assert_eq!(got, js(&mut p, "S()"), "{what} {op} {i} {k}");
        }
    }
}

/// Write what a run by hand did to the file that `DAMAGE_OUT` names.
fn report(line: &str) {
    if let Ok(path) = std::env::var("DAMAGE_OUT") {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).expect("report");
        writeln!(f, "{line}").expect("report");
    }
}

/// The sweep: set each value on a box, read, take it away, read.
fn sweep_pairs(pairs: &[(&str, &str, usize)], in_place: bool) -> usize {
    let mut p = lib_page("");
    let mut n = 0;
    for (name, value, target) in pairs {
        for set in [format!("'{value}'"), "null".to_string()] {
            js(&mut p, &format!("P('{name}', {set}, {target})"));
            let got = js(&mut p, "S()");
            fresh(&mut p);
            let want = js(&mut p, "S()");
            if got != want {
                let at = got.lines().zip(want.lines()).find(|(a, b)| a != b);
                panic!("{name}: {value} on {target} (set {set}): the kept layout differs from a new one\n  kept: {:?}\n  new:  {:?}", at.map(|x| x.0), at.map(|x| x.1));
            }
            n += 1;
        }
    }
    let restyled = restyles(&mut p);
    assert!(!in_place || restyled as usize * 2 >= n, "the page restyled in place {restyled} times for {n} edits: the sweep does not reach the path that it is for");
    n
}

/// Each name with each value, on `targets` boxes of the kinds that the page has (a different set for each name and value).
fn sweep(names: &[&str], values: &[&str], targets: usize) -> usize {
    let mut pairs = Vec::new();
    for (ni, name) in names.iter().enumerate() {
        for (vi, value) in values.iter().enumerate() {
            pairs.extend((0..targets).map(|t| (*name, *value, ni * 3 + vi + t * 4)));
        }
    }
    sweep_pairs(&pairs, false)
}

/// One value of each group of properties that a box, a line, a flex or grid container, a table, a scroller or the paint of a box reads.
const GROUPS: &[(&str, &str)] = &[
    ("width", "37px"), ("height", "33px"), ("min-width", "90px"), ("max-width", "20px"), ("min-height", "50px"), ("max-height", "10px"), ("margin-left", "9px"), ("margin-top", "7px"),
    ("padding", "6px"), ("border", "3px solid red"), ("box-sizing", "border-box"), ("display", "none"), ("display", "inline"), ("display", "flex"), ("display", "contents"), ("display", "inline-block"),
    ("position", "relative"), ("position", "absolute"), ("position", "sticky"), ("position", "fixed"), ("top", "5px"), ("left", "5px"), ("float", "left"), ("clear", "both"), ("overflow", "hidden"),
    ("overflow", "scroll"), ("font-size", "22px"), ("font-family", "monospace"), ("font-weight", "bold"), ("line-height", "30px"), ("letter-spacing", "3px"), ("word-spacing", "5px"), ("text-indent", "12px"),
    ("text-align", "center"), ("white-space", "nowrap"), ("vertical-align", "top"), ("text-transform", "uppercase"), ("direction", "rtl"), ("writing-mode", "vertical-rl"), ("flex-direction", "column"),
    ("flex-grow", "2"), ("flex-wrap", "wrap"), ("align-items", "center"), ("justify-content", "center"), ("gap", "8px"), ("grid-template-columns", "1fr 1fr 1fr"), ("order", "2"), ("transform", "scale(2)"),
    ("translate", "5px 5px"), ("perspective", "50px"), ("list-style-position", "inside"), ("columns", "2"), ("aspect-ratio", "2"), ("content-visibility", "hidden"), ("contain", "size"), ("zoom", "2"),
    ("scrollbar-width", "none"), ("scrollbar-gutter", "stable"), ("text-overflow", "ellipsis"), ("table-layout", "fixed"), ("border-spacing", "6px"), ("field-sizing", "content"), ("content", "\"x\""),
    ("color", "red"), ("background", "#abc"), ("box-shadow", "0 0 2px #000"), ("outline", "2px solid red"), ("filter", "blur(1px)"), ("clip-path", "inset(1px)"), ("opacity", ".4"),
    ("pointer-events", "none"), ("visibility", "hidden"), ("border-radius", "6px"), ("text-decoration", "underline"), ("mask-image", "linear-gradient(#000, #fff)"),
];

#[test]
fn a_kept_layout_after_a_property_of_each_group() {
    // Each on a block with text (`b1`, the 6th of `TG`), and on a box of another kind.
    let pairs: Vec<(&str, &str, usize)> = GROUPS.iter().enumerate().flat_map(|(i, g)| [(g.0, g.1, 5), (g.0, g.1, i * 7)]).collect();
    sweep_pairs(&pairs, true);
}

const VALUES: [&str; 6] = ["10px", "auto", "none", "red", "1", "center"];

fn names() -> Vec<&'static str> {
    bare_css::values::Property::ALL.iter().map(|p| p.name()).filter(|n| !n.starts_with('-')).collect()
}

/// A few properties and values, chosen by a seed: the whole sweep is `a_kept_layout_after_each_property` with `DAMAGE_SWEEP=all`.
#[test]
fn a_kept_layout_after_a_property_of_a_seed() {
    let all = names();
    let mut next = rng(7);
    let take: Vec<&str> = (0..12).map(|_| all[next(all.len() as u64) as usize]).collect();
    let values: Vec<&str> = (0..3).map(|_| VALUES[next(VALUES.len() as u64) as usize]).collect();
    sweep(&take, &values, 1);
}

#[test]
fn a_kept_layout_after_each_property() {
    if std::env::var("DAMAGE_SWEEP").as_deref() != Ok("all") {
        return;
    }
    let all = names();
    let n = sweep(&all, &VALUES, 5);
    report(&format!("{} properties, {} values, 5 boxes each, {n} edits", all.len(), VALUES.len()));
}
