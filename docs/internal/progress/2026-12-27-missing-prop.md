# A missing property on an ordinary object no longer asks the host

Branch `perf/10wh-missing-prop`, base `2b0c4784`.

## Problem

In the browser, a read of a property that does not exist cost thousands of instructions. This holds for `o[k]`, `k in o`, `a[i]` past the end, `o[k] = (o[k] || 0) + 1` and `Array.from({length: n}, f)`. A missing read on an object with a null prototype cost 1,632. The same read on an ordinary object cost 5,023. Every asked (object, key) pair also stayed in a hash set until the next GC: +7 MB for 150,000 missing indexes.

## Cause (confirmed)

`browser_handlers.rs` marked `EventTarget.prototype` with `set_lazy(et, true)`. The `true` marks the whole prototype chain of that object. `Object.prototype` is on that chain. It got the flag `F_LAZYM`.

A slow lookup runs `hs_walk` for each marked object on the chain. `hs_walk` runs `hs_lazy`. `hs_lazy` does these steps:

1. Insert `(cell, kind, tag)` in the `asked` set (SipHash).
2. Make a `String` of the key.
3. Call `Host::lazy_member`, which runs `browser_style::lazy`, `lazy_key`, `lazy_all`, `tags` and `browser_shims::define` (linear search).

A store (`store_entry`, `proto_setter`) asks in the same way.

### Why `Object.prototype` was marked

`et` needs the mark. Its chains hold the first marked object for a text node, a comment, a `Node` and an unknown-namespace element. Names defined there: the `Symbol.toStringTag` tags, and the `animate` shim on `Element.prototype`.

`Object.prototype` never needed it. The host ignores the owner of an ask, except for `on*` names. For an `on*` name the owner selects the kind (`kind_of`), and `Object.prototype` has no kind. So an ask with owner `Object.prototype` defines nothing that a plain chain can see. The only side effect was an early definition of a global or a document property. That changes the order of the own keys, not the set of names.

## Design

Chosen (B): `set_lazy(et, false)`. The chain of `et` is not marked. `Object.prototype` stays unmarked. A miss on an ordinary object, an array or a function never asks the host. Marked objects (global, document, element prototypes, style prototypes) ask as before.

One more change in `hs_walk`. After an ask at `x != o`, the walk reads the chain again once. The old condition ran this only when the ask at `x` defined nothing (`p.is_none()`). The new condition runs it also when `x` got the member. The nearest object wins.

Rejected (A): a host-side test "can this host define the name?", keyed by atom. It needs a mirror of eight name tables on the host side, a new method in the host API, and care with atom address reuse after GC. It would still keep the `Object.prototype` mark and the walk. B removes the work. A only makes it cheaper.

### The one change that a page can see

The old code gave an order-dependent result for `Symbol.toStringTag` read through a text node. When no earlier symbol miss on a plain object had defined all tags, the first read returned the tag of `EventTarget` (`[object EventTarget]`). Any earlier plain-object symbol miss hid this. The new code returns the nearest tag in both cases. Test: `the_first_tag_read_through_event_target_gives_the_nearest_tag` (it fails on the old code, by design).

Side effects, both already order dependent before:

- A read like `({}).WebSocket` no longer defines `WebSocket` on the window early. `Object.getOwnPropertyNames(window)` lists the name after the first real read of it.
- `getOwnPropertyDescriptor` and `hasOwnProperty` of `Symbol.toStringTag` on `Node`, `Element`, `Text` or `Comment` prototypes give the result of a fresh page, until a symbol read goes through a marked chain.

## Measurement

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release build with symbols and frame pointers, base `2b0c4784` against fix `2c3ddc20`. Counts: `perf stat -e instructions:u`, `n=200,000` minus `n=50,000`, loop included, 1 run (the count is deterministic: three runs of the control page differ by less than 0.02%). Pages: `m.html?op=OP&n=N` and `g.html?op=OP&n=N`.

| case | before | after |
|---|---|---|
| key string `'k'+i` only (control) | 714 | 714 |
| `o[k]` new missing name | 5,023 | 1,870 |
| same on `Object.create(null)` | 1,632 | 1,632 |
| `k in o` new missing name | 5,009 | 1,931 |
| `o.zz` same missing name | 1,783 | 1,275 |
| `o[i]` missing index | 3,403 | 1,355 |
| `a[i]` past empty array | 3,743 | 1,571 |
| `o[k]=(o[k]||0)+1` | 7,341 | 3,366 |
| same, null prototype | 2,904 | 2,903 |
| same with `Map` | 3,093 | 3,093 |
| `hasOwnProperty` | 1,972 | 1,972 |
| `Array.from({length:n}, f)` | 3,918 | 1,850 |
| `a.push(i)` | 1,433 | 712 |
| `a[i]=i` | 633 | 633 |

Peak RSS, `missint`, 3 runs (the spread is under 1%):

| n | before | after |
|---|---|---|
| 200,000 | 26.0 MB | 22.1 MB |
| 2,000,000 | 170.1 MB | 22.1 MB |

Instructions of `missint`: 2,000,000 items 7.28 G before, 2.72 G after.

Whole page load, `--run URL`, instructions, median of 3 runs interleaved (min to max in the raw file `real1.txt`, spread under 0.5% except `a_cm`):

| page | before | after | change |
|---|---|---|---|
| vue | 17.02 G | 15.39 G | -9.6% |
| preact | 36.22 G | 33.72 G | -6.9% |
| react18_prod | 63.58 G | 61.85 G | -2.7% |
| a_jq | 12.97 G | 12.76 G | -1.6% |
| a_d3 | 9.97 G | 9.09 G | -8.8% |
| a_chart | 2.46 G | 2.31 G | -6.0% |
| a_chat | 6.376 G | 6.376 G | 0% |
| a_typing | 19.98 G | 18.53 G | -7.3% |
| a_pm | 11.85 G | 11.50 G | -3.0% |
| p_hljs | 2.944 G | 2.875 G | -2.3% |
| vanilla | 0.942 G | 0.942 G | 0% |
| a_lit | 0.420 G | 0.384 G | -8.5% |
| a_cm | 49.5 G | 35.0 G | -29% (large spread: 47.0 to 51.0 G before, 34.6 to 44.7 G after) |

Self share of the host-ask code on the vue page (`perf record`, instructions, one run): `hs_walk` + `hs_lazy` + `hs_plain` + SipHash `hash_one` = 10.5% before, 3.1% after. What stays: DOM element expando misses, which still ask at the marked `HTMLElement` and `EventTarget` objects.

Peak RSS of the pages: in the runs of the table, the new build was 1 to 2 MB higher (vue 122.0 MB before, 123.6 MB after). A second measurement (the first page set again, 3 runs, a frozen base build) does not show it: a_lit 21.9 to 22.3 MB before and 21.9 to 22.1 MB after, a_chart 37.2 to 37.8 and 37.0 to 37.2, a_d3 36.1 to 36.7 and 36.3 to 36.5, an empty page 16.6 to 16.8 and 16.7 to 16.8. vue was not measured again.

The wall time was noisy during the runs, because the build queue worked on the same machine. It is not reported.

## What remains in a miss (about 760 to 1,000 instructions)

Profile of `missnew` after the fix: the interpreter 18.6%, atom table `find` 9.4%, `atomize` 6.4%, `Str::hash` 6.4%, `add_slow` 6.2%, `Shapes::find` 6%, flatten 5.3%, `lookup_g` 5.2%, `int_text` 4.6%, `key_of` 4%, `lazy_probe` 3.8%. Most of it is the interning of the dynamic string key (find, insert, sweep). A read with a key that is not in the atom table could skip all of it for a plain object. It needs care for host objects, proxies and typed arrays. Not done here.

## Negative inline cache (commit 2): not built

Design: an entry for "this name is missing on this chain", keyed by the receiver shape and the prototype epoch, in the same table as `ProtoHit`. The holder is an object that the realm roots, with one slot that holds `undefined`. The inline path in `get_field!` then needs no change. A fill is allowed only after a full walk that found nothing, with no proxy, no host or lazy object, no global receiver, no typed array with a numeric name, and not `length` or `prototype`. Chain objects get `F_PROTO`. `hs_set_lazy` must bump the prototype epoch. Expected gain: the `o.zz` row from 1,275 to about 200 (option bags).

Not built because it touches the inline fast path in `interp.rs` and the epoch rules of the GC. The brief asks for it only if it stays small and provably correct. Commit 1 already gives 3x on the micro rows and 3 to 10% on whole pages.

## Tests

- `crates/bare/src/browser_lazy_names_tests.rs`: all host-late names (handlers of every kind, touch handlers, style names, all shim names, `Symbol.toStringTag`) by read, `in`, `hasOwnProperty`, `getOwnPropertyDescriptor`, `Object.keys`, `for-in` in several orders and after a GC. Names come from the tables. These tests pass on the old code and on the new code.
- `crates/bare/src/browser_lazy_miss_tests.rs`: a page that changes `Object.prototype` after misses (data, getter, other prototype, delete, `Proxy`); the paths of `for-in`, `Object.keys`, `push` with a setter, `forEach` holes, iterator `return`, `toJSON`, `Array.from`; an iframe and a worker; and a count test: 10,000 missing names make 0 host calls. The count test fails on the old code (20,011 calls) and passes on the new code. The other tests pass on both.
- `crates/vex/src/api_host_plain_miss_tests.rs`: a mock host. A plain chain never asks. An object below a marked one asks once for each name.
- Existing suites that cover the change: `api_host::tests`, `api_host::lazy_name_tests`, `browser_handler_tests`.

## Check of all late names

The helpers that define names late (`browser_basics`, `browser_cssom`, `browser_svg`, `browser_sw`, `define_window`, `browser_shims`, `browser_html`, `browser_fonts`) put them only on the window, the document, a shadow root or an element prototype. All of these still ask. A page read 256 such names first on each of 25 kinds of object (window, document, elements, shadow root, text, `navigator`, `location`, events, constructors, plain objects), in 4 orders. The old and the new build gave the same `typeof` and `in` for each, and the same `toString` tag.

After the merge with main (7cd6d57b): 38 tests of `bare-vex` (`api_host`, `realm`) and 153 of `bare` (names, handlers, SVG, CSSOM, iframe, worker) pass.

## Not tested

- No Miri run: no `unsafe` code changed.
- No test on a real device or on a slow CPU quota.
- Pages other than the 13 above.
- The effect of the changed first `Symbol.toStringTag` read on a page that depends on the old text.
- Full test suites (by rule).
