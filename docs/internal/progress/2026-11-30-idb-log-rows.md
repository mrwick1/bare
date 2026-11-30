# Read IndexedDB rows from the profile log (2026-11-30)

Track: Teams idle PSS toward 450 MiB (`design-read-set-memory.md`, tier 2).

## Cause

With a profile, the IndexedDB store of an origin kept each record decoded in memory (`Row.value: Cloned`). The log file holds the same records. On Teams (2026-11-30 probe, 3 runs) the store held 53.6 MiB of record bytes, and 47.7–47.8 MiB of it was not read in the session.

## Change

- `Row.value` is a `Value` (`browser_idb.rs`): `Mem(Box<Cloned>, seq)` or `Log { off, len, size }`. `Log` is the byte range of the record in the log file and the length of its clone bytes. `size` keeps the quota count the same.
- A read of a `Log` row reads the range (`pread`, `seek_read` on Windows), decodes it and materializes it. It keeps nothing: each read decodes again.
- The replay at load gives each put row its range (`Log`). The file handle of the replay stays open for the reads.
- A put in this process is `Mem` with the number of the put (`IdbStore::seq`). The log keeps the place of each put record in its frame buffer. When the frame is in the file, the row becomes `Log` if it still holds the value of that put. A row that a later put or an abort changed stays as it is.
- A snapshot copies the record bytes of `Log` rows from the old file (no decode), writes the new file, opens it, and renames it over the log. Then each row gets its range in the new file. A snapshot runs only when no write transaction is live, so no undo list holds a range of the old file.
- A store without a profile keeps `Mem` rows.
- A read checks no CRC. The replay checked the frames. Only this process writes the log: the profile lock is an OS lock.
- `Row` is 48 bytes (was 72).

## Tests

New file `browser_idb_log_rows_tests.rs` (5 tests): read back after a reopen (get, index get, range getAll, `Blob`, cursor over 201 rows, a second read, a new index over the log rows); overwrite and delete after a reopen; an abort that overwrote, deleted and cleared log rows; reads right after a snapshot in the same session and after a reopen; 10 MiB of rows (160 × 64 KiB).

The size test failed before the change: 10,488,466 bytes of values in memory after the write of the log. After: it passes (under 1 MiB after the write of the log and after a reopen). The quota count is the same after each reopen.

`t` on `browser_idb.rs`, `browser_idb_log.rs` and the new file: all `browser_idb_*`, `profile_*`, `browser_sw_*` and notification test files pass. `browser_cors_tests::a_simple_cross_origin_get_sends_origin_and_reads_when_it_is_allowed` fails, also on main `c88f45f0` without this change (cookie and referer header assert).

## Teams

`measure-teams.sh` (load, open a chat, 5 min idle, 3 chat switches), release `bare-drive`, archMachine, one run each, machine under load from other builds (load average about 12).

| Build                | idle-end PSS |  peak PSS | steps |
| -------------------- | -----------: | --------: | ----: |
| main `c88f45f0` (b1) |    1,134 MiB | 1,230 MiB | 21/21 |
| this branch          |    1,113 MiB | 1,161 MiB | 21/21 |

Idle-end PSS drops by 21 MiB, peak by 69 MiB. One run each: no spread. Hypothesis: the idle gain is less than the 47.7 MiB of unread rows because the heap does not give all freed pages back to the OS, or because rows that the page writes again in the session stay `Mem` until their frame is in the file. Not measured.

## Cost rows

`tools/js/cost_matrix.sh -g idb_load`, `instructions:u`, minimum of 3 runs. Base `c88f45f0`, new = this branch.

| Row           |    glibc base |     glibc new |   change |
| ------------- | ------------: | ------------: | -------: |
| `idb_load 1`  |   331,555,353 |   331,728,425 | +0.052 % |
| `idb_load 10` | 3,141,127,707 | 3,151,272,730 | +0.323 % |

Both rows are within +0.5 % under glibc, so jemalloc was not run. The rows run without a profile. No Vex rows apply: the change is in the host only.

The same example with a profile (`BARE_IDB_LOAD_PROFILE`, not a cost row, `tools/js/instr.sh`): x1 332,562,273 → 335,066,685 (+0.75 %), x10 3,161,225,503 → 3,180,090,602 (+0.60 %). Peak RSS (one run): x1 17,400 → 17,328 kB, x10 24,460 → 25,832 kB. The cost is the place record of each put (`Put`: copies of db, store and key) and the `Box` of a `Mem` value.

## Not tested

- The Windows build: `cargo check --target x86_64-pc-windows-msvc` stops in the `psm` build script on this machine, and the gnu target is not installed. The `seek_read` path did not compile here.
- A second Teams run, and the heap split of the idle PSS.
- A log read error during a page read (it gives `UnknownError`).
- Known limit, no test: when an abort restores a `Mem` row after the frame of its put went to the file, the row stays `Mem` until the next snapshot.
