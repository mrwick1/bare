# `JSON.stringify` reads objects by their shape

For each object, `JSON.stringify` looked for `toJSON` in the whole prototype chain, made a list of the keys, looked up each key, copied it to 16-bit units and quoted it one unit at a time. An object of five
keys cost about 6,000 instructions. Pages do this for each request, each save to `localStorage` and each deep copy.

## Design

- A call keeps up to 32 shapes (`Fields`): the keys in order, the slot of each value, and if an object of this shape can have a `toJSON`. An object of a known shape is one loop over its slots.
- "No `toJSON`" holds for one `proto_epoch`. Each change of a prototype moves it, so a `toJSON` that a getter adds in the middle of the call is seen.
- A `toJSON` or a getter can also change the object that is being written. Each read compares the shape again, and goes to a full lookup when it is another one.
- The text has one byte for each character until the first character above 0xFF. Text with no escape is copied in groups of 32.
- A list of keys, a function as the second argument, proxies, host objects, dictionaries and index keys take the old steps.

Another design that we looked at: keep the shapes in the realm between calls. A second small call would gain about 100 instructions for each key, but the table must then follow the freeing of shapes.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 2e7173c0c, 3 runs each, medians (spread at most 1 M). Instructions in M, without those of the same page
with no loop. "Rows" is 20,000 objects of five keys, with a list and an object in each.

| Script | Before | After |
|---|---:|---:|
| 3 x rows | 1,163 | 305 (3.8x) |
| 3 x rows, indent 2 | 1,233 | 401 (3.1x) |
| 3 x rows with text above 0xFF | 1,142 | 308 (3.7x) |
| Nested objects | 359 | 102 (3.5x) |
| Instances of a class | 682 | 169 (4.0x) |
| Long text | 164 | 35 (4.7x) |
| Integers | 528 | 187 (2.8x) |
| Floats | 228 | 223 |
| Dictionary objects | 279 | 156 |
| With a replacer function | 163 | 116 |
| With a key list | 386 | 213 |
| 30,000 calls, one small object each | 581 | 268 (2.2x) |
| 100,000 x `JSON.stringify('abc')` | 267 | 250 |
| Small arrays `[i, 'a']` | 374 | 279 |
| `JSON.parse(JSON.stringify(rows))` | 1,521 | 663 (2.3x) |

Cost rows (`browser_load`, `console_load`, `platform_load`, 30 rows): none over the rule, mean -0.004% under glibc. Jemalloc was not run, because it runs only for a row that is over.

## Checks

- `bi_json_write_tests.rs`: 3,000 random values, with and without a gap, against a writer in plain JavaScript and against `JSON.parse`; objects that lose, gain or change a property, or get another prototype, while they are written;
  a `toJSON` that comes on `Object.prototype`, `Array.prototype` or a class during and between calls; all odd kinds of objects; cycles; 2,000 levels.
- All tests of `bare-vex` pass.

Not tested: test262 (it runs on main after the merge).
