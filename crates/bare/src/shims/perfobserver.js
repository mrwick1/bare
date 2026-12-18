// `PerformanceObserver`, `PerformanceObserverEntryList`, `LayoutShift`, `LayoutShiftAttribution` and `LargestContentfulPaint` (Performance
// Timeline, Layout Instability, Largest Contentful Paint). `browser_perf_observer.rs` runs this source at the first read of one of the names
// and calls the install function with `host(type)`, which starts the native tracking of a type. The function gives `push`: the rendering
// step calls it with each new entry. Only the two types above are delivered; `observe` of another type does nothing, as for a type that a
// browser does not know. The callback runs in a later task (a timer of 0 ms).
(function (host) {
  var later = setTimeout;
  var TYPES = ['largest-contentful-paint', 'layout-shift'];
  // Per type, the entries that `buffered: true` gives (Chrome keeps 150 of each).
  var MAX = 150;
  var buffers = { 'largest-contentful-paint': [], 'layout-shift': [] };
  var slots = new WeakMap();
  var observers = [];
  var queued = false;
  var token = {};
  var PE = PerformanceEntry.prototype;

  function slot(o) {
    var s = slots.get(o);
    if (!s) throw new TypeError('Illegal invocation');
    return s;
  }
  function illegal() { throw new TypeError('Illegal constructor'); }
  function expose(name, C) {
    Object.defineProperty(C.prototype, Symbol.toStringTag, { value: name, configurable: true });
    Object.defineProperty(globalThis, name, { value: C, writable: true, configurable: true });
  }
  function iface(C, name, keys, parent) {
    keys.forEach(function (k) {
      Object.defineProperty(C.prototype, k, { get: function () { return slot(this)[k]; }, enumerable: true, configurable: true });
    });
    Object.defineProperty(C.prototype, 'toJSON', {
      value: function toJSON() {
        var o = {};
        keys.forEach(function (k) { var v = this[k]; o[k] = v && typeof v.toJSON === 'function' ? v.toJSON() : v; }, this);
        return o;
      }, writable: true, configurable: true
    });
    if (parent) Object.setPrototypeOf(C.prototype, parent);
    expose(name, C);
  }

  var ENTRY = ['name', 'entryType', 'startTime', 'duration'];
  function LayoutShift(t) { if (t !== token) illegal(); }
  function LayoutShiftAttribution(t) { if (t !== token) illegal(); }
  function LargestContentfulPaint(t) { if (t !== token) illegal(); }
  iface(LayoutShift, 'LayoutShift', ENTRY.concat(['value', 'hadRecentInput', 'lastInputTime', 'sources']), PE);
  iface(LayoutShiftAttribution, 'LayoutShiftAttribution', ['node', 'previousRect', 'currentRect']);
  iface(LargestContentfulPaint, 'LargestContentfulPaint', ENTRY.concat(['renderTime', 'loadTime', 'size', 'id', 'url', 'element']), PE);

  function make(C, data) {
    var o = new C(token);
    slots.set(o, data);
    return o;
  }

  function PerformanceObserverEntryList(t, list) {
    if (t !== token) illegal();
    slots.set(this, list);
  }
  PerformanceObserverEntryList.prototype.getEntries = function getEntries() { return slot(this).slice(); };
  PerformanceObserverEntryList.prototype.getEntriesByType = function getEntriesByType(type) {
    type = String(type);
    return slot(this).filter(function (e) { return e.entryType === type; });
  };
  PerformanceObserverEntryList.prototype.getEntriesByName = function getEntriesByName(name, type) {
    name = String(name);
    return slot(this).filter(function (e) { return e.name === name && (type === undefined || e.entryType === String(type)); });
  };
  expose('PerformanceObserverEntryList', PerformanceObserverEntryList);

  var OBSERVE = "Failed to execute 'observe' on 'PerformanceObserver': ";
  class PerformanceObserver {
    constructor(cb) {
      if (typeof cb !== 'function') throw new TypeError("Failed to construct 'PerformanceObserver': The callback provided as parameter 1 is not a function.");
      slots.set(this, { cb: cb, types: [], queue: [] });
    }
    observe(o) {
      var s = slot(this);
      if (o === null || (typeof o !== 'object' && typeof o !== 'function')) throw new TypeError(OBSERVE + "parameter 1 is not of type 'PerformanceObserverInit'.");
      var buffered = o.buffered, list = o.entryTypes, type = o.type;
      if (list === undefined && type === undefined) throw new TypeError(OBSERVE + "Either an 'entryTypes' or 'type' member must be present.");
      if (list !== undefined && type !== undefined) throw new TypeError(OBSERVE + 'An observe() call must not include both entryTypes and type arguments.');
      var add = [];
      if (list !== undefined) {
        s.types = [];
        Array.from(list, String).forEach(function (t) { if (TYPES.indexOf(t) >= 0 && add.indexOf(t) < 0) add.push(t); });
      } else if (TYPES.indexOf(String(type)) >= 0) {
        add.push(String(type));
      }
      add.forEach(function (t) {
        if (s.types.indexOf(t) < 0) s.types.push(t);
        host(t);
        if (buffered && list === undefined) Array.prototype.push.apply(s.queue, buffers[t]);
      });
      if (s.types.length && observers.indexOf(this) < 0) observers.push(this);
      if (s.queue.length) deliverLater();
    }
    disconnect() {
      var s = slot(this);
      s.types = [];
      s.queue = [];
      var i = observers.indexOf(this);
      if (i >= 0) observers.splice(i, 1);
    }
    takeRecords() {
      var s = slot(this), q = s.queue;
      s.queue = [];
      return q;
    }
    static get supportedEntryTypes() { return Object.freeze(TYPES.slice()); }
  }
  expose('PerformanceObserver', PerformanceObserver);

  function deliverLater() {
    if (!queued) {
      queued = true;
      later(deliver, 0);
    }
  }
  function deliver() {
    queued = false;
    observers.slice().forEach(function (ob) {
      var s = slots.get(ob);
      if (!s.queue.length) return;
      var q = s.queue;
      s.queue = [];
      q.sort(function (a, b) { return a.startTime - b.startTime; });
      try {
        s.cb.call(ob, new PerformanceObserverEntryList(token, q), ob);
      } catch (e) {
        later(function () { throw e; }, 0);
      }
    });
  }

  function rect(a, i) { return new DOMRectReadOnly(a[i], a[i + 1], a[i + 2], a[i + 3]); }

  // `push(0, time, value, hadRecentInput, lastInputTime, sources)`: `sources` is a flat list of node, previous x, y, width, height, current
  // x, y, width, height. `push(1, time, size, element)`.
  return function push(kind, time, a, b, c, d) {
    var e, type;
    if (kind === 0) {
      type = 'layout-shift';
      var sources = [];
      for (var i = 0; i < d.length; i += 9) {
        sources.push(make(LayoutShiftAttribution, { node: d[i], previousRect: rect(d, i + 1), currentRect: rect(d, i + 5) }));
      }
      e = make(LayoutShift, { name: '', entryType: type, startTime: time, duration: 0, value: a, hadRecentInput: b, lastInputTime: c, sources: Object.freeze(sources) });
    } else {
      type = 'largest-contentful-paint';
      var el = b, url = el.localName === 'img' ? el.currentSrc || el.src || '' : '';
      e = make(LargestContentfulPaint, { name: '', entryType: type, startTime: time, duration: 0, renderTime: time, loadTime: url ? time : 0, size: a, id: el.id, url: url, element: el });
    }
    if (buffers[type].length < MAX) buffers[type].push(e);
    var any = false;
    observers.forEach(function (ob) {
      var s = slots.get(ob);
      if (s.types.indexOf(type) >= 0) { s.queue.push(e); any = true; }
    });
    if (any) deliverLater();
  };
})
