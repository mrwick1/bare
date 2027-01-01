# `Object.prototype.toString` keeps its answers by shape

A package page of npmjs.com spent 17.8% of its instructions in `Object.prototype.toString`. Libraries call it to ask for the kind of a value. Each call tried the kinds in turn, walked the prototype chain for `Error.prototype`, read `@@toStringTag` through the chain, and made two Rust strings and a new JavaScript string. The comparison with `"[object Object]"` then compared all the characters.

Now the realm keeps the last answers in a table with 256 places. The key is the shape of the value and its flag bits. An answer is valid while no object of the chain has changed (`Shapes::proto_epoch`) and the slot with the tag holds the same value. The answer is an atom, so the comparison with a literal compares two addresses.

A proxy, a wrapper object, an object in dictionary mode, an object with its own `@@toStringTag`, a getter on the chain and an object with `Error.prototype` in its chain take the full path each time.

Other designs: a faster order of the tests keeps the chain walk and the new string. An inline cache at the call site needs a new op, and most calls come from one shared helper function that sees many shapes.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base 34dd0c86b. User instructions.

One million calls with a comparison, `bare-drive`, 3 runs, spread below 0.01%. The empty loop costs 296 M.

| Receiver | before | after |
|---|---|---|
| plain object | 2,766 M | 1,237 M |
| array | 2,601 M | 1,162 M |
| instance of a class | 3,569 M | 1,906 M |
| string | 2,543 M | 1,268 M |
| date | 2,492 M | 962 M |
| 200 objects of different shapes | 2,742 M | 1,214 M |

Live pages, `bare-mcp`, one session, `open` and `snapshot`, median of 3 runs:

| Page | before | after | change |
|---|---|---|---|
| npmjs.com/package/react | 12,384 M (12,366-12,420) | 10,970 M (10,833-11,042) | -11.4% |
| npmjs.com/package/vue | 10,853 M (10,831-10,864) | 9,382 M (9,362-9,466) | -13.6% |
| npmjs.com/package/svelte | 10,882 M (10,819-10,895) | 9,403 M (9,393-9,409) | -13.6% |

GitHub, Next.js docs, react.dev, Wikipedia, Shopify and Linear show no change outside their own spread. Memory is flat.

## Cost rows

68 rows (`web_apis_load`, `promise_all_load`, `platform_load`, `streams_load`, `sheets_load dynamic`, `style_load` and others): none is over the rule, the largest growth is +0.054%. `interp_load` moves by less than 0.001%. The rows ran with glibc only.

## Checks

- test262: 31,411 pass, 427 fail, 8,028 are skipped, the same as on main.
- `bi_object_tag_tests.rs`: every kind, objects that share a shape but not a tag, a tag that comes, changes and goes at each place of the chain, and 300 shapes with collections between the calls.
- Six guards were taken out by hand, one at a time. The tests found five. No test needs the flag bits in the key, because no two kinds were found that share a shape. They stay as a second guard.
- The change adds one `unsafe` read, with the rule that `list_length` uses. Miri finds no error in the three tests that change shapes and chains.
