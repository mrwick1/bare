# Design: memory of the shape tree (Vex)

Status: design, for owner review. No code is built for the options in this document. Date: 2026-12-16. Branch: `perf/teams-memory-fixes`.

## 1. Problem

On the Teams journey (`teams-t13-5m.steps`), jemalloc gives 102.6 MiB of native heap to `vex::shapes` at idle end:

| Frame                               |  MiB |
| ----------------------------------- | ---: |
| `Shapes::push` (the `nodes` Vec)    | 49.0 |
| `Table::push` (table entries)       | 23.7 |
| `Table::build` (table hash indexes) | 13.3 |
| Other                               | 16.6 |

This is 17% of the native heap.

## 2. Measurements

Census probe (`Shapes::stats` and more), last collection before idle end. Two runs (`xs1`, `xs2`). The probe patch is in `/data/bare-tmp/inv/xshapes-probe.patch`; it is not committed.

| Realm             | Live shapes | Used by a live object | Only an ancestor | Roots | Dicts | Table entries | Entry capacity |     Index bytes | `nodes` capacity |
| ----------------- | ----------: | --------------------: | ---------------: | ----: | ----: | ------------: | -------------: | --------------: | ---------------: |
| Main page (`xs2`) |     339,600 |          56,272 (17%) |    283,328 (83%) | 2,640 | 1,972 |       737,981 |      1,064,943 | 7.7 MiB (`xs1`) |          524,288 |
| Worker (`xs2`)    |     221,803 |          34,967 (16%) |    186,836 (84%) | 1,205 |   511 |       443,384 |        614,241 | 3.9 MiB (`xs1`) |          262,144 |

Other facts from the census:

- Tree nodes and distinct `(table, count)` pairs are about equal: 337,628 and 334,307 in the main realm. So few shapes differ only in prototype or inline capacity.
- In `xs1`, the dictionary tables held 431k of the 830k entries of the main realm. They are objects that pages use as maps. That memory is data, not overhead.
- A `Shape` is 48 bytes.

## 3. Current design

File: `crates/vex/src/shapes.rs`.

- A shape is a node of a transition tree. Each key that an object adds makes one node: the child of the old shape for `(key, attrs)`.
- A node holds:
  - the prototype address (`u64`);
  - the first child edge inline, and the other children in a map;
  - the parent;
  - the table;
  - the slot count, the key count, the inline capacity, the layout and the flags.
- A chain shares one `Table` of 12-byte entries. A node uses the first `count` entries. A table of more than 8 entries gets a hash index at its first probe. The index has room for twice the entries.
- Dictionary mode exists. An object gets a dictionary shape of its own:
  - when it would have more than `MAX_PROPS` (128) properties;
  - when it deletes a key that is not the last, in a shape of more than 8 keys;
  - when an attribute changes.
- Collection: `Shapes::finish_marks` keeps each shape that a marked cell uses, and all its ancestors. It frees the other shapes and the tables that only they used. Freed ids go to a free list. The `nodes` Vec never shrinks.
- Inline caches hold raw shape ids and `Shapes::epoch`. When a collection frees a tree shape, the epoch changes, and each feedback record of the realm is cleared (`interp_rt.rs`, end of `Realm::collect`).
- `Shapes::literal` makes the root with `inline = keys.len()`, then adds each key. So a literal of n keys makes n nodes. No object ever has the n − 1 prefix shapes.

## 4. Cause

83% of live shapes are ancestors that no live object uses. A shape keeps its parent because:

1. the parent's keys are a prefix of the shared table;
2. `remove` walks up to the shape before the deleted key, then replays the later keys;
3. a new object that grows along the same keys must find the same shapes again, so that inline caches stay monomorphic.

Reason 3 needs only the nodes on the path that objects really pass through. Literal prefixes are not such nodes: a literal object gets its final shape at once.

## 5. Options

### Built: idle shrink (commit `caf5da8f`)

At the idle collection, `Shapes::shrink`:

- shrinks each table and each transition map to its length;
- drops the hash index of each tree table.

The next probe of a long tree table builds its index again. A dictionary table keeps its index.

- Expected gain: about 11.6 MiB of indexes plus about 6 MiB of spare entries, in main and worker.
- Cost: one rebuild per table that is probed after idle. The rebuild is O(entries).

### B1: literal shapes without prefix nodes

`Shapes::literal` makes one node for the whole key list, as a child of the root, with a new edge kind: "literal of key set K".

- Data: one map per root from the hash of the key list to the node. The key list is in the node's table, so a hit compares the entries.
- `remove` on such a node cannot walk up key by key. It replays from the root, or goes to a dictionary shape as today for big shapes.
- `add` from the node works as today: the node is a normal chain tip.
- Complexity: lookup O(n) hash plus O(n) compare, as today's n edge steps.
- Gain: the prefix nodes of all literal chains. To measure first: the share of the 283k ancestor nodes that are literal prefixes. Upper bound: 283k × 48 B ≈ 13 MiB in main.
- Risk: low. One new edge kind, one change in `remove`.

### B2: implicit chain nodes

A node exists only when an object uses it or when the tree branches there. A shape is `(table, count)`. A walk from a tip to a prefix finds the nearest real node.

- Gain: most of the 283k + 187k ancestor nodes (≈22 MiB at 48 B each).
- Cost:
  - transitions from an implicit prefix must make the node at that point first;
  - `remove`, `finish_marks` and the edge maps change;
  - inline caches must not hold an implicit id.
- Risk: high. It touches every transition path.

### B3: smaller nodes

Make `Shape` 32 bytes, not 48:

- keep the prototype only in the root (a `u32` root index);
- keep the first child in the edge map.

The cost is one more load on a prototype lookup and on a miss of the first-child test.

- Gain: 16 B × 561k nodes ≈ 8.6 MiB, and more if B1 or B2 is not built.
- Risk: medium. Hot paths read `proto` and `child_edge`.

### C: compact the `nodes` Vec

Renumber the live ids during a collection, and rewrite the ids in each cell header, feedback record and `Site`.

- Gain: the capacity over the live count (main: 524,288 − 356,222 ≈ 168k × 48 B ≈ 7.7 MiB).
- Risk: high. It needs a full heap walk and the evacuation fix-up paths.

### Rejected

- **Dictionary mode at 24 or 32 properties.** Nodes with more than 32 keys are about 9.5k in main (≈0.5 MiB). Each object over the limit would get its own table and lose its inline caches. Net memory would grow when many objects share a big shape.
- **Free dead shapes.** It already happens in `finish_marks`.

## 6. How other engines do it (to verify)

These points are from memory. They are not checked against the source.

- V8: maps form a transition tree. A child holds a back pointer to its parent, so ancestors stay alive, as in Vex. Object literals start from a map cache keyed by property count.
- JavaScriptCore: a `Structure` can drop its property table at collection and rebuild it from the transition chain on use. That is the same idea as the idle shrink of indexes.
- SpiderMonkey (2021 and later): shared property maps hold 8 keys per map and link the maps. This cuts per-key cost.

## 7. Recommendation

1. Keep the idle shrink.
2. Measure the share of literal prefix nodes, with one probe run.
3. If the share is over 30%, build B1. Then build B3.
4. Build B2 and C only if Teams still needs more than these give.

## 8. Benchmark plan

Use the same `run.sh` and `teams-t13-5m.steps`, with serial runs. Compare against `245ac479`: idle-end PSS 1,036 MiB, peak PSS 1,296 MiB (3 runs). Count the shapes with the census probe before and after.

## 9. Result of the idle shrink (`caf5da8f`)

Teams, serial runs on archMachine, `--profile profiling`. `BARE_EVAC_LOG=1`.

| Build | Idle-end PSS (MiB) | Peak PSS (MiB) | Steps |
|---|---:|---:|---|
| `245ac479` (3 runs) | 1,061 / 1,046 / 1,000, mean 1,036 | 1,234 / 1,326 / 1,328, mean 1,296 | 21/21 ×3 |
| `caf5da8f` (2 runs) | 1,036 / 1,025, mean 1,031 | 1,356 / 1,327, mean 1,342 | 21/21 ×2 |

- Idle end: −5 MiB. That is inside the spread of the runs (61 MiB). The census expected about 17 MiB.
- Peak: +46 MiB. That is also inside the spread. The shrink runs only at the idle collection, so it cannot change the peak before idle. Hypothesis: noise.
- Hypothesis: glibc keeps the freed table memory resident in its arenas. The freed blocks are small and are not returned to the OS. To check: call `malloc_trim(0)` after the idle collection, and compare PSS.
- Conclusion: the shrink frees heap memory, but RSS does not show it without a trim. The options of section 5 have the same limit. Each one frees small blocks.
