// `navigator.geolocation` (Geolocation API, W3C Recommendation 2022): `Geolocation`, `GeolocationPosition`, `GeolocationCoordinates` and
// `GeolocationPositionError`. The position and the permission come from the emulation of the session (`browser_geolocation.rs`); there is
// no device. A result is given in a later task (a timer of 0 ms). `timeout` and `maximumAge` are read and not used. Not compared with a
// real browser.
(function () {
  var later = setTimeout;
  var host, nextId = 1, watchers = new Map();
  var token = {};
  function illegal() { throw new TypeError('Illegal constructor'); }

  class GeolocationCoordinates {
    constructor(t, v) {
      if (t !== token) illegal();
      Object.defineProperty(this, '_', { value: v });
    }
    toJSON() {
      var o = {};
      ['accuracy', 'latitude', 'longitude', 'altitude', 'altitudeAccuracy', 'heading', 'speed'].forEach(function (k) { o[k] = this[k]; }, this);
      return o;
    }
  }
  ['accuracy', 'latitude', 'longitude', 'altitude', 'altitudeAccuracy', 'heading', 'speed'].forEach(function (k) {
    Object.defineProperty(GeolocationCoordinates.prototype, k, { get: function () { return this._[k]; }, enumerable: true, configurable: true });
  });
  Object.defineProperty(GeolocationCoordinates.prototype, Symbol.toStringTag, { value: 'GeolocationCoordinates', configurable: true });

  class GeolocationPosition {
    constructor(t, c, ts) {
      if (t !== token) illegal();
      Object.defineProperty(this, '_', { value: { coords: c, timestamp: ts } });
    }
    toJSON() { return { coords: this.coords.toJSON(), timestamp: this.timestamp }; }
  }
  ['coords', 'timestamp'].forEach(function (k) {
    Object.defineProperty(GeolocationPosition.prototype, k, { get: function () { return this._[k]; }, enumerable: true, configurable: true });
  });
  Object.defineProperty(GeolocationPosition.prototype, Symbol.toStringTag, { value: 'GeolocationPosition', configurable: true });

  class GeolocationPositionError {
    constructor(t, code, message) {
      if (t !== token) illegal();
      Object.defineProperty(this, '_', { value: { code: code, message: message } });
    }
  }
  ['code', 'message'].forEach(function (k) {
    Object.defineProperty(GeolocationPositionError.prototype, k, { get: function () { return this._[k]; }, enumerable: true, configurable: true });
  });
  [['PERMISSION_DENIED', 1], ['POSITION_UNAVAILABLE', 2], ['TIMEOUT', 3]].forEach(function (c) {
    Object.defineProperty(GeolocationPositionError, c[0], { value: c[1], enumerable: true });
    Object.defineProperty(GeolocationPositionError.prototype, c[0], { value: c[1], enumerable: true });
  });
  Object.defineProperty(GeolocationPositionError.prototype, Symbol.toStringTag, { value: 'GeolocationPositionError', configurable: true });

  // The result now: a position, or the error that the permission and the position give. `host()` gives `[0, latitude, longitude, accuracy]`,
  // or `[1]` (denied), `[2]` (no position), `[3]` (not a secure context).
  function result() {
    var r = host();
    if (r[0] === 0) {
      var c = new GeolocationCoordinates(token, { accuracy: r[3], latitude: r[1], longitude: r[2], altitude: null, altitudeAccuracy: null, heading: null, speed: null });
      return { ok: new GeolocationPosition(token, c, Date.now()) };
    }
    var msg = r[0] === 3 ? 'Only secure origins are allowed (see: https://goo.gl/Y0ZkNV).' : r[0] === 2 ? 'Position unavailable' : 'User denied Geolocation';
    return { err: new GeolocationPositionError(token, r[0] === 2 ? 2 : 1, msg) };
  }
  function deliver(ok, err) {
    var r = result();
    if (r.ok) ok(r.ok);
    else if (err) err(r.err);
  }
  function callbacks(who, ok, err) {
    if (typeof ok !== 'function') throw new TypeError("Failed to execute '" + who + "' on 'Geolocation': The callback provided as parameter 1 is not a function.");
    if (err != null && typeof err !== 'function') throw new TypeError("Failed to execute '" + who + "' on 'Geolocation': The callback provided as parameter 2 is not a function.");
  }

  class Geolocation {
    constructor(t) { if (t !== token) illegal(); }
    getCurrentPosition(ok, err) {
      callbacks('getCurrentPosition', ok, err);
      later(function () { deliver(ok, err); }, 0);
    }
    watchPosition(ok, err) {
      callbacks('watchPosition', ok, err);
      var id = nextId++;
      watchers.set(id, [ok, err]);
      later(function () { if (watchers.has(id)) deliver(ok, err); }, 0);
      return id;
    }
    clearWatch(id) { watchers.delete(+id | 0); }
  }
  Object.defineProperty(Geolocation.prototype, Symbol.toStringTag, { value: 'Geolocation', configurable: true });

  [Geolocation, GeolocationPosition, GeolocationCoordinates, GeolocationPositionError].forEach(function (c) {
    Object.defineProperty(globalThis, c.name, { value: c, writable: true, configurable: true });
  });

  var g = new Geolocation(token);
  // The install function: it takes the native `host`, and gives the object of `navigator.geolocation` and the function that calls each watcher again (the emulation changed).
  return function (h) {
    host = h;
    return { g: g, update: function () { watchers.forEach(function (w) { deliver(w[0], w[1]); }); } };
  };
})()
