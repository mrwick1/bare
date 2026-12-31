// `CSSTransition` and `CSSAnimation`: the objects of the CSS transitions and animations (css-transitions-2, css-animations-2). The source gives a
// function; `shims/animation.js` calls it with its own functions, and gets the ones for these objects.
//
// The time of an entry is in the engine (`browser_motion_list.rs`), which shows it and sends its CSS events. Its object is made at the first
// `getAnimations()` that gives it, and asks for the time at each use (`pull`). A change of a script goes to the engine (`put`).
// `s.css.shell`: 1 after a cancel (a script can play it again), 2 when a script changed the effect. `shims/animation.js` then shows it as any other
// animation, it sends no CSS event, and it ends when the element drops the name.
(function (I) {
  'use strict';
  var wa = I.wa, A = I.A, F = I.F, Animation = I.Animation, cur = I.cur, byCss = new Map();
  function made(name, key) { if (key !== byCss) throw new TypeError("Failed to construct '" + name + "': Illegal constructor"); }
  function title(a) {
    var s = A.get(a);
    if (!s) throw new TypeError('Illegal invocation');
    return s.title;
  }
  class CSSTransition extends Animation {
    constructor(key) { made('CSSTransition', key); super(); }
    get transitionProperty() { return title(this); }
  }
  class CSSAnimation extends Animation {
    constructor(key) { made('CSSAnimation', key); super(); }
    get animationName() { return title(this); }
  }
  [CSSTransition, CSSAnimation].forEach(I.expose);

  function unlink(s) {
    byCss.delete(s.css.id);
    s.css = null;
  }
  // Take the time of the engine. `ended`: the engine says that it is at its end.
  function pull(a, s, ended) {
    var v = wa(7, s.css.id);
    if (!v) {
      // The page changed: it is cancelled.
      unlink(s);
      return I.stop(a, s);
    }
    if (s.css.shell) return;
    if (s.rate) s.start = v[0];
    s.hold = v[1];
    // The time of the task can miss the end by a rounding error.
    var end = s.rate > 0 ? I.endOf(s) : 0, near = ended && s.start !== null && Math.abs(cur(s) - end) < 0.01;
    if (near) s.hold = end;
    I.update(a, s, near, true);
  }
  // Give the engine the time of `s`, or the time at which it stands. `false`: it is not the engine that shows it.
  function put(s, quiet) {
    if (s.css.shell > 1) return false;
    if (quiet) return true;
    s.css.shell = 0;
    var stands = s.start === null || !s.rate;
    wa(8, s.css.id, stands ? NaN : I.now() - cur(s) / s.rate, stands ? cur(s) : NaN, s.rate, s.css.own ? 1 : 0);
    return true;
  }
  // `cancel`: it sends its `*cancel` event.
  function drop(s, cancel) {
    var to = cancel ? 1 : 2;
    if (s.css.shell >= to) return;
    wa(9, s.css.id, cancel ? 1 : 0);
    if (s.css.keeps) s.css.shell = to; else unlink(s);
  }
  function camel(p) { return p.slice(0, 2) === '--' ? p : p.replace(/^-(?=webkit)/, '').replace(/-([a-z])/g, function (m, c) { return c.toUpperCase(); }); }
  // The object of the entry `id` at the element `el`: the same one each time.
  function object(id, el) {
    var a = byCss.get(id);
    if (a) return a;
    // Kind, delay, duration, count, fill and direction, name, timing function, then the values: place, timing function, composite mode, property, value.
    var d = wa(10, id), l = [], at = {}, e = new I.KeyframeEffect(el, null), f = F.get(e);
    for (var i = 7; i < d.length; i += 5) {
      var key = d.slice(i, i + 3).join(), k = at[key];
      if (!k) l.push(k = at[key] = { offset: +d[i], at: +d[i], easing: d[i + 1], composite: d[i + 2], v: {} });
      k.v[camel(d[i + 3])] = d[i + 4];
    }
    f.frames = l.sort(function (a, b) { return a.at - b.at; });
    f.t = { delay: d[1], endDelay: 0, fill: d[0] ? ['none', 'backwards', 'forwards', 'both'][d[4] >> 2] : 'backwards', iterationStart: 0, iterations: d[3], duration: d[2], direction: I.WAYS[d[4] & 3], easing: d[6] };
    a = new (d[0] ? CSSAnimation : CSSTransition)(byCss);
    var s = A.get(a);
    s.css = { id: id, shell: 0, own: false, keeps: !!d[0] };
    s.title = d[5];
    s.effect = e;
    f.anim = a;
    byCss.set(id, a);
    pull(a, s, false);
    return a;
  }
  return {
    pull: pull, put: put, drop: drop,
    // `v`: numbers and elements.
    list: function (v, ok) {
      for (var out = [], i = 0; i < v.length; i += 2) if (!ok || ok(v[i + 1])) out.push(object(v[i], v[i + 1]));
      return out;
    },
    // The engine says that `id` ended or was cancelled: its CSS event comes next. 0: it is out, and the `finish` event can go.
    told: function (id) {
      if (!id) {
        I.flush(false);
        return true;
      }
      var a = byCss.get(id), s = a && A.get(a);
      if (!a) return false;
      I.hold();
      pull(a, s, true);
      // A cancel: its own event comes before the one of CSS.
      if (!s.css) I.flush(true);
      else if (!s.css.keeps) unlink(s);
      return true;
    }
  };
})
