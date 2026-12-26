//! `getElementById` and `#id` queries give the same answers on a small page (a walk) and on a large one (the id index).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap()
}

const BODY: &str = "<div id=a class=x><span id=dup>1</span></div><div id=dup>2</div><template id=t><b id=inner></b></template><svg><rect id=r></rect></svg><div id=host></div><p id=''></p>";

/// Runs `src` on the page with `pad` filler elements and gives its display text.
fn run(pad: usize, src: &str) -> String {
    let html = format!("<!doctype html><html><body>{BODY}{}</body></html>", "<i></i>".repeat(pad));
    let doc = tree::parse(&html);
    let mut b = Browser::new(doc, BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser");
    // Three lookups walk; the index is built at the next one.
    let src = if pad > 0 { format!("for (let i = 0; i < 4; i++) document.getElementById('a'); {src}") } else { src.to_string() };
    match b.run_script(&src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) => format!("throw:{}", b.it.display(v)),
        Err(e) => format!("other:{e:?}"),
    }
}

/// The answer on the small page must be `want`, and the large page must give the same.
fn same(src: &str, want: &str) {
    let src = src.to_string();
    let want = want.to_string();
    big(move || {
        assert_eq!(run(0, &src), want, "walk: {src}");
        assert_eq!(run(700, &src), want, "index: {src}");
    });
}

#[test]
fn the_first_duplicate_wins_also_after_changes() {
    same("const g = () => document.getElementById('dup'); const a = g(); const first = a.tagName; a.remove(); const second = g().tagName; const n = document.createElement('em'); n.id = 'dup'; document.body.insertBefore(n, document.body.firstChild); [first, second, g().tagName, document.querySelectorAll('#dup').length].join()", "SPAN,DIV,EM,2");
}

#[test]
fn ids_that_change_move_in_the_index() {
    same("const g = (i) => document.getElementById(i); const a = g('a'); a.id = 'b'; const r = [g('a'), g('b') === a]; a.removeAttribute('id'); r.push(g('b')); a.setAttribute('id', 'c'); r.push(g('c') === a); r.join()", ",true,,true");
}

#[test]
fn detached_trees_and_fragments_are_not_in_the_document() {
    same("const d = document.createElement('div'); d.innerHTML = '<p id=q></p>'; const f = document.createDocumentFragment(); const s = document.createElement('i'); s.id = 'fq'; f.appendChild(s); [document.getElementById('q'), f.getElementById('fq') === s, f.getElementById('q'), d.querySelector('#q').tagName].join(); ", ",true,,P");
}

#[test]
fn a_tree_that_joins_and_leaves() {
    same("const d = document.createElement('div'); d.innerHTML = '<p id=q></p>'; const r = [document.getElementById('q')]; document.body.appendChild(d); r.push(document.getElementById('q').tagName); d.remove(); r.push(document.getElementById('q')); r.join()", ",P,");
}

#[test]
fn shadow_trees_and_templates() {
    same("const h = document.getElementById('host'); const sr = h.attachShadow({mode: 'open'}); sr.innerHTML = '<u id=s></u>'; const t = document.getElementById('t'); [document.getElementById('s'), sr.getElementById('s').tagName, document.getElementById('inner'), t.content.getElementById('inner').tagName, t.content.querySelector('#inner').tagName].join()", ",U,,B,B");
}

#[test]
fn scoped_queries_skip_the_scope_and_outside() {
    same("const a = document.getElementById('a'); [a.querySelector('#a'), a.querySelector('#dup').tagName, a.querySelectorAll('#dup').length, document.querySelectorAll('#dup').length, a.querySelector('#nope')].join()", ",SPAN,1,2,");
}

#[test]
fn empty_and_foreign_ids() {
    same("[document.getElementById(''), document.getElementById('r').tagName, document.querySelector('#r').tagName].join()", ",rect,rect");
}

#[test]
fn clone_adopt_and_inner_html() {
    same("const a = document.getElementById('a'); const c = a.cloneNode(true); document.body.appendChild(c); const r = [document.querySelectorAll('#a').length]; c.remove(); const h = document.getElementById('host'); h.innerHTML = '<b id=n1></b><b id=n2></b>'; r.push(document.getElementById('n2').tagName); h.innerHTML = ''; r.push(document.getElementById('n2')); const o = document.implementation.createHTMLDocument('x'); o.body.innerHTML = '<s id=o1></s>'; const adopted = document.adoptNode(o.getElementById('o1')); document.body.appendChild(adopted); r.push(document.getElementById('o1').tagName, o.getElementById('o1')); r.join()", "2,B,,S,");
}

#[test]
fn many_lookups_and_edits_agree() {
    same("const u = document.body; let s = 0; for (let i = 0; i < 300; i++) { const e = document.createElement('li'); e.id = 'k' + i; u.appendChild(e); if (document.getElementById('k' + i) !== e) throw new Error('miss ' + i); if (i % 3 == 0) { e.remove(); if (document.getElementById('k' + i) !== null) throw new Error('stale ' + i); s++; } } [s, document.querySelector('#k1').id, document.querySelectorAll('#k299').length].join()", "100,k1,1");
}
