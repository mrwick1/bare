# Fix: `CDATASection` and `ProcessingInstruction` exist

Tracker: [daily-browser.md](../daily-browser.md), M5 step 10 (YouTube script errors). Bug filed: "window.CDATASection and window.ProcessingInstruction are missing, so YouTube's Shady DOM polyfill throws".

## Cause

YouTube's `webcomponents-sd.js` runs `Object.create(window[a].prototype)` for `Text`, `Comment`, `CDATASection` and `ProcessingInstruction`. The last two did not exist. The polyfill threw "Cannot read properties of undefined (reading 'prototype')", and then `ytmainappweb` threw "ShadyDOM.patch is not a function".

## Change

Two lazy globals in `browser_handlers.rs`: `CDATASection` (prototype from `Text.prototype`) and `ProcessingInstruction` (prototype from `CharacterData.prototype`). The constructors are illegal. They have no members of their own: an HTML document has no such nodes. A page that does not read them pays for two accessors.

## Tests

`browser_chardata_ifaces_tests.rs`: the interfaces and their parents, the Shady DOM loop, the illegal constructor. They failed before the fix. `t` passes.

## Cost rows

Machine: archMachine. Base: `origin/main` a579b25b. Rows: `browser_load|handler_load` (18 rows), `tools/js/cost_matrix.sh -j4 -a`, 3 runs per row (minimum), glibc. All rows are within the rule: largest `browser_load svg 10` +0.132%, mean +0.051%. jemalloc was not run: no row was over +0.5% under glibc.
