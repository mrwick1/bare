# The Cache API of a profile loads bodies on demand and writes only what changed

Slug `profile-caches`. Base `2b0c4784`.

## Problem

`caches.bin` held the Cache API of all origins, bodies included. The first page of a session read and decoded the whole file, also
for an unrelated site: 43 MB cost 36 Minstr, 144 ms and 98 MB of RSS; 100 MB cost 69 Minstr, 268 ms and 216 MB. One changed entry
wrote the whole file again (temporary file, `fsync`, rename) on the page thread: one put of 5 bytes wrote 43 MB. Memory kept every
body of every origin for the life of the session.

## Cause

- `Profile::storage()` called `load()`, which read and decoded `caches.bin` and `Caches::import` cloned every entry.
- `Owner::write` called `Caches::export` (a clone of every entry) and `encode_caches`, and `write_file` made one more copy.
- A body was an `Arc<[u8]>` in memory for ever, so a store of 100 MB held 100 MB.

## Design

Choice: one append log for each origin, `<profile>/caches/<FNV-1a 64 of the origin>.log` (`cache_log.rs`). It follows the IndexedDB
log (`browser_idb_log.rs`): frames with CRC, replay at first use, snapshot as compaction. The format is in the head of `cache_log.rs`.

- **Start.** `storage()` reads no cache data. It does one `stat` of `caches.bin`.
- **First use of the Cache API by an origin** reads the log of that origin: the head and the meta data of each frame. It skips the
  bodies. The entries keep their meta data (URL, vary, headers) in memory and the place of the body in the file. Cost: in proportion
  to the entries of that origin, not to their bytes. The last frame is read whole, to check its bodies (see crash safety).
- **Put, delete, make, delete cache** add ops to a buffer of the origin. The profile writer (at most once a second, as before)
  writes them as one frame at the end of the file, then `fsync` (`sync_data`). Cost: in proportion to the entry. A put names the
  ids that it replaces, so a replay needs no query.
- **Match** reads the body at its place and checks its CRC. After a flush, the body of a put leaves memory. `keys()` reads no bodies
  (new argument of the shim op).
- **Crash safety.** A flush is one frame; `fsync` ends it before the next one starts. After a crash the file has all finished
  frames and maybe a part of one. The replay drops a frame that does not end inside the file, a last frame with a wrong meta CRC,
  a last frame with a body that has a wrong CRC (a size that was written before its data), and a tail of zeros (a power cut can
  leave the length of the file without its bytes). That is the same as the old
  rule: each cache has the state before or after a finished write. The file is cut when the origin writes next, not at the read.
- **Damage.** A wrong meta CRC in the middle of the file, a head of another origin, or a file that cannot be read: the origin works in
  memory only for the session, the file stays as it is, and one message names it. Other origins and files are not touched.
  A body with a wrong CRC at `match` is a miss for that entry, with a message.
- **Compaction.** After a flush, when the file has more than 2 times the live bytes and at least 1 MiB, the live entries go to a
  temporary file, `fsync`, rename, `fsync` of the directory. A flush does this when the live bytes are at most 4 MiB (a few ms on
  the page thread). A larger origin is compacted at the last flush of the profile (the last handle of the profile drops). A crash
  keeps the old file; the next session repeats the rule. Entries that a reader holds are copies (`Arc` bodies), so a compaction
  does not change them.
- **Upgrade.** At the first use of the Cache API in a session (any origin), `caches.bin` is read, split into one log for each
  origin, each log is written to a temporary file, `fsync`, rename; then the directory is synced, then `caches.bin` is removed, then
  the profile directory is synced. A crash in between leaves `caches.bin` and some logs; the next start does the same again
  (an origin that has a log is not written again). A damaged `caches.bin` is not taken over: one message names it, the caches of
  that session are in memory, the file stays. Cost: one read of the old file, once.
- **Older bare after the upgrade.** An older bare finds no `caches.bin`, so it starts with no caches. When it writes caches it makes
  a new `caches.bin`. The logs stay as they are and are not seen. The next new bare takes over that `caches.bin` only for origins
  that have no log, then removes it. So the caches that the older bare made for an origin that has a log are lost.
- **Modes and names.** The directory is 0700 and the files are 0600 (`create_private_dir`, `open_private`, `create_private`).
  An origin is a name inside the file; the file name is a hash.
- The lock against a second process, and the sharing of one profile by several sessions of one process (one `Caches` behind the
  owner), do not change.
- The Cache API store has no quota or size limit; the `charge` of the put op (body size / 64 steps) stays.

### Two options

| | A. Log for each origin (built) | B. One file for each body, and an index file for each origin |
|---|---|---|
| Start | 0 bytes | 0 bytes |
| First use of an origin | meta data of its frames, O(entries) | the index file, O(entries) |
| Put | append one frame: O(entry); 1 `fsync` | write a body file, `fsync` it and the directory, then write the whole index again (temporary file, `fsync`, rename): O(entries) |
| Body in memory | none after the flush | none |
| Delete | an op in the next frame | `unlink`, and the index again |
| Space back | compaction rule above | at once |
| Files | 1 for each origin | 1 for each entry (690 for 43 MB) |
| Crash | one CRC for a frame | needs an order of 3 `fsync` calls; an orphan body file needs a scan |

B is not built. Its estimate (hypothesis): a put of 5 bytes writes a body file and an index of about 100 bytes for each entry
(70 KB for 690 entries), with 3 `fsync` calls; 200 puts cost 600 `fsync` calls unless they are batched. A does the same work with
one frame and one `fsync` for a flush.

## Result

Machine: archmachine, AMD Ryzen 9 5900HX, 16 threads, 30 GB, ext4 on LVM in `~` (real `fsync`). Binaries: release with symbols,
base `2b0c4784` (`~/.cache/10wh/bin/bare-drive`) against this branch. Both sides made their own profiles through the same page
(`fill.html`, 64 KiB random bodies on one origin; sizes 1, 6, 43 and 100 MB; 0 is empty). Every run starts from a fresh copy of the
profile. 3 runs for each cell: median (min-max). `Minstr`: `perf stat -e instructions:u`. `longest block`: `tick_max_ms` of
`bare-drive`. `KB written`: `ru_oublock` of the process, all files of the run. Other agents built at the same time: wall time is an
upper bound; the claim is the instruction count, the RSS and the bytes. The scripts and pages are in
`~/.cache/10wh/fix/profile-caches/` (`meas.sh`, `mkprof.sh`, `pages/`, `steps/`).

Realistic case (the claim): a profile of 43 MB and a page that does not use the Cache API starts in 12 Minstr and 7 ms instead of
36 Minstr and 144 ms (3x in instructions, 20x in time), and in 18 MB instead of 98 MB. A put of 5 bytes writes 32 KB (all files) instead
of 44 MB. At 100 MB the start costs the same as at 0 MB.

### Start on an unrelated page (no Cache API)

| profile MB | side | Minstr | wall ms | longest block ms | peak RSS MB | KB written |
|---|---|---|---|---|---|---|
| 0 | old | 12 (12-12) | 7 (6-7) | 0 (0-0) | 17 (17-18) | 8 (8-8) |
| 0 | new | 12 (12-12) | 7 (7-7) | 0 (0-0) | 18 (18-18) | 8 (8-8) |
| 1 | old | 12 (12-12) | 9 (9-10) | 3 (3-4) | 19 (19-20) | 8 (8-8) |
| 1 | new | 12 (12-12) | 7 (7-7) | 0 (0-0) | 18 (18-18) | 8 (8-8) |
| 6 | old | 15 (15-15) | 19 (18-21) | 12 (12-12) | 36 (36-36) | 8 (8-8) |
| 6 | new | 12 (12-12) | 7 (7-7) | 0 (0-0) | 18 (18-18) | 8 (8-8) |
| 43 | old | 36 (36-37) | 144 (111-151) | 137 (105-145) | 98 (98-98) | 8 (8-8) |
| 43 | new | 12 (12-12) | 7 (7-7) | 0 (0-0) | 18 (18-18) | 8 (8-8) |
| 100 | old | 69 (67-69) | 268 (261-268) | 258 (254-262) | 216 (216-216) | 8 (8-8) |
| 100 | new | 12 (12-12) | 7 (7-7) | 0 (0-0) | 18 (18-18) | 8 (8-8) |

### One `cache.put` of 5 bytes on another origin

| profile MB | side | Minstr | wall ms | longest block ms | peak RSS MB | KB written |
|---|---|---|---|---|---|---|
| 0 | old | 16 (16-16) | 11 (10-11) | 6 (5-6) | 18 (18-18) | 32 (32-32) |
| 0 | new | 16 (16-16) | 12 (11-13) | 7 (6-8) | 19 (18-19) | 32 (32-32) |
| 1 | old | 17 (17-17) | 17 (14-18) | 8 (7-9) | 22 (22-22) | 1056 (1056-1056) |
| 1 | new | 16 (16-16) | 10 (10-12) | 5 (5-7) | 19 (19-19) | 32 (32-32) |
| 6 | old | 23 (23-23) | 38 (34-39) | 18 (16-20) | 43 (43-43) | 6184 (6184-6184) |
| 6 | new | 16 (16-16) | 12 (10-15) | 7 (6-9) | 19 (19-19) | 32 (32-32) |
| 43 | old | 65 (65-65) | 250 (233-285) | 148 (130-149) | 159 (159-159) | 44252 (44252-44252) |
| 43 | new | 16 (16-16) | 12 (11-13) | 6 (6-8) | 19 (19-19) | 32 (32-32) |
| 100 | old | 125 (123-125) | 563 (554-610) | 325 (317-353) | 326 (326-326) | 102572 (102572-102572) |
| 100 | new | 16 (16-16) | 12 (10-12) | 7 (5-7) | 19 (19-19) | 32 (32-32) |

### 200 puts of 256 KiB on another origin

| profile MB | side | Minstr | wall ms | longest block ms | peak RSS MB | KB written |
|---|---|---|---|---|---|---|
| 0 | old | 171 (170-171) | 290 (274-305) | 285 (269-300) | 179 (179-179) | 51240 (51240-51244) |
| 0 | new | 153 (153-153) | 170 (157-177) | 165 (152-172) | 72 (72-72) | 51244 (51244-51244) |
| 1 | old | 172 (172-172) | 268 (262-291) | 260 (254-284) | 182 (182-182) | 52264 (52264-52264) |
| 1 | new | 153 (153-153) | 157 (152-158) | 152 (147-152) | 72 (72-72) | 51244 (51244-51244) |
| 6 | old | 177 (177-177) | 286 (274-293) | 267 (256-274) | 197 (197-197) | 57392 (57392-57392) |
| 6 | new | 153 (153-153) | 157 (154-171) | 152 (149-166) | 72 (72-73) | 51244 (51244-51244) |
| 43 | old | 219 (219-219) | 509 (504-536) | 406 (395-427) | 311 (311-312) | 95460 (95460-95460) |
| 43 | new | 153 (153-153) | 164 (162-181) | 159 (157-176) | 72 (72-72) | 51244 (51244-51244) |
| 100 | old | 287 (287-287) | 1017 (946-1075) | 772 (661-788) | 478 (478-479) | 153784 (153784-153784) |
| 100 | new | 153 (153-153) | 252 (236-257) | 246 (231-252) | 72 (72-72) | 51244 (51244-51244) |

### `cache.match` of one 64 KiB body (origin of the stored caches)

| profile MB | side | Minstr | wall ms | longest block ms | peak RSS MB | KB written |
|---|---|---|---|---|---|---|
| 1 | old | 17 (17-17) | 13 (13-17) | 5 (5-8) | 20 (20-20) | 28 (28-28) |
| 1 | new | 17 (17-17) | 12 (12-13) | 7 (7-8) | 19 (19-19) | 28 (28-28) |
| 6 | old | 20 (20-20) | 29 (28-30) | 19 (18-20) | 36 (36-37) | 28 (28-28) |
| 6 | new | 19 (19-19) | 16 (15-16) | 10 (10-10) | 19 (19-19) | 28 (28-28) |
| 43 | old | 41 (41-41) | 151 (137-153) | 140 (128-144) | 98 (98-98) | 28 (28-28) |
| 43 | new | 32 (32-32) | 39 (38-94) | 34 (33-89) | 19 (19-19) | 28 (28-28) |
| 100 | old | 72 (72-74) | 306 (295-342) | 297 (285-332) | 216 (216-216) | 28 (28-28) |
| 100 | new | 52 (52-52) | 91 (76-96) | 86 (71-91) | 20 (20-20) | 28 (28-28) |

### Service worker page that serves 50 cached files

| profile MB | side | Minstr | wall ms | longest block ms | peak RSS MB | KB written |
|---|---|---|---|---|---|---|
| 0 | old | 84 (84-84) | 32 (31-35) | 11 (10-12) | 20 (20-20) | 164 (164-164) |
| 0 | new | 84 (83-84) | 33 (32-35) | 11 (10-11) | 21 (21-21) | 164 (164-164) |
| 1 | old | 85 (85-85) | 37 (36-38) | 12 (12-12) | 21 (21-21) | 164 (164-164) |
| 1 | new | 84 (84-84) | 32 (32-36) | 12 (11-13) | 21 (21-21) | 164 (164-164) |
| 6 | old | 88 (87-88) | 50 (50-54) | 25 (25-26) | 38 (38-38) | 164 (164-164) |
| 6 | new | 85 (84-85) | 36 (32-39) | 12 (12-12) | 21 (21-21) | 164 (164-164) |
| 43 | old | 113 (113-115) | 174 (174-194) | 146 (146-167) | 98 (98-98) | 164 (164-164) |
| 43 | new | 92 (92-92) | 48 (34-72) | 12 (11-40) | 21 (21-21) | 164 (164-164) |
| 100 | old | 156 (153-156) | 738 (292-889) | 715 (271-866) | 216 (216-216) | 164 (164-164) |
| 100 | new | 103 (103-103) | 40 (39-41) | 13 (10-15) | 22 (22-22) | 164 (164-164) |

### Old device (CPUQuota=25%), wall time and longest block in ms

| case | profile MB | old wall | new wall | old longest block | new longest block |
|---|---|---|---|---|---|
| t | 43 | 501 (498-504) | 8 (8-84) | 494 (491-496) | 0 (0-0) |
| t | 100 | 1202 (1122-1206) | 8 (8-8) | 1130 (1115-1199) | 0 (0-0) |
| put1 | 43 | 1147 (1100-1216) | 11 (11-85) | 630 (595-636) | 6 (6-80) |
| put1 | 100 | 2377 (2214-2378) | 11 (11-75) | 1200 (1108-1273) | 6 (6-6) |
| match | 43 | 510 (506-584) | 93 (93-94) | 501 (497-502) | 88 (88-89) |
| match | 100 | 1292 (1276-1303) | 220 (213-223) | 1210 (1194-1291) | 212 (206-216) |
| put200 | 43 | 2681 (2584-2872) | 942 (928-978) | 2174 (1999-2282) | 933 (917-972) |
| put200 | 100 | 4471 (4414-4683) | 919 (894-921) | 3166 (3103-3390) | 907 (888-915) |

`put200` with the new code writes 51244 KB for 51200 KB of bodies at all sizes. Its longest block (150 to 250 ms) is the page
script itself (200 puts of 256 KiB in JS) and does not grow with the old data; the rise at 100 MB (246 ms against 152 ms) is
a hypothesis: the `fsync` waits for the write-back of the 100 MB copy of the profile that the run just made.

The small case did not get slower: the empty profile and the 1 MB profile are equal within the spread in all cases.

Bad conditions: huge store (100 MB, above). Old device: the table above. Slow network and dropped connection: not on this path
(the pages are on loopback and the change touches storage only). Full disk: a 3 MB tmpfs in a user namespace
(`fulldisk.sh`), a profile with 1 MB of caches, 200 puts of 256 KiB. New code: one message names the log (`cannot write (no storage
space)`), the log of the old data keeps its size and bytes, the log of the new origin is cut back to 0 bytes, and a later `match` of the old
data works. Old code behaves the same way (message, `caches.bin` unchanged).

## Tests

New file `crates/bare/src/cache_store_profile_tests.rs` (17 tests), all pass with the new code:

- round trip of names with non-ASCII text, headers (repeated names), binary bodies, `vary` data, an empty body, status text, response URL;
- order of `keys()`, replace, delete of an entry, delete of a cache, reopen after each step, compared with a memory store;
- two sessions on one profile share the caches; a match after a reopen (vary, `ignoreSearch`);
- a log cut at every byte of the last record (and of the first record) opens with the state before it, and a reader does not
  change the file; a write after a cut starts at the last good record;
- zeros after the last record are dropped, and the next write works;
- a changed byte in the middle gives the origin in memory only and keeps the file; a changed byte in the last body drops that
  record; a changed byte in an old body is a miss for that entry; an unrelated origin never reads the log of another;
- upgrade of a `caches.bin` that the test builds with its own encoder; a session without the Cache API leaves it alone; a crash
  during the upgrade (old file back, leftover temporary file, one log missing, a log that the new code wrote); a damaged old file;
- compaction with a reader that holds an entry; a large origin compacts at the end of the session, not in a tick;
- one put on a large store writes less than 1 KB of the profile files.

Before the change (the new test file with the old code): the 4 behavior tests pass (round trip, steps, two sessions, match); the 11
log tests fail as they must (no log). `one_put_on_a_large_store...` was not run on the old code; the old code rewrites
`caches.bin`, which is 40 x 64 KiB here. `~/.cache/10wh/build t`: `cache_store_profile_tests` 16, `browser_caches_store_tests` 4
(one assertion changed: the profile has a `caches` directory, not `caches.bin`), `browser_idb::log` 4, `browser_navigation_storage` 3,
`profile_tests` 24 pass. Also run: `profile_owner_tests`, `profile_permissions_tests`, `browser_sw_lifecycle_tests`,
`browser_doc_blank_tests`.

## Behavior that changed

- A damaged `caches.bin` no longer stops the first page of a session. One message names it at the first use of the Cache API, that
  session has the caches in memory, and the file stays. `Profile::load()` still gives the error.
- A damaged log, or a body with a wrong CRC, gives a message that names the file; the old code could not have a damaged part of the
  file.
- `Profile::load()` reads the logs (and an old `caches.bin` for origins that have no log) and changes nothing.
- `WebStorage::export()` of a profile reads all logs (tests and drivers only).

## Not tested

- A real power cut. The stops are modeled (see Round 2); the disk is not. A file system that keeps the size but loses the data is
  modeled with zeros; one that reorders unsynced writes is modeled by zeros at any byte of a write, with the later bytes kept.
- Compaction of an origin above 4 MiB during a long session (it waits for the end of the session by design).
- The cost matrix rows (`cost_matrix.sh`): the task names none; the change is in storage code, not in Vex.
- Windows: `sync_dir` does nothing there; `read_at` is the one of the IndexedDB log.
- Bodies above 4 GiB (the format has a `u32` length for a body, as the old file had).

## Noticed, not changed

- `Query::matches` allocates a `Vec` for `vary_names` for each entry at each `match`; a `match` is O(entries) with an allocation each.
- A put that replaces an entry also scans the whole cache (O(entries)).
- The first `match` in a 690-entry cache costs about 20 Minstr more than a match in a 16-entry cache: the replay of the meta data and
  the check of the last frame, which holds up to one second of puts.
- `Profile::load()` and `StorageState::caches` keep the full-copy API for tests.

## Round 2: risk of the file format

Goal: bring the risk of the new profile files down. Method: a test hook, compatibility runs with the older bare, failure runs, a random run.

### The hook and the crash test

`cache_log.rs` has a `#[cfg(test)]` hook that sees each file operation (create, set_len, write, sync_data, sync_all, rename,
remove, sync_dir) and can fail it. The release build has no hook. `cache_log_crash_tests.rs` records a scenario (9 steps: puts, a
replace, a delete of an entry, a delete of a cache, four puts of 600 KB of one URL that end in a compaction, a put after it) with a
copy of the profile folder before each operation. Then:

- each copy (a stop between two operations) must open with the state before or after the flush that it cuts, and the log must take a
  new write and give it back;
- for each append (first write to `sync_data`) the region of new bytes is cut at a byte, filled with zeros from a byte to its end (the
  later bytes are lost, or the size is kept and the data is not), and one byte is flipped. Small regions: every byte. Large regions:
  the first and last bytes and ten between;
- the same for the upgrade of `caches.bin` (its stops: temporary file, rename of each log, directory syncs, removal of the old file);
- each file operation fails once (EIO), in the log scenario and in the upgrade: the flush gives an error or goes on, the disk holds
  the state before or after, a new flush writes the state, and a reopen holds everything.

Each origin has its own log, so a stop between two origins gives the state after for one and before for the other. That is a
valid state: no page sees two origins.

Result: 5256 stops in the log scenario (before the last sampling change) and 596 in the upgrade. All pass. A flipped byte that
damages a head or a length gives a refused origin (empty in memory, message, file not changed): 34 and 2 stops. Only flipped bytes
do that, never a cut or zeros.

### Bugs found and fixed

1. A first write that a power cut left as zeros (the size kept, the data not; also a head that is right up to a byte and zeros after)
   was refused as "not the file of this origin". Now `head_of` reads it as a torn first write (empty log, cut at the next write).
   The rule: the file equals the expected head up to a byte and has only zeros from there to its end.
2. A last frame whose head was cut by zeros (a length is zero, so the frame seems to end before the end of the file) was refused as
   damage. Now a frame with a wrong CRC is torn when the rest of the file after its computed end is only zeros. A bad frame that is
   followed by data stays damage.
3. After a failed directory sync of a new file (the file was written and synced), the next flush did not sync the directory again,
   so the name of the log could stay unsafe. Now the failed first write is undone (`set_len`) and the next flush is a first write again.

The crash test found 1 and 2 on the head `32651c7c`. Bug 3 came from reading the code, and the failing-operation test covers it.

### Older bare and the new one (`compat/compat.sh`, my own profile folder)

One origin, LocalStorage, a cookie, IndexedDB and 17 cache entries (16 x 64 KiB). Old (`2b0c4784`), new, old, new, old, new:

- The old bare opens the upgraded profile without a crash. LocalStorage, cookies and IndexedDB are all there, and it keeps writing
  them; the new bare sees every one of them. It sees no Cache API data (it looks for `caches.bin`, which is gone), and its own
  cache writes go to a new `caches.bin`.
- The new bare finds that `caches.bin` and takes over only the origins that have no log. Here the origin has a log, so the cache
  entries that the old bare wrote (step 3 and 4) are dropped when the file is removed. Nothing else is lost.
- The new bare never failed after the old one. The `caches/*.log` files were not changed by the old bare.

So an older bare loses only the cache entries that it writes itself, and only for origins that already have a log. The old code
cannot damage anything, so the design does not change. (To keep those entries too, the upgrade would have to merge into an
existing log: not done.)

### Failures (real files, `compat/../multi.sh`, `fulldisk.sh`)

| case | old (`2b0c4784`) | new |
|---|---|---|
| profile folder read-only (no `profile.lock`) | refuses the profile: "cannot open profile.lock" | the same |
| folders read-only, files writable, put on a new origin | message "cannot write (permission denied)", page goes on, old data stays | the same, names the log |
| 3 MB tmpfs, 200 puts of 256 KiB | message "cannot write (no storage space)", old data stays | the same; leaves an empty log of the failed origin |
| lock held by another process (`flock`) | "the profile is in use by another process" | the same |
| two real processes, the first holds a page 6 s | the second: "in use by process N"; the first ends ok; its data is kept | the same |

A failed `fsync` of a log and of the directory: tested with the hook (above). No panic in any case.

### Seeded random run

`cache_store_profile_random_tests.rs`: 40 seeds x 120 steps of put (small, empty, 300 to 700 KB), delete of an entry, delete of a
cache, open, flush, and reopen (with or without the last-flush rule), on two origins, against a plain model (ordered list of
caches with ordered entries). Large bodies make the log pass its floor, so compactions run. All pass.

### Numbers

The write path did not change (the hook is compiled out; the changed code runs on error paths and at open). Start 45 MB profile,
one 5-byte put on another origin, 3 runs on the new head: 16 Minstr, 11 to 18 ms, 6 to 9 ms longest block, 19 MB RSS, 32 KB written.
This equals the first measurement.

### Risk that is left

- A real power cut and a real file system that reorders writes in a way that the models do not cover (for example, a rename that
  survives while the synced data of the file does not: the code syncs the data first, so this is a file system bug).
- A damaged byte in a head or a length (bit rot) refuses one origin until the file is deleted. The old code refused the whole profile.
- A failed upgrade (cannot write) leaves the old `caches.bin` and gives that session an empty Cache API in memory (message names the
  file).
- The older bare loses the cache entries it writes itself (above).
