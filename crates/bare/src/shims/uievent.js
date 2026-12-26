// `UIEvent` and `WheelEvent` (UI Events). Made at the first read of one of the names (`browser_shims.rs`). From then on `UIEvent` is the
// parent of `MouseEvent`, `KeyboardEvent`, `InputEvent` and `FocusEvent`. Those keep their own `view` and `detail`.
// Gaps: the wheel of the window fires no `wheel` event, and `initUIEvent` does not exist.
(function () {
  'use strict';
  var U = new WeakMap();
  var W = new WeakMap();
  function get(map, o) { var s = map.get(o); if (!s) throw new TypeError('Illegal invocation'); return s; }
  // An event that this constructor did not make (a `FocusEvent`, or an event of the window) has no entry. The getter of `type` throws for no event.
  var type = Object.getOwnPropertyDescriptor(Event.prototype, 'type').get;
  function ui(o) { var s = U.get(o); if (!s) { type.call(o); s = { view: o.isTrusted ? window : null, detail: 0 }; } return s; }
  function need(name, n) { if (n < 1) throw new TypeError("Failed to construct '" + name + "': 1 argument required, but only 0 present."); }
  class UIEvent extends Event {
    constructor(type, init = null) {
      need('UIEvent', arguments.length);
      super(type, init);
      var i = init === null ? {} : init, v = i.view;
      if (v != null && v !== window) throw new TypeError("Failed to construct 'UIEvent': Failed to read the 'view' property from 'UIEventInit': Failed to convert value to 'Window'.");
      U.set(this, { view: v == null ? null : v, detail: i.detail | 0 });
    }
    get view() { return ui(this).view; }
    get detail() { return ui(this).detail; }
    get which() { ui(this); return 0; }
    get sourceCapabilities() { ui(this); return null; }
  }
  function num(i, k) {
    var v = i[k];
    v = v === undefined ? 0 : +v;
    if (v - v !== 0) throw new TypeError("Failed to construct 'WheelEvent': Failed to read the '" + k + "' property from 'WheelEventInit': The provided double value is non-finite.");
    return v;
  }
  class WheelEvent extends MouseEvent {
    constructor(type, init = null) {
      need('WheelEvent', arguments.length);
      super(type, init);
      var i = init === null ? {} : init;
      var s = { mode: i.deltaMode >>> 0, x: num(i, 'deltaX'), y: num(i, 'deltaY'), z: num(i, 'deltaZ'), wx: i.wheelDeltaX | 0, wy: i.wheelDeltaY | 0 };
      W.set(this, s);
    }
    get deltaX() { var s = get(W, this); return s.x || -s.wx || 0; }
    get deltaY() { var s = get(W, this); return s.y || -s.wy || 0; }
    get deltaZ() { return get(W, this).z; }
    get deltaMode() { return get(W, this).mode; }
    get wheelDeltaX() { var s = get(W, this); return s.wx || s.x | 0; }
    get wheelDeltaY() { var s = get(W, this); return s.wy || s.y | 0; }
    get wheelDelta() { return this.wheelDeltaY || this.wheelDeltaX; }
  }
  ['PIXEL', 'LINE', 'PAGE'].forEach(function (n, i) {
    var d = { value: i, enumerable: true };
    Object.defineProperty(WheelEvent, 'DOM_DELTA_' + n, d);
    Object.defineProperty(WheelEvent.prototype, 'DOM_DELTA_' + n, d);
  });
  [UIEvent, WheelEvent].forEach(function (c) {
    Object.getOwnPropertyNames(c.prototype).forEach(function (k) { if (k !== 'constructor') Object.defineProperty(c.prototype, k, { enumerable: true }); });
    Object.defineProperty(c.prototype, Symbol.toStringTag, { value: c.name, configurable: true });
    Object.defineProperty(globalThis, c.name, { value: c, writable: true, enumerable: false, configurable: true });
  });
  [MouseEvent, KeyboardEvent, InputEvent, FocusEvent].forEach(function (c) {
    Object.setPrototypeOf(c, UIEvent);
    Object.setPrototypeOf(c.prototype, UIEvent.prototype);
  });
})()
