//! `document.fonts` (`FontFaceSet`), on the real face set of the page.
//!
//! The Rust side is the host function `host(op, ...)` below and the link in `fonts_link.rs`. The promises, the events and the objects are in
//! the script source, which runs only after a font API name is read (`browser_basics.rs`). Private weak maps provide brands.
//!
//! `document.fonts` lists the faces of the `@font-face` rules in sheet order, then the faces that a script added. Native Set storage keeps
//! the order and gives live iteration. The rule faces are objects that this source makes and keeps while their rule stays (`reconcile`).
//!
//! The order of the events and the promises is the one of Chrome 159 (probe pages in `docs/internal/progress/2026-12-27-document-fonts.md`):
//! - A face that starts to load makes `status` `loading` and queues `loading` (with no faces, as Chrome does) and a new `ready` promise.
//! - When no face loads and a layout has seen the faces (`Link::settled`) and the document has loaded, the batch ends: `status` is
//!   `loaded`, then `loadingdone` (the faces that loaded), `loadingerror` (the faces that failed), then `ready` resolves.
//! - `ready` also waits for the `load` event of the document. A page with no font resolves it after `load`.
//! The page wakes this code (`Task::Fonts`) when a face moved or a layout saw the set, and the page makes the frames that this needs.
use crate::browser::*;
use crate::browser_scoped::*;
use crate::eng::{Eng, Fault, Ops};
use crate::fonts_link::{Link, Src};
use bare_js_api::{Args, HostFn, Local};
use std::cell::RefCell;
use std::rc::Rc;

/// What the `Dom` keeps for the font API.
#[derive(Default)]
pub(crate) struct FontsDom {
    pub(crate) link: Rc<Link>,
    /// The function of the script source that settles what moved. The engine roots it.
    wake: RefCell<Option<bare_js_api::Persistent>>,
}

#[cold]
pub(crate) fn define<E: Eng>(d: &Dom<E>, it: &mut E::Vm) -> R<E, ()> {
    let key = d.key(it, "fonts")?;
    if it.h_peek_own(d.p().document, key)?.is_some() {
        return Ok(());
    }
    d.fonts.link.watch.set(true);
    let source = format!("{}{}", crate::browser_fontface::SOURCE, SOURCE);
    let s = it.h_intern(&source)?;
    let factory = it.eval_global_o(E::str_raw(s))?;
    let host = d.add_fn_s_obj(it, host, "host", 1, HostFn::Method)?;
    it.call_o(factory, E::undef(), &[E::obj_raw(host)])?;
    Ok(())
}

impl<E: Eng> Dom<E> {
    /// Queue the settling of the script side (`Task::Fonts`). At most one is queued.
    pub(crate) fn fonts_wake(&self) {
        let l = &self.fonts.link;
        if l.watch.get() && !l.wake_queued.replace(true) {
            let _ = self.schedule(self.now_ms(), crate::browser_scheduler::Task::Fonts);
        }
    }

    /// Run the settling function of the script source.
    pub(crate) fn fonts_task(&self, it: &mut E::Vm) -> R<E, ()> {
        self.fonts.link.wake_queued.set(false);
        let Some(f) = self.fonts.wake.borrow().as_ref().map(|p| it.persistent_value(p)) else { return Ok(()) };
        let this = E::obj_raw(*self.global.get().expect("installed"));
        match it.call_o(f, this, &[]) {
            Ok(_) => {}
            Err(Fault::Throw(v)) => self.report(it, v, "fonts", Target::Window),
            Err(e) => return Err(e),
        }
        it.host_checkpoint().map(|_| ())
    }

    /// The faces that text asked for in a layout that a script made (`offsetWidth` and others): they start to load.
    pub(crate) fn fonts_asked(&self, faces: &[u16]) {
        let l = &self.fonts.link;
        if !faces.is_empty() && l.attached.get() && l.ask(faces) {
            self.fonts_wake();
        }
    }
}

/// The rules of the document as the sheets are now, put in the face set. Gives the epoch of the rule faces.
fn sync<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>) -> Res<'s, u32> {
    let rules = old::<E, _>(s, |it| d.font_rules_now(it))?;
    if let Some(r) = rules {
        d.fonts.link.sync_rules(&r);
    }
    Ok(d.fonts.link.epoch.get())
}

/// The rule faces for the script source: faces end with `\u{2}`, the fields (family, signature) with `\u{1}`. The descriptors come by `describe`.
fn rules_text(link: &Link) -> String {
    link.rule_faces().iter().map(|f| format!("{}\u{1}{f:?}", f.family)).collect::<Vec<_>>().join("\u{2}")
}

fn csv(k: &[i32]) -> String {
    k.iter().map(i32::to_string).collect::<Vec<_>>().join(",")
}

/// The one host function of the font API: `host(op, a, b, c)`. The ops are the cases of the `match`.
fn host<'s, E: Eng>(d: &Dom<E>, s: &mut Sc<'s, E>, _: Local<'s>, a: Args<'s>) -> Res<'s, Local<'s>> {
    let op = d.arg_str_s(s, a, 0)?;
    let link = d.fonts.link.clone();
    let key = |s: &mut Sc<'s, E>| -> Res<'s, i32> {
        let v = d.arg_str_s(s, a, 1)?;
        Ok(v.parse().unwrap_or(0))
    };
    match op.as_str() {
        // 0 for no document, 1 for a document that is not the page's, 2 for the document of the page.
        "kind" => {
            let v = arg_s::<E>(s, a, 1);
            let n = match d.node_of_s(s, v) {
                Some(n) if matches!(d.doc.borrow().data(n), bare_html::dom::NodeData::Document) => 1 + (n == d.doc.borrow().root()) as u8,
                _ => 0,
            };
            Ok(s.number(f64::from(n)))
        }
        "epoch" => {
            let e = sync(d, s)?;
            Ok(s.number(f64::from(e)))
        }
        "rules" => s.string(&rules_text(&link)),
        "describe" => {
            let (k, name) = (key(s)?, d.arg_str_s(s, a, 2)?);
            s.string(&link.describe(k, &name))
        }
        "make" => {
            let family = d.arg_str_s(s, a, 1)?;
            let v = arg_s::<E>(s, a, 2);
            let bytes = match raw_arg::<E>(s, a, 2) {
                Some(raw) => old::<E, _>(s, |it| Ok(it.bytes_of(raw).map(<[u8]>::to_vec)))?,
                None => None,
            };
            let k = match bytes {
                Some(b) => link.make(&family, Src::Bytes(&b)),
                None => {
                    let text = d.string_arg_s(s, v)?;
                    link.make(&family, Src::Text(&text))
                }
            };
            Ok(s.number(f64::from(k)))
        }
        "set" => {
            let (k, name, value) = (key(s)?, d.arg_str_s(s, a, 2)?, d.arg_str_s(s, a, 3)?);
            Ok(s.boolean(link.set_descriptor(k, &name, &value)))
        }
        "extra" => {
            let (name, value) = (d.arg_str_s(s, a, 1)?, d.arg_str_s(s, a, 2)?);
            Ok(s.boolean(bare_css::font_face::extra_ok(&name, &value)))
        }
        "fail" => {
            link.fail(key(s)?);
            Ok(s.undefined())
        }
        "status" => {
            let k = key(s)?;
            Ok(s.number(f64::from(link.status(k))))
        }
        "load" => {
            link.load(key(s)?);
            Ok(s.undefined())
        }
        "member" => {
            let (k, on) = (key(s)?, d.arg_str_s(s, a, 2)? == "1");
            link.member(k, on);
            Ok(s.undefined())
        }
        "match" => {
            let (font, text) = (d.arg_str_s(s, a, 1)?, d.arg_str_s(s, a, 2)?);
            // `x` is a font that does not parse.
            s.string(&link.matching(&font, &text).map_or("x".into(), |k| csv(&k)))
        }
        // The keys that load now, the keys that began since the last call, and whether the set is settled.
        "state" => s.string(&format!("{}|{}|{}", csv(&link.loading()), csv(&link.take_began()), u8::from(link.settled()))),
        "busy" => Ok(s.boolean(!link.loading().is_empty())),
        "wake" => {
            d.fonts_wake();
            Ok(s.undefined())
        }
        "onwake" => {
            let f = arg_s::<E>(s, a, 1);
            *d.fonts.wake.borrow_mut() = Some(s.persist(f));
            Ok(s.undefined())
        }
        _ => Ok(s.undefined()),
    }
}

const SOURCE: &str = r#"
const sets = new WeakMap();
const add = Function.prototype.call.bind(Set.prototype.add);
const remove = Function.prototype.call.bind(Set.prototype.delete);
const has = Function.prototype.call.bind(Set.prototype.has);
const clear = Function.prototype.call.bind(Set.prototype.clear);
const each = Function.prototype.call.bind(Set.prototype.forEach);
const size = Function.prototype.call.bind(Object.getOwnPropertyDescriptor(Set.prototype,'size').get);
const values = Function.prototype.call.bind(Set.prototype.values);
const entries = Function.prototype.call.bind(Set.prototype.entries);
const listen = Function.prototype.call.bind(EventTarget.prototype.addEventListener);
const documents = new WeakMap();
const frozen = Object.freeze;
let main = null;
const ruleObjs = [];
let epoch = -1;
function set(value) {
    if (!weakHas(sets,value)) throw new TypeError('Expected a FontFaceSet');
    return weakGet(sets,value);
}
class FontFaceSetLoadEvent extends Event {
    constructor(type, init) {
        super(type, init);
        const list = frozen(init && init.fontfaces ? Array.from(init.fontfaces) : []);
        Object.defineProperty(this, 'fontfaces', {value:list,enumerable:true,configurable:true});
    }
}
Object.defineProperty(globalThis, 'FontFaceSetLoadEvent', {value:FontFaceSetLoadEvent,writable:true,configurable:true});
function keyList(text) { return text === '' ? [] : text.split(',').map(Number); }
// The face object of a key: the rule faces that `reconcile` made, or the face of a script.
function objOf(key) {
    if (key >= 0) reconcile();
    return mapGet(byKey,key);
}
// Make the rule faces match the rules now. A face whose rule is the same keeps its object. The rule faces come first in the order of the set.
function reconcile() {
    if (!main) return;
    const e = host('epoch');
    if (e === epoch) return;
    epoch = e;
    const text = host('rules');
    const list = text === '' ? [] : text.split('\u0002').map(function(t) { const f = t.split('\u0001'); return {family:f[0],sig:f[1]}; });
    const old = ruleObjs.slice();
    ruleObjs.length = 0;
    list.forEach(function(d, key) {
        let i = old.findIndex(function(o) { return weakGet(faces,o).sig === d.sig; });
        let obj;
        if (i >= 0) { obj = old[i]; old.splice(i,1); const rec = weakGet(faces,obj); rec.key = key; }
        else {
            obj = Object.create(FontFace.prototype);
            const rec = record(obj, key, d.family, true);
            rec.sig = d.sig;
        }
        mapSet(byKey,key,obj);
        ruleObjs.push(obj);
    });
    // A rule that went: its object stays as it was, no longer in the set (its key is not a rule face now).
    for (const o of old) weakGet(faces,o).key = -1000000;
    const s = main, scripts = [];
    each(s.members,function(v) { if (!weakGet(faces,v).rule) scripts.push(v); });
    clear(s.members);
    for (const o of ruleObjs) add(s.members,o);
    for (const o of scripts) add(s.members,o);
}
// Put the faces that began to load in the batch of the set. Gives the parts of the state of the link.
function gather(s) {
    reconcile();
    const parts = host('state').split('|');
    for (const key of keyList(parts[0]).concat(keyList(parts[1]))) {
        const obj = objOf(key);
        // A face that is not in the set loads on its own, as in Chrome.
        if (!obj || !has(s.members,obj)) continue;
        const rec = weakGet(faces,obj);
        if (!s.batch.includes(rec)) s.batch.push(rec);
    }
    for (const rec of s.batch) sync(rec);
    return parts;
}
// A batch begins when a face begins to load: `status` is `loading` and `ready` is a new promise at once. The event comes later.
function touch(s) {
    if (!s.main) return;
    gather(s);
    if (!s.loading && s.batch.some(function(r) { return r.status === 'loading'; })) {
        s.loading = true;
        s.announce = true;
        if (s.done) { s.done = false; s.ready = new Promise(function(res) { s.open = res; }); s.ready.catch(function() {}); }
    }
}
// Settle what moved: the promises, the status, the events and `ready`.
function refresh() {
    for (let i = started.length - 1; i >= 0; i--) if (sync(started[i]) !== 'loading') started.splice(i,1);
    if (!main) return;
    const s = main;
    touch(s);
    const parts = host('state').split('|');
    if (s.announce) { s.announce = false; fire(s, 'loading', []); }
    const ended = s.batch.every(function(r) { return r.status === 'loaded' || r.status === 'error'; });
    if (!ended || parts[2] !== '1' || !s.loadFired) { s.ending = false; return; }
    if (s.loading) {
        // The promises of the faces settled in this task: the events come in the next one, after what those promises ran.
        if (!s.ending) { s.ending = true; host('wake'); return; }
        s.ending = false;
        s.loading = false;
        const ok = s.batch.filter(function(r) { return r.status === 'loaded'; }).map(function(r) { return r.obj; });
        const bad = s.batch.filter(function(r) { return r.status === 'error'; }).map(function(r) { return r.obj; });
        s.batch.length = 0;
        // As in Chrome: `loadingdone` comes for every batch, with no faces when all failed.
        fire(s, 'loadingdone', ok);
        if (bad.length) fire(s, 'loadingerror', bad);
    }
    if (!s.done) { s.done = true; s.open(s.owner); }
}
function fire(s, type, list) {
    const e = new FontFaceSetLoadEvent(type, {fontfaces:list});
    s.owner.dispatchEvent(e);
}
function query(font, text) {
    font = '' + font;
    text = text === undefined ? ' ' : '' + text;
    reconcile();
    const found = host('match', font, text);
    if (found === 'x') throw new DOMException('Failed to parse the font \'' + font + '\'.', 'SyntaxError');
    return keyList(found).map(objOf).filter(Boolean);
}
class FontFaceSet extends EventTarget {
    constructor() {
        super();
        const members = new Set();
        const s = {members:members,handlers:{},owner:this,batch:[],loading:false,done:false,loadFired:false,main:false};
        s.ready = new Promise(function(res) { s.open = res; });
        s.ready.catch(function() {});
        weakSet(sets,this,s);
    }
    get size() { const s=set(this); if (s.main) reconcile(); return size(s.members); }
    get status() { const s=set(this); touch(s); return s.loading ? 'loading' : 'loaded'; }
    get ready() { const s=set(this); touch(s); return s.ready; }
    add(value) {
        const s=set(this), rec=face(value);
        if (has(s.members,value)) return this;
        // A rule face belongs to the set of its document.
        if (rec.rule) throw new DOMException('The font face is connected to a CSS rule.', 'InvalidModificationError');
        add(s.members,value);
        if (s.main) { host('member', rec.key, 1); host('wake'); }
        return this;
    }
    delete(value) {
        const s=set(this), rec=face(value);
        if (rec.rule) return false;
        if (!remove(s.members,value)) return false;
        if (s.main) { host('member', rec.key, 0); host('wake'); }
        return true;
    }
    has(value) { const s=set(this);face(value);if (s.main) reconcile();return has(s.members,value); }
    clear() {
        const s=set(this), gone=[];
        each(s.members,function(v) { if (!weakGet(faces,v).rule) gone.push(v); });
        for (const v of gone) { remove(s.members,v); if (s.main) host('member', weakGet(faces,v).key, 0); }
        if (gone.length && s.main) host('wake');
    }
    values() { const s=set(this); if (s.main) reconcile(); return values(s.members); }
    entries() { const s=set(this); if (s.main) reconcile(); return entries(s.members); }
    forEach(callback, thisArg) {
        const s=set(this), owner=this;
        if (typeof callback !== 'function') throw new TypeError('Expected callback');
        if (s.main) reconcile();
        each(s.members,function(value) { invoke(callback,thisArg,[value,value,owner]); });
    }
    load(font, text) {
        const s=set(this);
        try {
            if (!arguments.length) throw new TypeError('load requires font');
            const list = query(font,text);
            for (const obj of list) { const rec=face(obj); if (sync(rec) === 'unloaded') { host('load', rec.key); sync(rec); } }
            touch(s);
            if (s.main) host('wake');
            return Promise.all(list.map(function(obj) { return face(obj).loaded.then(function() { return obj; }); }));
        } catch (error) { return reject(error); }
    }
    check(font, text) {
        const s=set(this);
        if (!arguments.length) throw new TypeError('check requires font');
        return query(font,text).every(function(obj) { const st = sync(face(obj)); return st === 'loaded' || st === 'error'; });
    }
}
for (const key of ['keys',Symbol.iterator]) Object.defineProperty(FontFaceSet.prototype, key, {value:FontFaceSet.prototype.values,writable:true,configurable:true});
Object.defineProperty(globalThis, 'FontFaceSet', {value:FontFaceSet,writable:true,configurable:true});
for (const type of ['loading','loadingdone','loadingerror']) {
    Object.defineProperty(FontFaceSet.prototype, 'on' + type, {configurable:true,enumerable:true,
        get:function() { return set(this).handlers[type] || null; },
        set:function(f) {
            const h=set(this).handlers;
            if (!(type in h)) listen(this,type,function(e) { if (typeof h[type] === 'function') invoke(h[type],this,[e]); });
            h[type] = typeof f === 'function' ? f : null;
        }});
}
Object.defineProperty(Document.prototype, 'fonts', {configurable:true,enumerable:true,get:function() {
    const kind = host('kind', this);
    if (!kind) throw new TypeError('Expected document');
    if (!weakHas(documents,this)) {
        const s = new FontFaceSet();
        if (kind !== 2) {
            // A document that is not the page's has no loader: its set is script only and always settled.
            const state = set(s);
            state.done = true;
            state.loadFired = true;
            state.ready = resolve(s);
        } else {
            const state = set(s);
            state.main = true;
            main = state;
            // `ready` waits for the `load` event of the page: the wake after it runs after all handlers of the event.
            state.loadFired = document.readyState === 'complete';
            if (!state.loadFired) window.addEventListener('load', function() { state.loadFired = true; host('wake'); });
            host('wake');
            // The rule faces and their objects.
            reconcile();
        }
        weakSet(documents,this,s);
    }
    return weakGet(documents,this);
}});
host('onwake', refresh);
// `FontFaceSet` and its event are names of the window too: a read of one of them runs this source.
})
"#;
