// `Animation`, `KeyframeEffect`, `document.timeline`, `Element.prototype.animate` and `getAnimations` (Web Animations 1). Made at the first read
// of one of the names (`browser_shims.rs`). The source gives a function; the host calls it with `wa(op, ...)`, which shows the animations
// (`browser_motion_script.rs`), and gets the function that it calls when an animation came to its end.
//
// The time of each animation is here: `start` and `rate`, or the time `hold` at which it stands. The host gets a copy at each change, for as long as
// the animation shows something or runs. No timer and no frame callback runs here.
//
// A CSS transition or animation is different: its time is in the engine (`browser_motion_list.rs`), which shows it and sends its CSS events. Its object
// is made at the first `getAnimations()` that gives it, and asks for the time at each use (`pull`). `s.shell`: 1 after a cancel (a script can play it again), 2 when a script changed the effect. The shim then
// shows it as any other animation, and it ends when the element drops the name.
//
// Deviations: an animation is ready at once, so it starts at the time of the call and not at the next frame. A `pseudoElement` has the time and the
// events, but no picture. An endless animation of an element that left the document can lose its picture when many of them live. A CSS animation
// whose effect a script changed sends no CSS event.
(function (wa) {
  'use strict';
  var P = Promise, A = new WeakMap(), F = new WeakMap(), live = new Map(), byTarget = new WeakMap(), order = 0, sweepAt = 256, byCss = new Map(), late = null;
  // `new DOMException(...)` is not a constructor here, so the error inherits from the prototype.
  var codes = { AbortError: 20, InvalidStateError: 11, SyntaxError: 12, NoModificationAllowedError: 7 };
  function err(msg, name) {
    var e = Object.create(DOMException.prototype);
    Object.defineProperties(e, { message: { value: msg, writable: true, configurable: true }, name: { value: name, writable: true, configurable: true }, code: { value: codes[name] || 0, configurable: true } });
    return e;
  }
  function of(map, o) {
    var s = map.get(o);
    if (!s) throw new TypeError('Illegal invocation');
    return s;
  }
  // It stands still within a frame.
  function now() { return wa(2); }

  // ---- keyframes

  function css(p) {
    if (p === 'cssFloat') return 'float';
    if (p === 'cssOffset') return 'offset';
    return p.slice(0, 2) === '--' ? p : p.replace(/^(webkit|Webkit)(?=[A-Z])/, '-webkit').replace(/[A-Z]/g, function (c) { return '-' + c.toLowerCase(); });
  }
  var style = document.documentElement.style, FIXED = /^(animation|transition)|^(contain|direction|textCombineUpright|textOrientation|unicodeBidi|willChange|writingMode|float|offset)$|-/;
  // Can a keyframe have the property?
  function known(p) { return p.slice(0, 2) === '--' || p === 'cssFloat' || p === 'cssOffset' || !FIXED.test(p) && p in style; }
  var MODES = ['auto', 'replace', 'add', 'accumulate'];
  function easing(v) {
    v = v === undefined ? 'linear' : String(v).trim();
    if (!wa(4, v)) throw new TypeError("'" + v + "' is not a valid value for easing");
    if (v.slice(0, 4) !== 'step') return v;
    var n = v === 'step-start' ? [0, 1, 'start'] : v === 'step-end' ? [0, 1] : /^steps\(\s*(\d+)\s*(?:,\s*([\w-]+)\s*)?\)$/.exec(v);
    if (!n) return v;
    var way = (n[2] || 'end').replace(/^jump-(?=start|end)/, '');
    return 'steps(' + n[1] + (way === 'end' ? ')' : ', ' + way + ')');
  }
  function mode(v) {
    v = v === undefined ? 'auto' : String(v);
    if (MODES.indexOf(v) < 0) throw new TypeError("The provided value '" + v + "' is not a valid enum value of type CompositeOperationOrAuto.");
    return v;
  }
  function offset(v) {
    if (v === undefined || v === null) return null;
    v = +v;
    if (!(v >= 0 && v <= 1)) throw new TypeError('Offsets must be null or in the range [0,1].');
    return v;
  }
  function spread(l) {
    var n = l.length, last = 0, i, j;
    if (!n) return;
    l.forEach(function (k) { k.at = k.offset; });
    if (l[n - 1].at === null) l[n - 1].at = 1;
    if (n > 1 && l[0].at === null) l[0].at = 0;
    for (i = 1; i < n; i++) {
      if (l[i].at === null) continue;
      for (j = last + 1; j < i; j++) l[j].at = l[last].at + (l[i].at - l[last].at) * (j - last) / (i - last);
      last = i;
    }
  }
  function frames(k) {
    var out = [];
    if (k === null || k === undefined) return out;
    if (typeof k !== 'object') throw new TypeError("Failed to execute 'animate' on 'Element': Keyframes must be an object, or null or undefined");
    if (typeof k[Symbol.iterator] === 'function') {
      var before = -1;
      for (var f of k) {
        if (f === null || f === undefined) f = {};
        if (typeof f !== 'object') throw new TypeError("Failed to execute 'animate' on 'Element': Keyframes must be objects.");
        var o = { offset: offset(f.offset), easing: easing(f.easing), composite: mode(f.composite), v: {} };
        if (o.offset !== null) {
          if (o.offset < before) throw new TypeError("Failed to execute 'animate' on 'Element': Offsets must be monotonically non-decreasing.");
          before = o.offset;
        }
        for (var p in f) if (known(p)) o.v[p] = String(f[p]);
        out.push(o);
      }
      spread(out);
      return out;
    }
    var list = function (v) { return v !== null && typeof v === 'object' && typeof v[Symbol.iterator] === 'function' ? Array.from(v) : [v]; };
    for (var name in k) {
      if (!known(name)) continue;
      var one = list(k[name]).map(function (v) { var x = { offset: null, easing: 'linear', composite: 'auto', v: {} }; x.v[name] = String(v); return x; });
      spread(one);
      one.forEach(function (x) {
        var same = out.find(function (y) { return y.at === x.at && !(name in y.v); });
        if (same) same.v[name] = x.v[name];
        else out.push(x);
      });
    }
    out.sort(function (a, b) { return a.at - b.at; });
    var offs = k.offset === undefined ? [] : list(k.offset).map(offset), es = k.easing === undefined ? [] : list(k.easing).map(easing), cs = k.composite === undefined ? [] : list(k.composite).map(mode);
    if (offs.length) {
      out.forEach(function (x, i) { x.offset = i < offs.length ? offs[i] : null; });
      for (var i = 1, m = -1; i <= out.length; i++) {
        var q = out[i - 1].offset;
        if (q === null) continue;
        if (q < m) throw new TypeError("Failed to execute 'animate' on 'Element': Offsets must be monotonically non-decreasing.");
        m = q;
      }
      spread(out);
    }
    out.forEach(function (x, i) {
      if (es.length) x.easing = es[i % es.length];
      if (cs.length) x.composite = cs[i % cs.length];
    });
    return out;
  }
  // A value that would end its declaration is not a value.
  function good(v) { return !/[;{}!\u0001\u0002]/.test(v.replace(/"[^"\u0001\u0002]*"|'[^'\u0001\u0002]*'|url\([^)\u0001\u0002]*\)/g, '')); }
  function steps(e) {
    return e.frames.map(function (k) {
      var m = k.composite === 'auto' ? e.composite : k.composite, t = 'animation-timing-function:' + k.easing + ';animation-composition:' + m + ';';
      for (var p in k.v) if (good(k.v[p])) t += css(p) + ':' + k.v[p] + ';';
      return k.at + '\u0002' + t + '\u0001';
    }).join('');
  }

  // ---- timing

  var FILLS = ['none', 'forwards', 'backwards', 'both', 'auto'], WAYS = ['normal', 'reverse', 'alternate', 'alternate-reverse'];
  function timing(t, o) {
    var n = Object.assign({}, t), num = function (k, least) {
      if (o[k] === undefined) return;
      var v = +o[k];
      if (v !== v || v < least || (k !== 'iterations' && k !== 'duration' && !isFinite(v))) throw new TypeError(k + ' must be ' + (least === 0 ? 'non-negative' : 'a finite number') + '.');
      n[k] = v;
    };
    num('delay', -Infinity);
    num('endDelay', -Infinity);
    num('iterationStart', 0);
    num('iterations', 0);
    if (o.duration !== undefined) {
      if (typeof o.duration === 'string') {
        if (o.duration !== 'auto') throw new TypeError("'" + o.duration + "' is not a valid value for duration");
        n.duration = 'auto';
      } else num('duration', 0);
    }
    if (o.easing !== undefined) n.easing = easing(o.easing);
    [['fill', FILLS], ['direction', WAYS]].forEach(function (x) {
      if (o[x[0]] === undefined) return;
      var v = String(o[x[0]]);
      if (x[1].indexOf(v) < 0) throw new TypeError("The provided value '" + v + "' is not a valid enum value for " + x[0] + '.');
      n[x[0]] = v;
    });
    return n;
  }
  function dur(t) { return t.duration === 'auto' ? 0 : t.duration; }
  function active(t) { return dur(t) && t.iterations ? dur(t) * t.iterations : 0; }
  function endOf(s) {
    var e = s.effect && F.get(s.effect);
    return e ? Math.max(0, e.t.delay + active(e.t) + e.t.endDelay) : 0;
  }

  class AnimationEffect {
    constructor() { if (new.target === AnimationEffect) throw new TypeError('Illegal constructor'); }
    getTiming() { return Object.assign({}, of(F, this).t); }
    updateTiming(o) {
      var e = of(F, this);
      var t = timing(e.t, o || {}), s = e.anim && me(e.anim);
      if (s && s.css && s.shell < 2) drop(e.anim, s);
      e.t = t;
      if (s) update(e.anim, s, false);
    }
    getComputedTiming() {
      var e = of(F, this), t = Object.assign({}, e.t), s = e.anim && me(e.anim), all = active(t), end = Math.max(0, t.delay + all + t.endDelay), x = s ? cur(s) : null, p = null, round = null;
      if (t.fill === 'auto') t.fill = 'none';
      t.duration = dur(t);
      if (x !== null) {
        var first = Math.min(Math.max(t.delay, 0), end), last = Math.min(Math.max(t.delay + all, 0), end);
        var before = x < first || s.rate < 0 && x === first, after = !before && (x > last || s.rate >= 0 && x === last);
        if (!(before && t.fill !== 'backwards' && t.fill !== 'both') && !(after && t.fill !== 'forwards' && t.fill !== 'both')) {
          var at = before ? 0 : Math.min(Math.max(x - t.delay, 0), all), o = t.iterationStart + (t.duration ? at / t.duration : before ? 0 : t.iterations);
          p = isFinite(o) ? o % 1 : t.iterationStart % 1;
          if (p === 0 && !before && at === all && t.iterations) p = 1;
          round = p === 1 ? Math.floor(o) - 1 : Math.floor(o);
          if ((t.direction.slice(-7) === 'reverse') !== (t.direction.slice(0, 9) === 'alternate' && round % 2 === 1)) p = 1 - p;
          p = wa(5, t.easing, p);
        }
      }
      return Object.assign(t, { activeDuration: all, endTime: end, localTime: x, progress: p, currentIteration: round });
    }
  }
  class KeyframeEffect extends AnimationEffect {
    constructor(target, k, options) {
      super();
      if (F.has(target)) {
        var from = F.get(target);
        F.set(this, { target: from.target, pseudo: from.pseudo, composite: from.composite, frames: from.frames, t: from.t, anim: null });
        return;
      }
      if (target !== null && !(target instanceof Element)) throw new TypeError("Failed to construct 'KeyframeEffect': parameter 1 is not of type 'Element'.");
      var o = typeof options === 'number' ? { duration: options } : options || {};
      var c = o.composite === undefined ? 'replace' : mode(o.composite);
      F.set(this, { target: target, pseudo: pseudo(o.pseudoElement), composite: c, frames: frames(k), t: timing({ delay: 0, endDelay: 0, fill: 'auto', iterationStart: 0, iterations: 1, duration: 'auto', direction: 'normal', easing: 'linear' }, o), anim: null });
    }
    get target() { return of(F, this).target; }
    set target(v) { change(this, function (e) { e.target = v; }); }
    get pseudoElement() { return of(F, this).pseudo; }
    set pseudoElement(v) {
      v = pseudo(v);
      change(this, function (e) { e.pseudo = v; });
    }
    get composite() { return of(F, this).composite; }
    set composite(v) { v = mode(v); change(this, function (e) { e.composite = v; }); }
    getKeyframes() { return of(F, this).frames.map(function (k) { return Object.assign({ offset: k.offset, computedOffset: k.at, easing: k.easing, composite: k.composite }, k.v); }); }
    setKeyframes(k) {
      var l = frames(k);
      change(this, function (e) { e.frames = l; });
    }
  }
  var PSEUDO = /^(::?(before|after|first-line|first-letter)|::(marker|backdrop|placeholder|selection|file-selector-button|cue|details-content|target-text|grammar-error|spelling-error|view-transition|scroll-marker|scroll-marker-group|(part|highlight|slotted|scroll-button|picker|view-transition-(group|image-pair|old|new))\(.+\)))$/;
  function pseudo(v) {
    if (v == null) return null;
    if (!PSEUDO.test(v = String(v))) throw err("'" + v + "' is not a valid pseudo-element.", 'SyntaxError');
    return v.replace(/^:(?!:)/, '::');
  }
  function change(effect, f) {
    var e = of(F, effect), s = e.anim && me(e.anim);
    if (s) drop(e.anim, s);
    f(e);
    if (s) update(e.anim, s, false);
  }

  // ---- the time of an animation

  function cur(s) { return s.hold !== null ? s.hold : s.start === null ? null : (now() - s.start) * s.rate; }
  function state(s) {
    var t = cur(s);
    if (t === null) return 'idle';
    if (s.start === null) return 'paused';
    return s.rate > 0 && t >= endOf(s) || s.rate < 0 && t <= 0 ? 'finished' : 'running';
  }
  function fresh(s) {
    s.settled = false;
    s.done = new P(function (res, rej) { s.res = res; s.rej = rej; });
    s.done.catch(function () {});
  }
  function fire(a, s, type, time) {
    var go = function () { a.dispatchEvent(new AnimationPlaybackEvent(type, { currentTime: time, timelineTime: now() })); };
    if (late) late.push(go);
    else P.resolve().then(go);
  }
  // "Update an animation's finished state", then give the host the new time line.
  // `quiet`: the caller looks for the ones that are replaced.
  function update(a, s, seek, quiet) {
    var end = endOf(s), t = s.start === null ? null : seek && s.hold !== null ? s.hold : (now() - s.start) * s.rate;
    if (t !== null) {
      if (s.rate > 0 && t >= end) s.hold = seek ? t : end;
      else if (s.rate < 0 && t <= 0) s.hold = seek ? t : 0;
      else if (s.rate) {
        if (seek && s.hold !== null) s.start = now() - s.hold / s.rate;
        s.hold = null;
      }
    }
    var is = state(s);
    if (is === 'finished') {
      if (!s.settled) {
        s.settled = true;
        s.res(a);
        fire(a, s, 'finish', cur(s));
      }
    } else if (s.settled) fresh(s);
    if (s.css && s.shell < 2) {
      if (quiet) return;
      s.shell = 0;
      // The engine takes a time line, or the time at which it stands.
      var stands = s.start === null || !s.rate;
      return wa(8, s.css, stands ? NaN : now() - cur(s) / s.rate, stands ? cur(s) : NaN, s.rate, s.own ? 1 : 0);
    }
    sync(a, s, is);
    // Not at once: the script can still move it.
    if (is === 'finished' && s.on && !quiet && byTarget.get(s.on).length > 1) P.resolve(s.on).then(replace);
  }
  // `cancel`: a CSS entry sends its `*cancel` event.
  function drop(a, s, cancel) {
    if (s.css && s.shell < (cancel ? 1 : 2)) {
      wa(9, s.css, cancel ? 1 : 0);
      if (a instanceof CSSAnimation) s.shell = cancel ? 1 : 2;
      else unlink(s);
    }
    if (s.id) {
      wa(1, s.id);
      live.delete(s.id);
      var l = byTarget.get(s.on);
      if (l) l.splice(l.indexOf(a), 1);
      if (l && !l.length) byTarget.delete(s.on);
    }
    s.id = 0;
    s.on = null;
  }
  function sync(a, s, is) {
    var e = s.effect && F.get(s.effect), t = e && e.t;
    var both = t && t.fill === 'both', shows = is === 'running' || is === 'paused' || is === 'finished' && t && (both || t.fill === (s.rate < 0 ? 'backwards' : 'forwards'));
    if (!e || !shows || s.gone) return drop(a, s);
    var flags = WAYS.indexOf(t.direction) | (both || t.fill === 'backwards' ? 4 : 0) | (both || t.fill === 'forwards' ? 8 : 0);
    // An animation that ended holds its last time.
    var id = wa(0, s.id, e.target || document.documentElement, s.id ? undefined : e.pseudo || !e.target ? '' : steps(e), s.hold === null ? s.start : NaN, s.hold === null ? NaN : s.hold, s.rate, t.delay, t.endDelay, dur(t), t.iterations, t.iterationStart, flags, t.easing);
    if (s.id) return;
    // Too many live: it ends at once.
    if (!id) return void P.resolve().then(function () { if (state(s) === 'running' && isFinite(endOf(s))) a.finish(); });
    s.id = id;
    s.on = e.target;
    live.set(id, a);
    var l = byTarget.get(e.target);
    if (l) l.push(a); else if (e.target) byTarget.set(e.target, [a]);
    if (live.size > sweepAt) sweep();
  }
  // Endless animations of elements that left the document: nothing else would let them go.
  function sweep() {
    live.forEach(function (a) {
      var s = A.get(a);
      if (!(s.on && s.on.isConnected) && (s.start === null || endOf(s) === Infinity)) drop(a, s);
    });
    sweepAt = Math.max(256, live.size * 2);
  }
  function names(a) {
    var out = new Set();
    F.get(A.get(a).effect).frames.forEach(function (k) { for (var p in k.v) out.add(css(p)); });
    return out;
  }
  // "Remove replaced animations": the ones that ended before and show nothing under the later ones.
  function replace(target) {
    var l = byTarget.get(target);
    if (!l || l.length < 2) return;
    var ended = l.filter(function (a) { return state(A.get(a)) === 'finished'; }).sort(byOrder), seen = {};
    for (var i = ended.length - 1; i >= 0; i--) {
      var a = ended[i], s = A.get(a), mine = names(a), key = F.get(s.effect).pseudo || '', over = seen[key] || (seen[key] = new Set()), hidden = i < ended.length - 1 && !s.keep;
      mine.forEach(function (p) { if (!over.has(p)) hidden = false; });
      if (hidden) {
        s.gone = true;
        drop(a, s);
        fire(a, s, 'remove', cur(s));
      } else mine.forEach(function (p) { over.add(p); });
    }
  }
  // `own`: from now on `animation-play-state` does not count.
  function play(a, s, own) {
    var t = cur(s), end = endOf(s);
    if (s.rate >= 0 && (t === null || t < 0 || t >= end)) s.hold = 0;
    else if (s.rate < 0 && (t === null || t <= 0 || t > end)) {
      if (end === Infinity) throw err("Failed to execute 'play' on 'Animation': Cannot play reversed Animation with infinite target effect end.", 'InvalidStateError');
      s.hold = end;
    }
    if (s.hold !== null) {
      s.start = now() - (s.rate ? s.hold / s.rate : 0);
      if (s.rate) s.hold = null;
    }
    s.own = own;
    update(a, s, false);
  }
  function stop(a, s) {
    if (cur(s) !== null) {
      if (!s.settled) s.rej(err('The user aborted a request.', 'AbortError'));
      fresh(s);
      fire(a, s, 'cancel', null);
    }
    s.start = s.hold = null;
    drop(a, s, true);
  }

  // ---- the CSS transitions and animations

  // The state of `a`, with the time that the engine has.
  function me(a) {
    var s = of(A, a);
    if (s.css) pull(a, s, false);
    return s;
  }
  function unlink(s) {
    byCss.delete(s.css);
    s.css = 0;
    s.shell = 0;
  }
  function pull(a, s, ended) {
    var v = wa(7, s.css);
    if (!v) {
      // The page changed: it is cancelled.
      unlink(s);
      return stop(a, s);
    }
    if (s.shell) return;
    if (!s.rate) s.hold = v[1];
    else {
      s.start = v[0];
      s.hold = v[1];
    }
    // The time of the task can miss the end by a rounding error.
    var end = s.rate > 0 ? endOf(s) : 0, near = ended && s.start !== null && Math.abs(cur(s) - end) < 0.01;
    if (near) s.hold = end;
    update(a, s, near, true);
  }
  function camel(p) { return p.slice(0, 2) === '--' ? p : p === 'float' ? 'cssFloat' : p.replace(/^-(?=webkit)/, '').replace(/-([a-z])/g, function (m, c) { return c.toUpperCase(); }); }
  // The object of the entry `id` at the element `el`: the same one each time.
  function object(id, el) {
    var a = byCss.get(id), d;
    if (a) return a;
    // Kind, delay, duration, count, fill and direction, name, timing function, then the values: place, timing function, composite mode, property, value.
    d = wa(10, id);
    var l = [], e = new KeyframeEffect(el, null), f = F.get(e), at = {};
    for (var i = 7; i < d.length; i += 5) {
      var key = d.slice(i, i + 3).join(), k = at[key];
      if (!k) l.push(k = at[key] = { offset: +d[i], at: +d[i], easing: d[i + 1], composite: d[i + 2], v: {} });
      k.v[camel(d[i + 3])] = d[i + 4];
    }
    f.frames = l.sort(function (a, b) { return a.at - b.at; });
    f.t = { delay: d[1], endDelay: 0, fill: d[0] ? ['none', 'backwards', 'forwards', 'both'][d[4] >> 2] : 'backwards', iterationStart: 0, iterations: d[3], duration: d[2], direction: WAYS[d[4] & 3], easing: d[6] };
    a = new (d[0] ? CSSAnimation : CSSTransition)(byCss);
    var s = A.get(a);
    s.css = id;
    s.title = d[5];
    s.effect = e;
    f.anim = a;
    byCss.set(id, a);
    pull(a, s, false);
    return a;
  }
  // The ones of the element `el`, or all for whose element `ok` says yes.
  function styled(el, ok) {
    for (var v = wa(6, el), out = [], i = 0; i < v.length; i += 2) if (!ok || ok(v[i + 1])) out.push(object(v[i], v[i + 1]));
    return out;
  }
  function byOrder(a, b) { return A.get(a).n - A.get(b).n; }

  class AnimationPlaybackEvent extends Event {
    constructor(type, o) {
      super(type, o);
      var c = o && o.currentTime, t = o && o.timelineTime;
      Object.defineProperties(this, { currentTime: { value: c == null ? null : +c, enumerable: true }, timelineTime: { value: t == null ? null : +t, enumerable: true } });
    }
  }
  class Animation extends EventTarget {
    constructor(effect, line) {
      super();
      if (effect != null && !F.has(effect)) throw new TypeError("Failed to construct 'Animation': parameter 1 is not of type 'AnimationEffect'.");
      var s = { n: ++order, id: 0, css: 0, shell: 0, own: false, on: null, start: null, hold: null, rate: 1, name: '', effect: null, line: line === undefined ? document.timeline : line, h: {}, gone: false, keep: false };
      fresh(s);
      A.set(this, s);
      if (effect != null) this.effect = effect;
    }
    get effect() { return of(A, this).effect; }
    set effect(v) {
      var s = me(this), e = v == null ? null : of(F, v);
      if (s.effect === (v || null)) return;
      drop(this, s);
      if (s.effect) F.get(s.effect).anim = null;
      if (e && e.anim) e.anim.effect = null;
      s.effect = v || null;
      if (e) e.anim = this;
      update(this, s, false);
    }
    get timeline() { return of(A, this).line; }
    set timeline(v) { of(A, this).line = v; }
    get id() { return of(A, this).name; }
    set id(v) { of(A, this).name = String(v); }
    get overallProgress() {
      var s = me(this), t = cur(s), end = endOf(s);
      return t === null ? null : end ? Math.min(Math.max(t / end, 0), 1) : t < 0 ? 0 : 1;
    }
    get playState() { return state(me(this)); }
    get pending() { of(A, this); return false; }
    get replaceState() { var s = me(this); return s.gone ? 'removed' : s.keep ? 'persisted' : 'active'; }
    get ready() { of(A, this); return P.resolve(this); }
    get finished() { return me(this).done; }
    get startTime() { return me(this).start; }
    set startTime(v) {
      var s = me(this), t = cur(s);
      if (v == null || s.start === null) s.own = true;
      s.start = v == null ? null : +v;
      if (s.start === null) s.hold = t;
      else if (s.rate) s.hold = null;
      update(this, s, true);
    }
    get currentTime() { return cur(me(this)); }
    set currentTime(v) {
      var s = me(this);
      if (v == null) {
        if (cur(s) !== null) throw new TypeError("Failed to set the 'currentTime' property on 'Animation': currentTime may not be changed from resolved to unresolved");
        return;
      }
      if (s.hold !== null || s.start === null || !s.rate) s.hold = +v;
      else s.start = now() - v / s.rate;
      update(this, s, true);
    }
    get playbackRate() { return me(this).rate; }
    set playbackRate(r) {
      var s = me(this), t = cur(s);
      if (!isFinite(r = +r)) throw new TypeError("Failed to set the 'playbackRate' property on 'Animation': The provided double value is non-finite.");
      s.rate = r;
      if (t !== null) {
        s.hold = t;
        update(this, s, true);
      }
    }
    updatePlaybackRate(r) { this.playbackRate = r; }
    play() { play(this, me(this), true); }
    pause() {
      var s = me(this), t = cur(s), end = endOf(s);
      s.own = true;
      if (t === null && s.rate < 0 && end === Infinity) throw err("Failed to execute 'pause' on 'Animation': Cannot play reversed Animation with infinite target effect end.", 'InvalidStateError');
      s.hold = t !== null ? t : s.rate >= 0 ? 0 : end;
      s.start = null;
      update(this, s, false);
    }
    reverse() {
      var s = me(this), t = cur(s), own = s.own || s.start === null;
      s.rate = -s.rate;
      if (t !== null && s.start !== null) s.hold = t;
      try { play(this, s, own); } catch (e) {
        s.rate = -s.rate;
        if (s.start !== null) s.hold = null;
        throw e;
      }
    }
    finish() {
      var s = me(this), end = endOf(s);
      if (!s.rate || s.rate > 0 && end === Infinity) throw err("Failed to execute 'finish' on 'Animation': Cannot finish Animation with " + (s.rate ? 'an infinite target effect end.' : 'a playbackRate of 0.'), 'InvalidStateError');
      s.hold = s.rate > 0 ? end : 0;
      s.start = now() - s.hold / s.rate;
      update(this, s, true);
    }
    cancel() {
      stop(this, me(this));
    }
    persist() {
      var s = me(this);
      s.keep = true;
      if (s.gone) {
        s.gone = false;
        update(this, s, false);
      }
    }
    commitStyles() {
      var s = me(this), e = s.effect && F.get(s.effect), was = s.gone;
      if (!e || !e.target || e.pseudo || !e.target.style) throw err("Failed to execute 'commitStyles' on 'Animation': Animation effect cannot be committed.", 'NoModificationAllowedError');
      // One that was replaced shows its values again for the read.
      if (was) {
        s.gone = false;
        sync(this, s, state(s));
      }
      var v = s.id || s.css ? wa(3, s.id || s.css) : [];
      if (was) {
        s.gone = true;
        drop(this, s);
      }
      for (var i = 0; i < v.length; i += 2) e.target.style.setProperty(v[i], v[i + 1]);
    }
  }
  class CSSTransition extends Animation {
    constructor(key) {
      if (key !== byCss) throw new TypeError("Failed to construct 'CSSTransition': Illegal constructor");
      super();
    }
    get transitionProperty() { return of(A, this).title; }
  }
  class CSSAnimation extends Animation {
    constructor(key) {
      if (key !== byCss) throw new TypeError("Failed to construct 'CSSAnimation': Illegal constructor");
      super();
    }
    get animationName() { return of(A, this).title; }
  }
  ['finish', 'cancel', 'remove'].forEach(function (n) {
    Object.defineProperty(Animation.prototype, 'on' + n, {
      get: function () { return of(A, this).h[n] || null; },
      set: function (f) {
        var h = of(A, this).h;
        if (!(n in h)) this.addEventListener(n, function (e) { if (h[n]) return h[n].call(this, e); });
        h[n] = typeof f === 'function' ? f : null;
      },
      enumerable: true, configurable: true
    });
  });

  class AnimationTimeline {
    constructor() { if (new.target === AnimationTimeline) throw new TypeError('Illegal constructor'); }
    get currentTime() { return now() - of(F, this).origin; }
  }
  class DocumentTimeline extends AnimationTimeline {
    constructor(o) { super(); F.set(this, { origin: +(o && o.originTime) || 0 }); }
  }
  var line = new DocumentTimeline();
  Object.defineProperty(Document.prototype, 'timeline', { get: function timeline() { return line; }, enumerable: true, configurable: true });
  [Animation, CSSTransition, CSSAnimation, AnimationEffect, KeyframeEffect, AnimationPlaybackEvent, AnimationTimeline, DocumentTimeline].forEach(function (c) {
    Object.getOwnPropertyNames(c.prototype).forEach(function (n) { if (n !== 'constructor') Object.defineProperty(c.prototype, n, { enumerable: true }); });
    Object.defineProperty(c.prototype, Symbol.toStringTag, { value: c.name, configurable: true });
    Object.defineProperty(globalThis, c.name, { value: c, writable: true, configurable: true });
  });

  function method(o, name, f) { Object.defineProperty(o, name, { value: f, writable: true, enumerable: true, configurable: true }); }
  method(Element.prototype, 'animate', function animate(keyframes, options) {
    if (arguments.length < 1) throw new TypeError("Failed to execute 'animate' on 'Element': 1 argument required, but only 0 present.");
    var a = new Animation(new KeyframeEffect(this, keyframes, options), options && options.timeline);
    if (options && options.id !== undefined) a.id = options.id;
    a.play();
    return a;
  });
  function list(l) {
    return l.filter(function (a) { return A.get(a).id; }).sort(byOrder);
  }
  method(Element.prototype, 'getAnimations', function getAnimations(o) {
    var root = this, inside = function (el) { return root.contains(el); };
    if (o && o.subtree) return styled(undefined, inside).concat(list(Array.from(live.values()).filter(function (a) { return A.get(a).on && inside(A.get(a).on); })));
    return styled(root).concat(list((byTarget.get(root) || []).filter(function (a) { return !F.get(A.get(a).effect).pseudo; })));
  });
  [Document, ShadowRoot].forEach(function (c) {
    method(c.prototype, 'getAnimations', function getAnimations() {
      var root = this, inside = function (el) { return el.getRootNode() === root; };
      return styled(undefined, inside).concat(list(Array.from(live.values()).filter(function (a) { return A.get(a).on && inside(A.get(a).on); })));
    });
  });

  // The host calls it: the animation `id` came to its end. All the ones of the element that end now do so before the page hears of one.
  // A CSS entry ended or was cancelled, and its CSS event comes next. 0: it is out.
  return function (id) {
    if (!id) {
      var l = late;
      late = null;
      if (l) l.forEach(function (f) { f(); });
      return;
    }
    var a = byCss.get(id), on;
    if (a) {
      var s = A.get(a);
      late = [];
      pull(a, s, true);
      if (s.css) {
        if (!(a instanceof CSSAnimation)) unlink(s);
        return;
      }
      // A cancel: its event comes first.
      late.forEach(function (f) { P.resolve().then(f); });
      late = null;
      return;
    }
    a = live.get(id);
    on = a && A.get(a).on;
    if (!a) return;
    (on ? byTarget.get(on).slice() : [a]).forEach(function (a) {
      var s = A.get(a), end = s.rate > 0 ? endOf(s) : 0;
      if (s.start === null || s.hold !== null || !s.rate) return;
      // The time of the task can miss the end by a rounding error.
      var near = Math.abs(cur(s) - end) < 0.01;
      if (near) s.hold = end;
      if (near || state(s) === 'finished') update(a, s, near, true);
    });
    if (on) replace(on);
  };
})
