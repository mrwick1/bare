// `Touch` and `TouchEvent` (Touch Events, W3C Recommendation 2013), with one finger: no multi-touch, no swipe, no pinch. The page has them only
// with touch emulation (`browser_shims::define`). `touches`, `targetTouches` and `changedTouches` are frozen arrays of `Touch` objects, not
// `TouchList`s. Not compared with a real browser.
(function () {
  var F = new WeakMap();
  function num(init, name, def) {
    var v = init[name];
    return v === undefined ? def : +v;
  }
  class Touch {
    constructor(init) {
      if (arguments.length < 1) throw new TypeError("Failed to construct 'Touch': 1 argument required, but only 0 present.");
      if (init == null || typeof init !== 'object') throw new TypeError("Failed to construct 'Touch': The provided value is not of type 'TouchInit'.");
      if (init.identifier === undefined) throw new TypeError("Failed to construct 'Touch': Failed to read the 'identifier' property from 'TouchInit': Required member is undefined.");
      if (!(init.target instanceof EventTarget)) throw new TypeError("Failed to construct 'Touch': Failed to read the 'target' property from 'TouchInit': Required member is undefined.");
      var cx = num(init, 'clientX', 0), cy = num(init, 'clientY', 0);
      F.set(this, {
        identifier: init.identifier | 0, target: init.target, clientX: cx, clientY: cy,
        screenX: num(init, 'screenX', 0), screenY: num(init, 'screenY', 0),
        pageX: num(init, 'pageX', cx), pageY: num(init, 'pageY', cy),
        radiusX: num(init, 'radiusX', 0), radiusY: num(init, 'radiusY', 0), rotationAngle: num(init, 'rotationAngle', 0), force: num(init, 'force', 0)
      });
    }
  }
  ['identifier', 'target', 'clientX', 'clientY', 'screenX', 'screenY', 'pageX', 'pageY', 'radiusX', 'radiusY', 'rotationAngle', 'force'].forEach(function (k) {
    Object.defineProperty(Touch.prototype, k, { get: function () { var s = F.get(this); if (!s) throw new TypeError('Illegal invocation'); return s[k]; }, enumerable: true, configurable: true });
  });
  Object.defineProperty(Touch.prototype, Symbol.toStringTag, { value: 'Touch', configurable: true });

  var L = new WeakMap();
  function list(v, what) {
    if (v === undefined) return Object.freeze([]);
    var a = Array.from(v);
    a.forEach(function (t) { if (!F.has(t)) throw new TypeError("Failed to construct 'TouchEvent': Failed to read the '" + what + "' property from 'TouchEventInit': Failed to convert value to 'Touch'."); });
    return Object.freeze(a);
  }
  class TouchEvent extends Event {
    constructor(type, init) {
      if (arguments.length < 1) throw new TypeError("Failed to construct 'TouchEvent': 1 argument required, but only 0 present.");
      super(type, init);
      var i = init == null ? {} : init;
      L.set(this, {
        touches: list(i.touches, 'touches'), targetTouches: list(i.targetTouches, 'targetTouches'), changedTouches: list(i.changedTouches, 'changedTouches'),
        ctrlKey: !!i.ctrlKey, shiftKey: !!i.shiftKey, altKey: !!i.altKey, metaKey: !!i.metaKey
      });
    }
  }
  ['touches', 'targetTouches', 'changedTouches', 'ctrlKey', 'shiftKey', 'altKey', 'metaKey'].forEach(function (k) {
    Object.defineProperty(TouchEvent.prototype, k, { get: function () { var s = L.get(this); if (!s) throw new TypeError('Illegal invocation'); return s[k]; }, enumerable: true, configurable: true });
  });
  Object.defineProperty(TouchEvent.prototype, Symbol.toStringTag, { value: 'TouchEvent', configurable: true });
  [['Touch', Touch], ['TouchEvent', TouchEvent]].forEach(function (p) {
    Object.defineProperty(globalThis, p[0], { value: p[1], writable: true, enumerable: false, configurable: true });
  });

  // What the host calls: the `touchstart`, `touchmove`, `touchend` or `touchcancel` of one finger. `x`, `y`: client; `px`, `py`: page.
  return function (type, target, x, y, px, py) {
    var t = new Touch({ identifier: 0, target: target, clientX: x, clientY: y, screenX: x, screenY: y, pageX: px, pageY: py, radiusX: 1, radiusY: 1, force: type === 'touchend' ? 0 : 1 });
    var on = type !== 'touchend' && type !== 'touchcancel';
    return new TouchEvent(type, { bubbles: true, cancelable: type !== 'touchcancel', composed: true, touches: on ? [t] : [], targetTouches: on ? [t] : [], changedTouches: [t] });
  };
})()
