# Cold heap blocks: the mechanism (2026-11-30)

Track: Teams idle PSS toward 450 MiB (`design-read-set-memory.md` 4.3), tier 3, stage A. This PR adds the mechanism only. It is off by default. `BARE_COLD=1` installs the fault handler, and no code arms a block yet. Stage B (branch `trim/cold-teams`) adds the policy and the Teams measurement.

## Design

A 64 KiB block of the Vex heap moves out of RAM and comes back at the same address on its next touch. The states are Hot, Armed, Cold, then Hot again on a touch.

- Arm (`Heap::arm`): only a block in `unswept` right after a collection. Its mark bits are then the live bitmap. A summary of the block's outgoing edges is made with the marker's own trace code (`gc::trace_cell`, generic over the `Edges` trait). The summary holds the cells in other blocks and the shapes that the live cells use. A block is refused (`Refusal::Excluded`) when it holds a weak table, an atom, a symbol, a `WeakRef` or a `FinalizationRegistry` cell. These cells have edges or reads that the summary cannot hold. Page 0 (header, mark bits and the first cells) becomes read-only. The other used pages become `PROT_NONE`. The block leaves all sweep lists.
- Evict (`Heap::evict_armed`): `pwrite` of the used pages to the spill file of `bare_os::spill`, then `madvise(MADV_DONTNEED)` (`pages::release`).
- Touch: the fault handler (`bare_os::cold`) finds the block in a static open-addressing table (16384 slots, CAS insert, no lock, no allocation). An armed block gets its protection back. A cold block gets its pages back with `pread`. The state becomes Hot. A fault that is not in the table goes to the previous handler. errno is saved and restored.
- Collector: a cold or armed block keeps its mark bits set. `Marker::cell` now tests the mark bit before it reads the cell header, so the collector never reads a cold cell. Its cells count as live (`finish_mark`). The summary edges are marked at the start of each collection (`Marker::cold_edges`).
- Rejoin: at `start_mark`, a block that the OS table shows as Hot goes back to `unswept`. Its mark bits are still the live bitmap of arm time, so the normal lazy sweep frees its dead cells.
- Host paths: a host call that passes heap bytes to a syscall touches the bytes first (`bi_buffer::for_host`, used by `api.rs` `bytes`, `bytes_mut` and `value_bytes`). A syscall that reads a protected page fails with `EFAULT` and does not fault, so the touch must come first. A buffer over 8 KiB is a large mapping and is never armed.
- Windows: a vectored exception handler with `VirtualProtect` and `ReadFile`/`WriteFile`. It is behind `cfg` and not tested. Miri and other targets get a stub: `enable_cold` returns false.

Limits of this stage:

- A cold block keeps its dead cells until it is touched.
- A read makes the block Hot, so the next collection takes it back and a new arm must make a new summary. Hypothesis: a read-only restore would keep the summary valid on reads.

## Measurements

Machine: archMachine, AMD Ryzen 9 5900HX (16 threads), load average 7 to 9 during the runs (other sessions).

Restore of one block (`cargo run --release -p bare-os --example cold_restore`), 3 runs:

| Run | Restore p50 (µs) | Restore p99 (µs) | Unarm p50 (µs) |
| --- | ---------------: | ---------------: | -------------: |
| 1   |             19.9 |             54.9 |         5 to 9 |
| 2   |             27.4 |             91.9 |         5 to 9 |
| 3   |             25.2 |             80.4 |         5 to 9 |

The kill bar is 100 µs at p50. All runs pass.

Cost rows, feature off: row minus its zero row, `tools/js/instr.sh` minimum of 3, base `origin/main` 3482d7b4 against this branch:

| Row                          |   glibc | jemalloc |
| ---------------------------- | ------: | -------: |
| interp_load loopfn 3000000   | ±0.000% |  ±0.000% |
| interp_load calls 1000000    | ±0.000% |  ±0.000% |
| interp_load fib 27           | ±0.000% |  ±0.000% |
| interp_load closures 1000000 | +0.061% |  +0.061% |
| interp_load objects 1000000  | −0.001% |  −0.001% |
| gc_load chain 200000 50      | −8.028% |  −7.984% |
| gc_load tree 200000 50       | −3.151% |  −3.151% |
| heap_load heap 2000000       | −0.003% |  −0.006% |
| heap_load try 2000000        | −0.004% |  −0.006% |
| heap_load task 1000000       | −0.006% |  −0.007% |

No row is over the rule. The GC rows drop because `Marker::cell` tests the mark bit before it reads the cell header: a cell that is already marked costs one load less.

## Tests

- `crates/os/src/cold_tests.rs`: a read of an armed block makes it Hot with no file read. A write to page 0 makes it Hot. Evict, then a write, restores the bytes. A fault on a guard page that is not in the table reaches the old handler.
- `crates/vex/src/heap_cold_tests.rs`: cold objects stay alive and read right after a restore; a cold cell keeps a hot cell alive through its summary; a shape that only cold objects use survives; a write makes the block Hot and its new edge counts; a block with a weak table or an atom is never armed.
- `t`: 51 tests pass (os 1 + 1, vex 5 + 33 + 11).
- The cold tests are ignored under Miri, because Miri runs no fault handler. `cargo +nightly miri test -p bare-vex --lib -- heap:: gc::` on the final code: `37 passed; 0 failed; 5 ignored` (the 5 cold tests).

## Not tested

- Windows and macOS: `cargo check -p bare-os` passes for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`. `cargo check -p bare-vex` for msvc fails in the build script of `stacker` (no MSVC C compiler here). Nothing ran on these systems.
- No browser journey runs with `BARE_COLD=1` in this PR. Stage B measures Teams.
- test262: not run. The change does not alter the engine when the feature is off, except the order of two loads in `Marker::cell`.
