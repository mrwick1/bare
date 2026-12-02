# Temp folder cleanup, memory release and resource benchmark

## Problem

archMachine measured 4,643 `bare-mcp-*` folders in `/tmp` in two days (213 on the last day).
Every folder was empty or held only failure pictures. The server removed a capture folder only on `close`.
A server that ended, or was killed, left its folders. Closing the last session also did not return memory:
8 closed sessions on a heavy page left 21.4 MB PSS against 15.3 MB for a fresh server.

## Change

- `crates/mcp/src/scratch.rs`: at the end of input the server removes every `bare-mcp-<own pid>-*` folder (capture folders, `-shots`, default `-downloads`).
  A download in the default folder is removed with it: no client can read it after the end of input.
  A `downloads_dir` that the user gives is never touched.
- At start the server removes `bare-mcp-<pid>-*` folders whose pid is dead and whose owner is this user (`kill(pid, 0)` gives ESRCH).
  Windows: no stale sweep (no cheap dead-pid check); the end-of-input removal works.
- A failed tab load removes its capture folder.
- When a session thread has no live session left, it calls `malloc_trim(0)` (glibc, Linux). Other targets do nothing.

## Benchmark

`tools/bench/resource_bench.py BINARY --runs 3`. Release build, loopback pages (light: 5 elements; heavy: 1,500-row table and 2,000 script-built nodes), headless.
Median of 3 runs. Host: archMachine, 16 logical CPUs, shared with other work. Base is origin/main `19a038fe`.
"Closed" is 1 s after the last `close`. Idle CPU is over 10 s. Cold is spawn to the first `open` reply.

| Page | Sessions | Cold ms (base / fix) | PSS open KiB (base / fix) | PSS closed KiB (base / fix) | Threads open / closed | Idle CPU ms open / closed | Children | /tmp bytes | Profile bytes |
|---|---:|---|---|---|---|---|---:|---:|---:|
| light | 1 | 20 / 17 | 15,239 / 15,223 | 15,148 / 14,930 | 4 / 3 | 0 / 0 | 0 | 0 | 5 |
| light | 8 | 18 / 17 | 20,361 / 20,322 | 17,386 / **15,196** | 11 / 3 | 0 / 0 | 0 | 0 | 40 |
| heavy | 1 | 36 / 29 | 16,774 / 16,890 | 15,663 / **15,342** | 4 / 3 | 0 / 0 | 0 | 0 | 5 |
| heavy | 8 | 28 / 28 | 30,445 / 30,087 | 21,417 / **15,765** | 11 / 3 | 10 / 0 | 0 | 0 | 40 |

Open-state numbers are equal within noise: the change touches only the close path. The profile column is bytes of the profile dirs: an empty profile is a few KiB, so this bench does not show the size of a used profile.
Disk written to `/tmp` is 0 at the end of each case: the capture folders are empty and removed on `close`.

8 open, screenshot and close cycles in one server, then end of input (3 runs):

| Binary | `bare-mcp-*` folders before exit | after exit | PSS after all closed (KiB) |
|---|---:|---:|---|
| base | 1 | **1** (`-shots` stays) | 21,051 / 21,235 / 21,210 |
| fix | 1 | **0** | 20,211 / 16,606 / 24,443 |

The cycle PSS of the fix varies from 16.6 to 24.4 MB: `malloc_trim` cannot free a page that a live allocation shares. Mark the median gain on this row as hypothesis-level; the 8-session rows above are the clean comparison.

## Cage screen (report only, default unchanged)

`cage` 1 client `sleep`, `WLR_BACKENDS=headless`, run directly, not through `screen_create`. Two runs each, PSS of the cage process after 4 s:

| Renderer | PSS KiB |
|---|---:|
| `WLR_RENDERER=gles2` | 103,278 / 104,092 |
| `WLR_RENDERER=pixman` | 9,017 / 9,006 |

offstage allows `cage.renderer = "pixman"` (`internal/config`, `OFFSTAGE_RENDERER=pixman`). The GLES renderer costs about 95 MB more for an empty screen.
Not measured: a screen through offstage with a browser window, and the speed of pixman on a heavy page.

## Profiles

83 profiles use 1.7 GB in `~/.local/share/bare/profiles`. The five largest are 283, 239, 185, 175 and 111 MB.
In `wa-e0`, 283.6 of 283.7 MB is one IndexedDB log file (`idb/<id>.log`). No profile is older than 7 days, so an age-based `gc` would free nothing today.
No `profile list` or `gc` command is added: the size comes from IndexedDB log growth, and that needs its own fix (compaction), not a delete tool.

## Checks

- `cargo test -p bare-mcp --test scratch_cleanup_tests`: fails without the change (the dead-pid folder stays), passes with it.
- Removed on this machine: 213 `bare-mcp-<dead pid>-*` folders in `/tmp`, 840 KiB. No live pid, no other path.
- Cost gate: no engine path changed (only `crates/mcp`); no cost row applies.
- Not tested: Windows build and run; macOS; a client that kills the server (stale sweep covers the next start only).
