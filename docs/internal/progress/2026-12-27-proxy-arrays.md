# A `Proxy` of an array is an array for the built-ins

2026-12-27. Branch `fix/proxy-arrays`, base `dd3c87c0b`.

## The bug

`Array.isArray(new Proxy([], {}))` was true, but other built-ins did not see the array. `[1].concat(proxy)` added the proxy as one item. `JSON.stringify(proxy)` gave `{"0":…}`. `Object.prototype.toString` gave `[object Object]`.

Vue wraps each array of a page in a `Proxy`. The footer of vuejs.org lost 4 of its 8 columns because of this.

## What changed

- `Array.prototype.concat`, `JSON.stringify`, the replacer list, the reviver of `JSON.parse` and `Object.prototype.toString` use the `IsArray` rule of the specification. A revoked `Proxy` throws a `TypeError`.
- `Symbol.isConcatSpreadable` exists, and `concat` obeys it. A page that never makes the symbol pays no lookup for it.

The tests are in `proxy_array_tests.rs`.

## Cost

COST

Not tested: the full test262 run, Miri (no unsafe module changed).
