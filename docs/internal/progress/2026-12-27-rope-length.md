# Rope length: `s.length` no longer copies the string

## Problem

`while (s.length < n) s += x` costs time in the square of the number of appends. 8,000 appends of 27 bytes cost 631 M instructions. The same loop without the read costs 8 M. At 100,000 appends the loop runs 106 s.

## Cause

`s += x` makes a rope node (`Str::concat`, one 32-byte cell). `Realm::get_prop_g` flattened the string before it looked at the key. So each `s.length` copied the whole string, and the next `+=` made a new rope over the copy. `Str::len` is O(1) on a rope: the length is in the cell prefix and stays there after a flatten.

## Design

Answer `length` before the flatten, in the three places that flattened first:

- `get_prop_g` (`interp_rt.rs`): `s.length`, `s['length']`, `{length} = s`, the field cache slow path.
- `get_own_of` (`bi_object.rs`): `Object.getOwnPropertyDescriptor(s, 'length')`, `Object.hasOwn(s, 'length')`.
- `string_own` (`bi_wrap.rs`): `new String(s).length`, `Object(s).length`, `Reflect.get(Object(s), 'length')`.

Complexity: O(n) per read becomes O(1). No new data. Memory: a loop that reads `length` now keeps its rope nodes (32 bytes each) instead of one flat copy. The old loop made one new flat copy for each read, and the collector freed it later. The new peak is not higher (table below). The flatten uses an explicit stack and the collector marks with a work list, so a deep rope needs no deeper recursion than before. A test flattens a rope of 100,000 appends with length reads.

Other paths checked, no change needed:

- Truth test: `Realm::truthy` uses `is_empty`, no flatten.
- `===`, `!==` against `''`: `Str::equals` compares the length first, so a non-empty rope never flattens.
- `==`, `<`, `+`: need the units or are `concat` (no flatten).
- Inline caches: a string receiver never reaches a cache; `get_field_slow` calls `get_prop_g` for `length`.
- `charCodeAt`, `s[i]`, `at`, `slice` and the regexp functions need the units. They still flatten once. This is the high-risk part of the report and is not in this change.

Rejected: keep the flatten and cache the length in the call site. The flatten itself is the cost.

## Results

Machine: archMachine (Ryzen 9 5900HX), other builds ran at the same time. Old: `~/.cache/10wh/bin/bare` (commit 2b0c4784). New: this branch on 36c58101 (release, symbols). `instructions:u` of `bare --run`, page `let s='';for(...){s+='lorem ipsum dolor sit amet ';if(s.length<0)break}`. 3 runs each, spread 0 in instructions. The old 100,000 read cell has 1 run. Wall time is an upper bound (the machine was shared).

| Appends | Read: old | Read: new | No read: old | No read: new |
| --- | --- | --- | --- | --- |
| 100 | 5.3 M | 4.6 M | 4.5 M | 4.5 M |
| 2,000 | 63.2 M, 158 ms | 5.5 M, 75 ms | 5.1 M | 5.2 M |
| 8,000 | 631.4 M, 900 ms | 9.7 M, 70 ms | 8.2 M | 8.2 M |
| 100,000 | 78,667.6 M, 106 s | 64.1 M, 82 ms | 45.3 M | 45.3 M |

The realistic row is 8,000 appends: 65x fewer instructions and 13x less wall time. At 100,000 appends the gain is 1,200x.

1,000,000 appends, then `s.charCodeAt(5)` (flattens once), new binary, 3 runs:

| Case | Instructions | Wall | Peak RSS |
| --- | --- | --- | --- |
| no read | 465.9 M | 150-200 ms | 72 MB |
| read in each step | 653.9 M | 203-220 ms | 72 MB |

The old binary cannot run the read case at this size (square cost, about 10^6 copies of up to 27 MB). The read adds 188 instructions per step; the flat cost of the loop is 466 instructions per step.

Cost gate, `interp_load`, `instructions:u`, 3 runs, old / new (both built at 36c58101):

| Row | Old | New |
| --- | --- | --- |
| loopfn 1000000 | 281,385,454 | 281,386,058 |
| calls 300000 | 175,775,381 | 175,775,375 |
| fib 27 | 253,609,204 | 253,609,453 |
| closures 300000 | 536,132,571 | 536,132,817 |
| objects 300000 | 217,798,935 | 217,799,192 |

All rows are within +-0.001%.

Test262 (pinned commit 3bdf15a): `built-ins/String`, `Reflect/get`, `Object/{getOwnPropertyDescriptor,getOwnPropertyDescriptors,getOwnPropertyNames,hasOwn,keys,entries,values,assign}`: 1,822 tests, old and new both 1,557 pass, 1 fail, 264 skip. The result files are the same.

Not on this path: slow network, storage. Old device: not run (the change removes work).

## Tests

`interp_rt_rope_length_tests.rs`:

- `length_of_a_rope_is_the_same_on_every_path`: Latin-1, two-byte, mixed, surrogate pairs, lone surrogates, empty and short strings through 15 read paths. Passes on the old code too.
- `length_read_does_not_flatten_a_rope`: five reads by different paths leave the rope a rope. Fails on the old code ("a was flattened"), passes now.
- `deep_rope_with_length_reads_flattens_once_and_keeps_its_units`: 100,000 mixed-width appends with a read in each, then unit reads. Passes on the old code (slowly: the cost is the square of the appends).

`t` (the 10 tests that cover the changed files) passes.

## Not tested

- Miri: the change has no `unsafe`.
- Builtins that need only the length of a string argument (for example `padStart` with a long fill, `repeat`, `substring` bounds): they flatten for other reasons or already read the length. Not changed.
- `charCodeAt`, `s[i]` on a rope still flatten (known, high risk).
- Old device (CPU quota), a real page.
