# A `Proxy` of an array is an array for the built-ins, and `Object.groupBy` exists

2026-12-27. Branch `fix/proxy-arrays`, base `dd3c87c0b`.

## The bug

`Array.isArray(new Proxy([], {}))` was true, but other built-ins did not see the array. `[1].concat(proxy)` added the proxy as one item. `JSON.stringify(proxy)` gave `{"0":…}`. `Object.prototype.toString` gave `[object Object]`.

Vue wraps each array of a page in a `Proxy`. The footer of vuejs.org lost 4 of its 8 columns because of this.

`Object.groupBy` and `Map.groupBy` did not exist. A test of the array built-ins with a `Proxy` showed it.

## What changed

- `Array.prototype.concat`, `JSON.stringify`, the replacer list, the reviver of `JSON.parse` and `Object.prototype.toString` use the `IsArray` rule of the specification. A revoked `Proxy` throws a `TypeError`.
- `Symbol.isConcatSpreadable` exists, and `concat` obeys it. A page that never makes the symbol pays no lookup for it.

- `Object.groupBy` and `Map.groupBy` exist. They are in the lazy prelude, so a page that does not use them pays nothing for them.

The tests are in `proxy_array_tests.rs` and `group_by_tests.rs`.

## Cost

46 rows (`interp_load`, `js2`, `web_apis_load`, `promise_all_load`, `streams_load`, `session_load`, `resources_load`): mean +0.01%, no row over the rule. The largest is `web_apis_load clone 1`, +0.10%.

Not tested: the footer of vuejs.org with the final build, the full test262 run, Miri (no unsafe module changed).
