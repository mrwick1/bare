# `localStorage` finds an item by its key

`localStorage` and `sessionStorage` kept the items of an origin in a list, and each read walked it. To bound that cost, an origin could hold 1,024 items at most. A page that wrote one more got a
`QuotaExceededError`. Chrome has no such bound: it limits only the size.

Now a hash table gives the number of an item from its key, and a binary search in the list gives its place. The numbers grow with the order of insertion, so `key(n)` stays one index and a
removal changes no number. The bound for the items is now 131,072. It only keeps the memory of a store with millions of empty items small. The bound of 5 M units for each origin did not change.

Other designs: a sorted list (it changes the order of `key(n)`, and a new key moves half of the list), or a hash table from the key to the place (a removal must change all places after it).

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 2b3f5bdb6 (the commits up to a79861573 change only `crates/drive`). Instructions of the whole load, 3 runs, spread below 1 M.

| Page | before | after |
|---|---|---|
| 5 items, 20,000 reads | 156 M | 155 M |
| 5 items, 20,000 writes | 185 M | 186 M |
| 100 items, 20,000 reads | 184 M | 157 M |
| 1,000 items, 20,000 reads | 459 M | 167 M |
| 1,000 items, 20,000 writes | 508 M | 198 M |
| 1,000 items, 2 loops over `Object.keys` | 112 M | 43 M |
| 2,000 items | error at item 1,025 | works |

Cost rows against a79861573 (`navigation_load`, 14 rows, glibc): `storage` is 1.1% to 1.8% lower. No row grew.

## Checks

- `browser_storage_items_tests.rs`: 50,000 items; 20,000 random writes and removals against a plain list (values, order, sizes, export).
- The existing storage tests. 6 of the 45 Chrome cases of `storage-cases.txt` differed before (the test is ignored on main).
- Not tested: a profile on disk with more than 1,024 items for one origin.
