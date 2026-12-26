const CASES = {
  chain: () => [WheelEvent.__proto__ === MouseEvent, MouseEvent.__proto__ === UIEvent, UIEvent.__proto__ === Event, KeyboardEvent.__proto__ === UIEvent, InputEvent.__proto__ === UIEvent, FocusEvent.__proto__ === UIEvent, WheelEvent.length, UIEvent.length, WheelEvent.name].join(),
  tests: () => { const e = new MouseEvent('click', { detail: 3 }); return [e instanceof UIEvent, new KeyboardEvent('keydown') instanceof UIEvent, new PointerEvent('x') instanceof UIEvent, new FocusEvent('focus') instanceof UIEvent, new Event('x') instanceof UIEvent, e.detail].join(); },
  wheel: () => { const e = new WheelEvent('wheel', { deltaX: 1.5, deltaY: -20, deltaZ: 2, deltaMode: 1, clientX: 7, ctrlKey: true, bubbles: true }); return [e.type, e.deltaX, e.deltaY, e.deltaZ, e.deltaMode, e.wheelDelta, e.wheelDeltaX, e.wheelDeltaY, e.clientX, e.ctrlKey, e.bubbles, e.view, e.detail, String(e)].join(); },
  plain: () => { const e = new WheelEvent('wheel'); return [e.deltaX, e.deltaY, e.deltaMode, e.wheelDelta, Object.is(e.deltaX, 0), WheelEvent.DOM_DELTA_LINE, e.DOM_DELTA_PAGE].join(); },
  legacy: () => { const e = new WheelEvent('wheel', { wheelDeltaX: 5, wheelDeltaY: 120 }); return [e.deltaX, e.deltaY, e.wheelDelta, e.wheelDeltaX, e.wheelDeltaY].join(); },
  ui: () => { const e = new UIEvent('x', { detail: 4.7, view: window }); return [e.detail, e.view === window, e.which, e.sourceCapabilities, String(e), new UIEvent('x').view].join(); },
  errors: () => [() => new WheelEvent(), () => new UIEvent(), () => new WheelEvent('x', { deltaY: NaN }), () => new UIEvent('x', { view: 1 }), () => WheelEvent('x'), () => WheelEvent.prototype.deltaY].map(f => { try { return f(); } catch (e) { return e.name; } }).join(),
  dispatch: () => { let got = ''; document.body.onwheel = e => got += e.deltaY; document.body.dispatchEvent(new WheelEvent('wheel', { deltaY: 9 })); return got; },
};
