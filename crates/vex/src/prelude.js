// The built-ins that call a script function (plan step S2.7), design D2 of `docs/internal/design-js2-lazy-builtins.md`. This text is never run as a whole:
// each top-level function is compiled at its first call (`script.rs`, `Lazy::prelude_fn`). A name that a function reads and no scope in it
// declares is a slot of the realm (`GetPre`, `prelude_pre.rs`) when it is the name of a top-level function here, of a native or of a state
// variable in `prelude_pre.rs`. The public names (`Array.prototype.forEach`) are lazy table entries of kind `Pre` (`lazy.rs`).
// Cargo generates the pre-parse facts from this text.
'use strict';
// The descriptor object `d` as a plain object, read with ordinary property reads (a field of `d` may be an accessor).
function toDesc(d) {
  if (typeof d !== 'object' && typeof d !== 'function' || d === null) throw new TypeError('property description must be an object');
  var n = {};
  if ('enumerable' in d) n.enumerable = d.enumerable;
  if ('configurable' in d) n.configurable = d.configurable;
  if ('value' in d) n.value = d.value;
  if ('writable' in d) n.writable = d.writable;
  if ('get' in d) n.get = d.get;
  if ('set' in d) n.set = d.set;
  return n;
}
function helperDefineProperty(o, k, d) { return rawDefine(o, k, toDesc(d)); }
function helperDefineProperties(o, props) {
  var ks = keys(props), ds = [], i;
  for (i = 0; i < ks.length; i++) ds[i] = toDesc(props[ks[i]]);
  for (i = 0; i < ks.length; i++) rawDefine(o, ks[i], ds[i]);
  return o;
}
function helperAssign(t) {
  if (t === undefined || t === null) throw new TypeError('cannot convert undefined or null to an object');
  t = Object(t);
  for (var i = 1; i < arguments.length; i++) {
    var s = arguments[i];
    if (s === undefined || s === null) continue;
    var ks = keys(s), ss = Object.getOwnPropertySymbols(Object(s)), j;
    for (j = 0; j < ks.length; j++) set(t, ks[j], s[ks[j]]);
    for (j = 0; j < ss.length; j++) if (getOwn(s, ss[j]).enumerable) set(t, ss[j], s[ss[j]]);
  }
  return t;
}
// `indexOf` (0), `lastIndexOf` (1) and `includes` (2) on an object that has accessors or is no array: the natives hand it over.
function helperSearch(kind, o, x, from, hasFrom) {
  var a = obj(o), n = len(a), i;
  if (n === 0) return kind === 2 ? false : -1;
  if (kind === 1) {
    var f = hasFrom ? int(from) : n - 1;
    if (f === -Infinity) return -1;
    for (i = f >= 0 ? (f < n - 1 ? f : n - 1) : n + f; i >= 0; i--) if (i in a && a[i] === x) return i;
    return -1;
  }
  var k = int(from);
  if (k === Infinity) return kind === 2 ? false : -1;
  for (i = k >= 0 ? k : (n + k > 0 ? n + k : 0); i < n; i++) {
    if (kind === 2) {
      var v = a[i];
      if (v === x || v !== v && x !== x) return true;
    } else if (i in a && a[i] === x) return i;
  }
  return kind === 2 ? false : -1;
}
// `{...src}` into `dst` and `{a, ...rest} = src` when `src` has an accessor: the interpreter hands over (`interp.rs`).
function copyData(dst, src, excluded) {
  var s = Object(src), ks = ownNames(s), ss = Object.getOwnPropertySymbols(s), i;
  for (i = 0; i < ss.length; i++) ks[ks.length] = ss[i];
  for (i = 0; i < ks.length; i++) {
    var k = ks[i];
    if (excluded !== undefined && excluded.indexOf(k) >= 0) continue;
    var d = getOwn(s, k);
    if (d !== undefined && d.enumerable) rawDefine(dst, k, { value: s[k], writable: true, enumerable: true, configurable: true });
  }
  return dst;
}
function helperSpread(dst, src) { return copyData(dst, src); }
function helperRest(src) {
  var ex = [];
  for (var i = 1; i < arguments.length; i++) ex[i - 1] = typeof arguments[i] === 'symbol' ? arguments[i] : '' + arguments[i];
  return copyData({}, src, ex);
}
// `Object.values` (0) and `Object.entries` (1) of an object with a getter.
function helperPairs(kind, o) {
  var ks = keys(o), r = [];
  for (var i = 0; i < ks.length; i++) {
    var d = getOwn(o, ks[i]);
    if (d !== undefined && d.enumerable) {
      var v = o[ks[i]];
      r[r.length] = kind === 0 ? v : [ks[i], v];
    }
  }
  return r;
}
function need(cb) {
  if (typeof cb !== 'function') throw new TypeError('the callback is not a function');
}
// `ToObject(this)`: an object stays as it is.
function obj(v) {
  if (typeof v === 'object' && v !== null || typeof v === 'function') return v;
  if (v === undefined || v === null) throw new TypeError('Array method called on undefined or null');
  return Object(v);
}
// `ToLength(a.length)`.
function len(a) { return toLen(a.length); }
function toLen(n) {
  n = +n;
  if (!(n > 0)) return 0;
  return n > 9007199254740991 ? 9007199254740991 : n - n % 1;
}
// `ToIntegerOrInfinity(v)`.
function int(v) {
  v = +v;
  return v !== v ? 0 : v === Infinity || v === -Infinity ? v : v - v % 1;
}
function check(n) {
  if (n > 4294967295) throw new RangeError('invalid array length');
  return n;
}
// A callback with `thisArg` bound; with no `thisArg` the callback itself, so the common call is a direct call.
function bound(cb, t) {
  return t === undefined ? cb : bind(cb,t);
}
// A stable natural merge sort of the first `n` elements of `a` (a list that the caller owns). Returns the array that holds the result.
// An ascending run (a step that `cmp` does not call less) or a strictly descending run is one run: sorted input needs n - 1 calls.
// A run shorter than `minrun` (16 to 31 for a long list) grows by binary insertion, so random input needs no more calls than a plain merge sort.
// With no `cmp`, every value is converted once and the native sorts the strings.
function mergeSort(a, n, cmp) {
  if (n < 2) return a;
  if (cmp === undefined) {
    arraySortDefault(a, [], n);
    return a;
  }
  var ends = [], i = 0, m = 0, minrun = n, odd = 0;
  while (minrun >= 32) {
    odd |= minrun & 1;
    minrun >>= 1;
  }
  minrun += odd;
  while (i < n) {
    var j = i + 1;
    if (j < n) {
      if (cmp(a[j], a[j - 1]) < 0) {
        while (++j < n && cmp(a[j], a[j - 1]) < 0);
        for (var x = i, y = j - 1; x < y; x++, y--) {
          var t = a[x];
          a[x] = a[y];
          a[y] = t;
        }
      } else while (++j < n && !(cmp(a[j], a[j - 1]) < 0));
    }
    for (var e = i + minrun < n ? i + minrun : n; j < e; j++) {
      var v = a[j], l = i, h = j;
      while (l < h) {
        var c = (l + h) >>> 1;
        if (cmp(v, a[c]) < 0) h = c;
        else l = c + 1;
      }
      for (var z = j; z > l; z--) a[z] = a[z - 1];
      a[l] = v;
    }
    arrayPut(ends, m++, i = j); // not `ends[m++] =`: a page can put a setter on `Array.prototype`
  }
  var src = a, dst = new Array(n);
  while (m > 1) {
    var lo = 0, w = 0;
    for (var r = 0; r < m; r += 2) {
      var mid = ends[r], hi = r + 1 < m ? ends[r + 1] : mid;
      var p = lo, q = mid, k = lo;
      // Two long runs that are in order need no merge: one call tells.
      if (hi > mid && (mid - lo < 64 || cmp(src[mid], src[mid - 1]) < 0)) {
        while (p < mid && q < hi) {
          if (cmp(src[q], src[p]) < 0) arrayPut(dst, k++, src[q++]);
          else arrayPut(dst, k++, src[p++]);
        }
      }
      while (p < mid) arrayPut(dst, k++, src[p++]);
      while (q < hi) arrayPut(dst, k++, src[q++]);
      ends[w++] = lo = hi;
    }
    m = w;
    var u = src; src = dst; dst = u;
  }
  return src;
}
function sortList(a, n, cmp) {
  var vals = [], k = 0, undefs = 0;
  for (var i = 0; i < n; i++) {
    if (!(i in a)) continue;
    var v = a[i];
    if (v === undefined) undefs++;
    else arrayPut(vals, k++, v);
  }
  var sorted = mergeSort(vals, k, cmp);
  sorted.length = k;
  for (i = 0; i < undefs; i++) arrayPut(sorted, k + i, undefined);
  return sorted;
}
function flatten(target, source, n, depth, k, fn) {
  for (var i = 0; i < n; i++) {
    if (!(i in source)) continue;
    var e = source[i];
    if (fn !== undefined) e = fn(e, i, source);
    if (depth > 0 && Array.isArray(e)) k = flatten(target, e, len(e), depth - 1, k);
    else {
      if (k >= 9007199254740991) throw new TypeError('the result has too many elements');
      arrayPut(target, k++, e);
    }
  }
  return k;
}
// `Object.groupBy` and `Map.groupBy`.
function needGroups(items, cb) {
  if (items === undefined || items === null) throw new TypeError('cannot group undefined or null');
  if (typeof cb !== 'function') throw new TypeError('the callback of groupBy is not a function');
}
function object_groupBy(items, cb) {
  needGroups(items, cb);
  var g = setProto({}, null), i = 0;
  for (var v of items) {
    var k = cb(v, i++);
    if (typeof k !== 'symbol') k = `${k}`;
    var a = g[k];
    if (a === undefined) g[k] = [v];
    else arrayPut(a, a.length, v);
  }
  return g;
}
function map_groupBy(items, cb) {
  needGroups(items, cb);
  var g = groupOf(), i = 0;
  for (var v of items) {
    var a = groupOf(g, cb(v, i++));
    arrayPut(a, a.length, v);
  }
  return g;
}
function array_keys() { return arrayIterator(obj(this), 0); }
function array_values() { return arrayIterator(obj(this), 1); }
function array_entries() { return arrayIterator(obj(this), 2); }
// These methods run often on a short list, so each has the common case of `obj`, `len`, `need` and `bound` in place of the call.
function array_forEach(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = 0; i < n; i++) forEachStep(f, a, i);
}
function array_map(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var r = arraySpecies(a, n), f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = 0; i < n; i++) {
    if (i in a) arrayPut(r, i, f(a[i], i, a));
  }
  return r;
}
async function array_fromAsync(items) {
  var cb = arguments[1], i = 0, v, r;
  if (cb !== undefined) need(cb);
  var f = cb && bound(cb, arguments[2]), C = typeof this === 'function' ? this : Array;
  if (hasIterator(items)) {
    r = new C();
    for await (v of items) {
      if (f) v = await f(v, i);
      arrayPut(r, i++, v);
    }
  } else {
    var a = obj(items), n = len(a);
    r = new C(n);
    for (; i < n; i++) {
      v = await a[i];
      if (f) v = await f(v, i);
      arrayPut(r, i, v);
    }
  }
  r.length = i;
  return r;
}
function array_filter(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var r = arraySpecies(a, 0), f = thisArg === undefined ? cb : bind(cb, thisArg), k = 0;
  for (var i = 0; i < n; i++) {
    if (!(i in a)) continue;
    var v = a[i];
    if (f(v, i, a)) arrayPut(r, k++, v);
  }
  return r;
}
function array_reduce(cb) {
  var a = obj(this), n = len(a), i = 0, acc;
  need(cb);
  if (arguments.length >= 2) acc = arguments[1];
  else {
    while (i < n && !(i in a)) i++;
    if (i >= n) throw new TypeError('reduce of an empty array with no initial value');
    acc = a[i++];
  }
  for (; i < n; i++) {
    if (i in a) acc = cb(acc, a[i], i, a);
  }
  return acc;
}
function array_reduceRight(cb) {
  var a = obj(this), i = len(a) - 1, acc;
  need(cb);
  if (arguments.length >= 2) acc = arguments[1];
  else {
    while (i >= 0 && !(i in a)) i--;
    if (i < 0) throw new TypeError('reduce of an empty array with no initial value');
    acc = a[i--];
  }
  for (; i >= 0; i--) {
    if (i in a) acc = cb(acc, a[i], i, a);
  }
  return acc;
}
function array_some(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = 0; i < n; i++) {
    if (i in a && f(a[i], i, a)) return true;
  }
  return false;
}
function array_every(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = 0; i < n; i++) {
    if (i in a && !f(a[i], i, a)) return false;
  }
  return true;
}
function array_find(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = 0; i < n; i++) {
    var v = a[i];
    if (f(v, i, a)) return v;
  }
  return undefined;
}
function array_findIndex(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = 0; i < n; i++) {
    if (f(a[i], i, a)) return i;
  }
  return -1;
}
function array_findLast(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = n - 1; i >= 0; i--) {
    var v = a[i];
    if (f(v, i, a)) return v;
  }
  return undefined;
}
function array_findLastIndex(cb, thisArg = undefined) {
  var a = typeof this === 'object' && this !== null ? this : obj(this), n = a.length;
  if (typeof n !== 'number' || n >>> 0 !== n) n = toLen(n);
  if (typeof cb !== 'function') need(cb);
  var f = thisArg === undefined ? cb : bind(cb, thisArg);
  for (var i = n - 1; i >= 0; i--) {
    if (f(a[i], i, a)) return i;
  }
  return -1;
}
function array_flat() {
  var a = obj(this), n = len(a), d = arguments[0] === undefined ? 1 : int(arguments[0]), r = arraySpecies(a, 0);
  flatten(r, a, n, d, 0);
  return r;
}
function array_flatMap(cb, thisArg = undefined) {
  var a = obj(this), n = len(a);
  need(cb);
  var r = arraySpecies(a, 0), f = bound(cb, thisArg);
  flatten(r, a, n, 1, 0, f);
  return r;
}
function array_sort(cmp) {
  if (cmp !== undefined && typeof cmp !== 'function') throw new TypeError('the comparison function must be a function or undefined');
  var a = obj(this), n = len(a);
  var sorted = sortList(a, n, cmp), k = sorted.length;
  for (var i = 0; i < k; i++) a[i] = sorted[i];
  for (; i < n; i++) if (i in a) delete a[i];
  return a;
}
function array_toSorted(cmp) {
  if (cmp !== undefined && typeof cmp !== 'function') throw new TypeError('the comparison function must be a function or undefined');
  var a = obj(this), n = len(a), vals = [];
  check(n);
  for (var i = 0; i < n; i++) arrayPut(vals, i, a[i]);
  var k = 0, undefs = 0, vs = [];
  for (i = 0; i < n; i++) {
    if (vals[i] === undefined) undefs++;
    else arrayPut(vs, k++, vals[i]);
  }
  var sorted = mergeSort(vs, k, cmp), r = [];
  for (i = 0; i < k; i++) arrayPut(r, i, sorted[i]);
  for (; i < n; i++) arrayPut(r, i, undefined);
  return r;
}
function array_toLocaleString() {
  var a = obj(this), n = len(a), r = '';
  for (var i = 0; i < n; i++) {
    if (i > 0) r += ',';
    var v = a[i];
    if (v !== undefined && v !== null) r += v.toLocaleString();
  }
  return r;
}
