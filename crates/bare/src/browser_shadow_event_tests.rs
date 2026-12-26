//! Events across shadow roots (DOM Standard "dispatch": the path through slots and hosts, `target` and `relatedTarget` for each entry,
//! `composedPath`, focus and `activeElement`). The expected texts of the first group come from Chrome 155 (headless, `Emulation.setFocusEmulationEnabled`):
//! each case is the same JS that ran there. A page without shadow roots keeps its plain path (see `browser_events.rs`).

use crate::browser::*;
use crate::eng_new::Peek;
use crate::eng_new::NewFault as Error;
use crate::js_limits::{EvalLimits, HeapLimits};
use bare_html::tree;

const PAGE: &str = "<!doctype html><html><head></head><body></body></html>";

fn browser() -> Browser {
    Browser::new(tree::parse(PAGE), BrowserLimits::default(), EvalLimits { max_steps: 5_000_000, ..Default::default() }, HeapLimits::default()).expect("browser")
}

fn js(b: &mut Browser, src: &str) -> String {
    match b.run_script(src) {
        Ok(v) => b.it.display(v),
        Err(Error::Throw(v)) if crate::eng_new::is_object(v) => format!("throw:{}:{}", b.it.get_str(v, "name"), b.it.get_str(v, "message")),
        Err(e) => format!("other:{e:?}"),
    }
}

const PRE: &str = r####"
var log = [];
function nm(n) { return n === window ? 'window' : n === document ? 'document' : n.id || n.nodeName; }
function L(label, t) { t.addEventListener(label.type, function (e) { log.push(label.n + (label.cap ? '^' : '') + ':' + nm(e.target) + ':' + e.eventPhase + (label.path ? ':' + e.composedPath().map(nm).join('>') : '') + (label.rel ? ':r=' + (e.relatedTarget ? nm(e.relatedTarget) : 'null') : '')); }, !!label.cap); }
function mk(tag, id, parent) { var e = document.createElement(tag); if (id) e.id = id; if (parent) parent.appendChild(e); return e; }
"####;

/// Run the case `body` (a function body that returns a string) in a fresh page.
fn run(body: &str) -> String {
    let mut b = browser();
    b.set_document_url("http://localhost/p.html").unwrap();
    js(&mut b, &format!("(function () {{ {PRE}\n{body}\n}})()"))
}

#[test]
fn chrome_nested_composed() {
    let body = r####"
var h1 = mk('div','h1',document.body), r1 = h1.attachShadow({mode:'open'}), mid = mk('div','mid',r1), h2 = mk('div','h2',mid), r2 = h2.attachShadow({mode:'open'}), leaf = mk('b','leaf',r2);
[['leaf',leaf],['r2',r2],['h2',h2],['mid',mid],['r1',r1],['h1',h1],['body',document.body],['document',document],['window',window]].forEach(function (p) {
  L({type:'x',n:p[0],path:true}, p[1]); L({type:'x',n:p[0],cap:true}, p[1]); });
var out = [];
[{bubbles:true,composed:true},{bubbles:true,composed:false},{bubbles:false,composed:true},{bubbles:false,composed:false}].forEach(function (init) {
  log = []; var e = new Event('x', init); leaf.dispatchEvent(e);
  out.push(JSON.stringify(init) + ' => ' + log.join(' | ') + ' || after: ' + (e.target ? nm(e.target) : 'null') + ',' + e.eventPhase + ',' + (e.currentTarget === null) + ',' + e.composedPath().length);
});
return out.join('\n');"####;
    assert_eq!(run(body), r####"{"bubbles":true,"composed":true} => window^:h1:1 | document^:h1:1 | body^:h1:1 | h1^:h1:2 | r1^:h2:1 | mid^:h2:1 | h2^:h2:2 | r2^:leaf:1 | leaf^:leaf:2 | leaf:leaf:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | r2:leaf:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | h2:h2:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | mid:h2:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | r1:h2:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | h1:h1:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | body:h1:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | document:h1:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | window:h1:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window || after: h1,0,true,0
{"bubbles":true,"composed":false} => r2^:leaf:1 | leaf^:leaf:2 | leaf:leaf:2:leaf>#document-fragment | r2:leaf:3:leaf>#document-fragment || after: null,0,true,0
{"bubbles":false,"composed":true} => window^:h1:1 | document^:h1:1 | body^:h1:1 | h1^:h1:2 | r1^:h2:1 | mid^:h2:1 | h2^:h2:2 | r2^:leaf:1 | leaf^:leaf:2 | leaf:leaf:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | h2:h2:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window | h1:h1:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window || after: h1,0,true,0
{"bubbles":false,"composed":false} => r2^:leaf:1 | leaf^:leaf:2 | leaf:leaf:2:leaf>#document-fragment || after: null,0,true,0"####);
}

/// The target after the dispatch is the outer host, also when only an inner node had a listener (the standard sets it for each entry).
#[test]
fn the_target_after_dispatch_does_not_show_the_inner_node() {
    let body = r####"
var h = mk('div','h',document.body), r = h.attachShadow({mode:'open'}), leaf = mk('b','leaf',r);
leaf.addEventListener('x', function (e) { if (e.stop) e.stopPropagation(); });
return [{bubbles:true,composed:true}, {composed:true}].map(function (init) {
  return [false, true].map(function (stop) { var e = new Event('x', init); e.stop = stop; leaf.dispatchEvent(e); return nm(e.target); }).join();
}).join('|');"####;
    assert_eq!(run(body), "h,h|h,h");
}

#[test]
fn chrome_closed_path() {
    let body = r####"
var h1 = mk('div','h1',document.body), r1 = h1.attachShadow({mode:'closed'}), mid = mk('div','mid',r1), h2 = mk('div','h2',mid), r2 = h2.attachShadow({mode:'open'}), leaf = mk('b','leaf',r2);
[['leaf',leaf],['r2',r2],['h2',h2],['mid',mid],['r1',r1],['h1',h1],['body',document.body],['document',document],['window',window]].forEach(function (p) {
  L({type:'x',n:p[0],path:true}, p[1]); });
var e = new Event('x', {bubbles:true,composed:true}); leaf.dispatchEvent(e);
var a = log.join('\n');
log = []; var h2b = document.createElement('div'); var r1b;
var ha = mk('div','ha',document.body), ra = ha.attachShadow({mode:'open'}), hb = mk('div','hb',ra), rb = hb.attachShadow({mode:'closed'}), lb = mk('b','lb',rb);
[['lb',lb],['rb',rb],['hb',hb],['ra',ra],['ha',ha],['document',document]].forEach(function (p) { L({type:'y',n:p[0],path:true}, p[1]); });
lb.dispatchEvent(new Event('y', {bubbles:true,composed:true}));
return a + '\n--\n' + log.join('\n');"####;
    assert_eq!(run(body), r####"leaf:leaf:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window
r2:leaf:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window
h2:h2:2:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window
mid:h2:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window
r1:h2:3:leaf>#document-fragment>h2>mid>#document-fragment>h1>BODY>HTML>document>window
h1:h1:2:h1>BODY>HTML>document>window
body:h1:3:h1>BODY>HTML>document>window
document:h1:3:h1>BODY>HTML>document>window
window:h1:3:h1>BODY>HTML>document>window
--
lb:lb:2:lb>#document-fragment>hb>#document-fragment>ha>BODY>HTML>document>window
rb:lb:3:lb>#document-fragment>hb>#document-fragment>ha>BODY>HTML>document>window
hb:hb:2:hb>#document-fragment>ha>BODY>HTML>document>window
ra:hb:3:hb>#document-fragment>ha>BODY>HTML>document>window
ha:ha:2:hb>#document-fragment>ha>BODY>HTML>document>window
document:ha:3:hb>#document-fragment>ha>BODY>HTML>document>window"####);
}

#[test]
fn chrome_slots() {
    let body = r####"
var h = mk('div','h',document.body), r = h.attachShadow({mode:'open'}), wrap = mk('div','wrap',r), s = mk('slot','s',wrap); s.setAttribute('name','a');
var s2 = mk('slot','s2',wrap);
var c1 = mk('b','c1',h); c1.setAttribute('slot','a'); var c2 = mk('i','c2',h); var inner = mk('u','inner',c1);
[['inner',inner],['c1',c1],['c2',c2],['s',s],['s2',s2],['wrap',wrap],['r',r],['h',h],['body',document.body],['document',document]].forEach(function (p) { L({type:'x',n:p[0],path:true}, p[1]); });
inner.dispatchEvent(new Event('x', {bubbles:true,composed:false}));
var a = log.join('\n'); log = [];
c2.dispatchEvent(new Event('x', {bubbles:true,composed:true}));
var b = log.join('\n'); log = [];
// closed root with a slot
var h3 = mk('div','h3',document.body), r3 = h3.attachShadow({mode:'closed'}), s3 = mk('slot','s3',r3), c3 = mk('b','c3',h3);
[['c3',c3],['s3',s3],['r3',r3],['h3',h3],['document',document]].forEach(function (p) { L({type:'z',n:p[0],path:true}, p[1]); });
c3.dispatchEvent(new Event('z', {bubbles:true,composed:true}));
return a + '\n--\n' + b + '\n--\n' + log.join('\n');"####;
    assert_eq!(run(body), r####"inner:inner:2:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
c1:inner:3:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
s:inner:3:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
wrap:inner:3:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
r:inner:3:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
h:inner:3:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
body:inner:3:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
document:inner:3:inner>c1>s>wrap>#document-fragment>h>BODY>HTML>document>window
--
c2:c2:2:c2>s2>wrap>#document-fragment>h>BODY>HTML>document>window
s2:c2:3:c2>s2>wrap>#document-fragment>h>BODY>HTML>document>window
wrap:c2:3:c2>s2>wrap>#document-fragment>h>BODY>HTML>document>window
r:c2:3:c2>s2>wrap>#document-fragment>h>BODY>HTML>document>window
h:c2:3:c2>s2>wrap>#document-fragment>h>BODY>HTML>document>window
body:c2:3:c2>s2>wrap>#document-fragment>h>BODY>HTML>document>window
document:c2:3:c2>s2>wrap>#document-fragment>h>BODY>HTML>document>window
--
c3:c3:2:c3>h3>BODY>HTML>document>window
s3:c3:3:c3>s3>#document-fragment>h3>BODY>HTML>document>window
r3:c3:3:c3>s3>#document-fragment>h3>BODY>HTML>document>window
h3:c3:3:c3>h3>BODY>HTML>document>window
document:c3:3:c3>h3>BODY>HTML>document>window"####);
}

#[test]
fn chrome_related() {
    let body = r####"
var out = [];
var h = mk('div','h',document.body), r = h.attachShadow({mode:'open'}), inb = mk('button','inb',r), other = mk('button','other',document.body);
[['inb',inb],['r',r],['h',h],['other',other],['body',document.body],['document',document],['window',window]].forEach(function (p) { L({type:'focusout',n:p[0],rel:true}, p[1]); L({type:'focusout',n:p[0],rel:true,cap:true}, p[1]); });
function run(label, target, rel, init) { log = []; var e = new FocusEvent('focusout', Object.assign({bubbles:true,composed:true,relatedTarget:rel}, init||{})); target.dispatchEvent(e);
  out.push(label + ' => ' + log.join(' | ') + ' || after rel=' + (e.relatedTarget ? nm(e.relatedTarget) : 'null') + ' target=' + (e.target ? nm(e.target) : 'null')); }
run('in->other', inb, other);
run('other->in', other, inb);
run('h->in', h, inb);
run('in->h', inb, h);
run('in->in', inb, inb);
run('h->h', h, h);
run('in->null', inb, null);
run('other->null', other, null);
run('in->other nc', inb, other, {composed:false});
return out.join('\n');"####;
    assert_eq!(run(body), r####"in->other => window^:h:1:r=other | document^:h:1:r=other | body^:h:1:r=other | h^:h:2:r=other | r^:inb:1:r=other | inb^:inb:2:r=other | inb:inb:2:r=other | r:inb:3:r=other | h:h:2:r=other | body:h:3:r=other | document:h:3:r=other | window:h:3:r=other || after rel=other target=h
other->in => window^:other:1:r=h | document^:other:1:r=h | body^:other:1:r=h | other^:other:2:r=h | other:other:2:r=h | body:other:3:r=h | document:other:3:r=h | window:other:3:r=h || after rel=h target=other
h->in =>  || after rel=inb target=null
in->h => r^:inb:1:r=h | inb^:inb:2:r=h | inb:inb:2:r=h | r:inb:3:r=h || after rel=null target=null
in->in => r^:inb:1:r=inb | inb^:inb:2:r=inb | inb:inb:2:r=inb | r:inb:3:r=inb || after rel=null target=null
h->h => window^:h:1:r=h | document^:h:1:r=h | body^:h:1:r=h | h^:h:2:r=h | h:h:2:r=h | body:h:3:r=h | document:h:3:r=h | window:h:3:r=h || after rel=h target=h
in->null => window^:h:1:r=null | document^:h:1:r=null | body^:h:1:r=null | h^:h:2:r=null | r^:inb:1:r=null | inb^:inb:2:r=null | inb:inb:2:r=null | r:inb:3:r=null | h:h:2:r=null | body:h:3:r=null | document:h:3:r=null | window:h:3:r=null || after rel=null target=h
other->null => window^:other:1:r=null | document^:other:1:r=null | body^:other:1:r=null | other^:other:2:r=null | other:other:2:r=null | body:other:3:r=null | document:other:3:r=null | window:other:3:r=null || after rel=null target=other
in->other nc => r^:inb:1:r=other | inb^:inb:2:r=other | inb:inb:2:r=other | r:inb:3:r=other || after rel=null target=null"####);
}

#[test]
fn chrome_stop() {
    let body = r####"
var h = mk('div','h',document.body), r = h.attachShadow({mode:'open'}), leaf = mk('b','leaf',r), out = [];
['leaf','r','h','body','document','window'].forEach(function (n) { var t = {leaf:leaf,r:r,h:h,body:document.body,document:document,window:window}[n]; L({type:'x',n:n}, t); L({type:'x',n:n,cap:true}, t); });
function run(label, where, init, cap) { log = []; var t = {leaf:leaf,r:r,h:h,body:document.body,document:document}[where]; var f = function (e) { e.stopPropagation(); }; t.addEventListener('x', f, !!cap);
  leaf.dispatchEvent(new Event('x', init)); t.removeEventListener('x', f, !!cap); out.push(label + ' => ' + log.join(' | ')); }
run('stop at host bubble', 'h', {bubbles:true,composed:true});
run('stop at host capture', 'h', {bubbles:true,composed:true}, true);
run('stop at root bubble nc', 'r', {bubbles:true});
run('stop at root bubble c', 'r', {bubbles:true,composed:true});
run('stop at doc capture', 'document', {bubbles:true,composed:true}, true);
return out.join('\n');"####;
    assert_eq!(run(body), r####"stop at host bubble => window^:h:1 | document^:h:1 | body^:h:1 | h^:h:2 | r^:leaf:1 | leaf^:leaf:2 | leaf:leaf:2 | r:leaf:3 | h:h:2
stop at host capture => window^:h:1 | document^:h:1 | body^:h:1 | h^:h:2
stop at root bubble nc => r^:leaf:1 | leaf^:leaf:2 | leaf:leaf:2 | r:leaf:3
stop at root bubble c => window^:h:1 | document^:h:1 | body^:h:1 | h^:h:2 | r^:leaf:1 | leaf^:leaf:2 | leaf:leaf:2 | r:leaf:3
stop at doc capture => window^:h:1 | document^:h:1"####);
}

#[test]
fn chrome_cancel_and_misc() {
    let body = r####"
var h = mk('div','h',document.body), r = h.attachShadow({mode:'open'}), leaf = mk('b','leaf',r), out = [];
h.addEventListener('x', function (e) { e.preventDefault(); out.push('host cancels ' + e.defaultPrevented + ' ' + (e.target === h) + ' ' + (e.currentTarget === h)); });
var e = new CustomEvent('x', {bubbles:true,composed:true,cancelable:true,detail:7}); out.push(String(leaf.dispatchEvent(e)));
out.push(nm(e.target) + ' ' + nm(e.srcElement));
var again = leaf.dispatchEvent(e); out.push('again ' + again);
// event re-dispatch from outside: target retarget stays
document.body.addEventListener('y', function (e) { out.push('body y ' + nm(e.target) + ' ' + e.composed); });
leaf.dispatchEvent(new Event('y', {bubbles:true, composed:true}));
return out.join('\n');"####;
    assert_eq!(run(body), r####"host cancels true true true
false
h h
host cancels true true true
again false
body y h true"####);
}

#[test]
fn chrome_click_default() {
    let body = r####"
var h = mk('div','h',document.body), r = h.attachShadow({mode:'open'}), out = [];
var cb = mk('input','cb',r); cb.type = 'checkbox';
var btn = mk('button','btn',r); var span = mk('span','sp',btn);
var form = mk('form','f',r); var sub = mk('button','sub',form); var fi = mk('input','fi',form);
['click'].forEach(function (t) { ['cb','btn','sub','f','r','h','document'].forEach(function (n) { var x = {cb:cb,btn:btn,sub:sub,f:form,r:r,h:h,document:document}[n]; x.addEventListener(t, function (e) { log.push(t + '@' + n + ':' + nm(e.target) + ':' + e.eventPhase); }); }); });
form.addEventListener('submit', function (e) { e.preventDefault(); });
cb.click(); out.push('cb ' + cb.checked + ' => ' + log.join(' | ')); log = [];
span.click(); out.push('span in btn => ' + log.join(' | ')); log = [];
sub.click(); out.push('submit btn => ' + log.join(' | '));
return out.join('\n');"####;
    assert_eq!(run(body), r####"cb true => click@cb:cb:2 | click@r:cb:3 | click@h:h:2 | click@document:h:3
span in btn => click@btn:sp:3 | click@r:sp:3 | click@h:h:2 | click@document:h:3
submit btn => click@sub:sub:2 | click@f:sub:3 | click@r:sub:3 | click@h:h:2 | click@document:h:3"####);
}

#[test]
fn chrome_focus() {
    let body = r####"
var h = mk('div','h',document.body), r = h.attachShadow({mode:'open'}), out = [];
var b1 = mk('button','b1',r), b2 = mk('button','b2',r), outer = mk('button','outer',document.body);
var h2 = mk('div','h2',r), r2 = h2.attachShadow({mode:'open'}), b3 = mk('button','b3',r2);
['focus','focusin','blur','focusout'].forEach(function (t) { [['b1',b1],['b2',b2],['b3',b3],['outer',outer],['r',r],['r2',r2],['h',h],['h2',h2],['document',document],['window',window]].forEach(function (p) {
  p[1].addEventListener(t, function (e) { log.push(t + '@' + p[0] + ':' + nm(e.target) + ':' + e.eventPhase + ':' + (e.relatedTarget ? nm(e.relatedTarget) : 'null') + ':' + e.composed); }, p[0] === 'window'); }); });
function st() { return 'active=' + nm(document.activeElement) + ',r=' + (r.activeElement ? nm(r.activeElement) : 'null') + ',r2=' + (r2.activeElement ? nm(r2.activeElement) : 'null'); }
b1.focus(); out.push('b1: ' + log.join(' | ') + ' ' + st()); log = [];
b2.focus(); out.push('b2: ' + log.join(' | ') + ' ' + st()); log = [];
b3.focus(); out.push('b3: ' + log.join(' | ') + ' ' + st()); log = [];
outer.focus(); out.push('outer: ' + log.join(' | ') + ' ' + st()); log = [];
b1.focus(); log = []; b1.blur(); out.push('blur b1: ' + log.join(' | ') + ' ' + st());
return out.join('\n');"####;
    assert_eq!(run(body), r####"b1: focus@window:h:1:null:true | focus@b1:b1:2:null:true | focus@h:h:2:null:true | focusin@window:h:1:null:true | focusin@b1:b1:2:null:true | focusin@r:b1:3:null:true | focusin@h:h:2:null:true | focusin@document:h:3:null:true active=h,r=b1,r2=null
b2: blur@b1:b1:2:b2:true | focusout@b1:b1:2:b2:true | focusout@r:b1:3:b2:true | focus@b2:b2:2:b1:true | focusin@b2:b2:2:b1:true | focusin@r:b2:3:b1:true active=h,r=b2,r2=null
b3: blur@b2:b2:2:h2:true | focusout@b2:b2:2:h2:true | focusout@r:b2:3:h2:true | focus@b3:b3:2:b2:true | focus@h2:h2:2:b2:true | focusin@b3:b3:2:b2:true | focusin@r2:b3:3:b2:true | focusin@h2:h2:2:b2:true | focusin@r:h2:3:b2:true active=h,r=h2,r2=b3
outer: blur@window:h:1:outer:true | blur@b3:b3:2:outer:true | blur@h2:h2:2:outer:true | blur@h:h:2:outer:true | focusout@window:h:1:outer:true | focusout@b3:b3:2:outer:true | focusout@r2:b3:3:outer:true | focusout@h2:h2:2:outer:true | focusout@r:h2:3:outer:true | focusout@h:h:2:outer:true | focusout@document:h:3:outer:true | focus@window:outer:1:h:true | focus@outer:outer:2:h:true | focusin@window:outer:1:h:true | focusin@outer:outer:2:h:true | focusin@document:outer:3:h:true active=outer,r=null,r2=null
blur b1: blur@window:h:1:null:true | blur@b1:b1:2:null:true | blur@h:h:2:null:true | focusout@window:h:1:null:true | focusout@b1:b1:2:null:true | focusout@r:b1:3:null:true | focusout@h:h:2:null:true | focusout@document:h:3:null:true active=BODY,r=null,r2=null"####);
}

// ------------------------------------------------------------------------------------------ real input

const SHADOW_PAGE: &str = include_str!("../../../tools/fixtures/ui/shadow.html");
const SHADOW_STEPS: &str = include_str!("../../../tools/fixtures/ui/shadow-steps.txt");
const SHADOW_CHROME: &str = include_str!("../../../tools/fixtures/ui/chrome-shadow.txt");

/// The window input on elements inside shadow trees logs what Chrome 155 logged (`tools/ui/chrome_drive.mjs shadow-steps.txt shadow.html`).
#[test]
fn drive_input_in_shadow_trees_matches_chrome() {
    crate::browser_drive_tests::big(|| crate::browser_drive_tests::compare(SHADOW_PAGE, SHADOW_STEPS, SHADOW_CHROME));
}
