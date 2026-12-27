//! `FontFace`: the object of one face. The state is real: a rule face and a face of a script are slots of the face set of the page
//! (`fonts_link.rs`), and `status`, `loaded` and `load()` follow the loader. The source runs only after a font API name is read.
//! Private weak maps provide brands. `host(op, ...)` is the one host function (`browser_fonts.rs`).
//!
//! What a script sees, as in Chrome 159 (probe pages in `docs/internal/progress/2026-12-27-document-fonts.md`):
//! - The constructor never throws for a bad value. A source or a descriptor that does not parse, or bytes that are not a font, give a face
//!   with `status` `error`, and `loaded` rejects with `SyntaxError`. A setter throws `SyntaxError` and leaves the value.
//! - `ArrayBuffer` and views are decoded in the constructor: `status` is `loaded` or `error` at once. A URL loads on `load()`.
//! - A load that fails (no reply, an error status, a file that is not a font, no usable source) rejects with `NetworkError`.
//! - The family is the text of the script (`"serif"` in quotes for a generic word). The other descriptors read as the value that parsed.
pub(crate) const SOURCE: &str = r#"
(function (host) {
'use strict';
const weakHas = Function.prototype.call.bind(WeakMap.prototype.has);
const weakGet = Function.prototype.call.bind(WeakMap.prototype.get);
const weakSet = Function.prototype.call.bind(WeakMap.prototype.set);
const mapGet = Function.prototype.call.bind(Map.prototype.get);
const mapSet = Function.prototype.call.bind(Map.prototype.set);
const invoke = Reflect.apply;
const NamedError = DOMException;
const faces = new WeakMap();
const byKey = new Map();
// The faces that `FontFace.load()` started: their promises settle also when no script read `document.fonts`.
const started = [];
const resolve = Promise.resolve.bind(Promise);
const reject = Promise.reject.bind(Promise);
const isView = ArrayBuffer.isView, isBuffer = function(v) { return v instanceof ArrayBuffer; };
const NAMES = ['unloaded','loading','loaded','error'];
const css = {style:'font-style',weight:'font-weight',stretch:'font-stretch',width:'font-stretch',unicodeRange:'unicode-range',display:'font-display',ascentOverride:'ascent-override',descentOverride:'descent-override',lineGapOverride:'line-gap-override',sizeAdjust:'size-adjust'};
const extras = {variant:'normal',featureSettings:'normal',variationSettings:'normal'};
const generic = /^(serif|sans-serif|monospace|cursive|fantasy|system-ui|ui-serif|ui-sans-serif|ui-monospace|ui-rounded|math|emoji|fangsong)$/i;
function face(value) {
    if (!weakHas(faces,value)) throw new TypeError('Expected a FontFace');
    return weakGet(faces,value);
}
// The record of a face. `key` says which slot of the face set it is (`fonts_link.rs`). The status follows the loader: `sync` reads it.
function record(obj, key, family, rule) {
    let settle, fail;
    const loaded = new Promise(function(res, rej) { settle = res; fail = rej; });
    // A rejection of `loaded` that nobody reads is not an error of the page.
    loaded.catch(function() {});
    const rec = {obj:obj, key:key, status:'unloaded', loaded:loaded, settle:settle, fail:fail, error:'NetworkError', family:family, rule:rule, extra:{variant:'normal',featureSettings:'normal',variationSettings:'normal'}};
    weakSet(faces,obj,rec);
    mapSet(byKey,key,obj);
    return rec;
}
// Read the status from the loader. When it moved to `loaded` or `error`, the promise settles.
function sync(rec) {
    // A loaded face stays loaded, also when its rule goes and it has no slot.
    if (rec.status === 'loaded') return rec.status;
    const now = NAMES[host('status', rec.key)];
    if (now === rec.status) return rec.status;
    rec.status = now;
    if (now === 'loaded') rec.settle(rec.obj);
    else if (now === 'error') rec.fail(new NamedError(rec.error === 'SyntaxError' ? 'The font face could not be parsed.' : 'A network error occurred.', rec.error));
    return now;
}
function quote(name) { return generic.test(name.trim()) ? '"' + name.trim() + '"' : name; }
function define(name) {
    Object.defineProperty(FontFace.prototype, name, {configurable:true,enumerable:true,
        get: function() {
            const rec = face(this);
            if (name === 'family') return rec.family;
            return name in extras ? rec.extra[name] : host('describe', rec.key, name);
        },
        set: function(value) {
            const rec = face(this);
            value = '' + value;
            if (name === 'family') { host('set', rec.key, 'font-family', value); rec.family = quote(value); }
            else if (name in extras) { if (!host('extra', name, value)) throw new NamedError('Failed to set \'' + name + '\' on \'FontFace\'.', 'SyntaxError'); rec.extra[name] = value; }
            else if (!host('set', rec.key, css[name], value)) throw new NamedError('Failed to set \'' + name + '\' on \'FontFace\': \'' + value + '\' is not a valid value.', 'SyntaxError');
        }});
}
class FontFace {
    constructor(family, source, options) {
        if (arguments.length < 2) throw new TypeError('FontFace requires family and source');
        family = '' + family;
        const bytes = isBuffer(source) || isView(source);
        const text = bytes ? source : '' + source;
        if (options != null && typeof options !== 'object' && typeof options !== 'function') throw new TypeError('Expected descriptors');
        const rec = record(this, host('make', family, text), quote(family), false);
        let bad = bytes ? false : host('status', rec.key) === 3;
        for (const name of ['style','weight','stretch','unicodeRange','variant','featureSettings','variationSettings','display','ascentOverride','descentOverride','lineGapOverride','sizeAdjust']) {
            const value = options == null ? undefined : options[name];
            if (value === undefined) continue;
            try { this[name] = value; } catch (error) { if (error instanceof NamedError) bad = true; else throw error; }
        }
        // `width` is the second name of `stretch`: the later one of the two wins.
        if (options != null && options.width !== undefined && options.stretch === undefined) { try { this.width = options.width; } catch (error) { bad = true; } }
        if (bad || (bytes && host('status', rec.key) === 3)) { rec.error = 'SyntaxError'; host('fail', rec.key); }
        sync(rec);
    }
    get status() { const rec = face(this); sync(rec); return rec.status; }
    get loaded() { const rec = face(this); sync(rec); return rec.loaded; }
    load() {
        const rec = face(this);
        if (sync(rec) === 'unloaded') {
            host('load', rec.key);
            if (sync(rec) === 'loading') started.push(rec);
            host('wake');
        }
        return rec.loaded;
    }
}
for (const name of ['family','style','weight','stretch','width','unicodeRange','variant','featureSettings','variationSettings','display','ascentOverride','descentOverride','lineGapOverride','sizeAdjust']) define(name);
Object.defineProperty(globalThis, 'FontFace', {value:FontFace,writable:true,configurable:true});
"#;
