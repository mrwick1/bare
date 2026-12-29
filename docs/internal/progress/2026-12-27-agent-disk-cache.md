# bare-mcp and bare-drive use the HTTP disk cache

Follow-up of `2026-11-22-http-disk-cache.md`. That entry left the driver and the MCP server out ("Their test sessions use memory only"). This entry changes that choice and keeps its reason: a test run must repeat.

## Problem

Each new `bare-mcp` or `bare-drive` process fetched every public asset of a site again. A page with 87 assets at 100 ms per reply took about 1.26 s. A cache hit takes 0.06 to 0.10 s. An agent starts a new process for each conversation, so the first visit of a known site always paid the full cost.

## Cause

`Host::new` (`crates/mcp/src/host.rs`) and `Session::new` (`crates/drive/src/run.rs`) used `Client::new()`. Only `session_client()` in `crates/bare/src/main.rs` called `with_disk_cache`.

## Rule (decided here)

The disk cache is on for a session that has, or would have, a disk profile. It is off for a session that asks for isolation.

| Entry point | Disk cache |
| --- | --- |
| `open` with no options (profile `default`) | on |
| `open profile=NAME`, `profile_mode=disk` | on |
| `open` when `default` is locked by another process (the session is in memory, no isolation was asked) | on |
| `open profile_mode=memory` | off |
| `open state=…` with no profile, `ensure_session` | off |
| `open fresh=true` | off (it is a clean client, as before) |
| `BARE_DATA_DIR=` empty (profiles off) | off |
| `bare-drive` with a disk profile (the default when profiles are on) | on |
| `bare-drive --profile-mode memory`, `--export-fixture-tape` | off |
| `run_steps` (MCP), `run_suite`, `bare-drive --suite` | off: no profile, so the run repeats |
| `BARE_CACHE_DIR=` empty | off everywhere |
| Record, replay, virtual clock, custom trust roots | off, as before (`Client::disk`) |

Why this split: a session with a disk profile keeps its logins between runs already, so it does not repeat exactly. A memory session, a saved state and a suite are what tests and clean checks use.

Share of ordinary agent calls: a plain `open` uses the profile `default`, so all of them are covered when profiles are on (release binary outside `target/`, or `BARE_DATA_DIR` set). A plain `open` while another process holds `default` also uses the cache. In `--host` mode the host process serves all agents with one cache. The host takes `XDG_CACHE_HOME` from the client, not `BARE_CACHE_DIR` (a `BARE_*` setting that the host cannot take makes the client use its own process).

Tests stay off the real folder. `bare_os::agent_cache_dir` gives no folder in a debug build or in a binary under a cargo `target/` directory when `BARE_CACHE_DIR` is not set. The same rule `data_dir` uses for the profiles.

## Design

- `Host` keeps its memory-only client `net` and a second client `disk`, a fork of `net` with the disk tier. It is made at the first session that may use the disk. Both share the connections and the memory cache. A memory session forks `net`. The CRL store folder is a process-wide setting that the first client with a disk tier sets (`revocation::use_dir`), so it waits for the first disk session.
- `bare_drive::run::disk_client()` is the one place that builds the client for the driver. `bare` keeps its own `session_client()` (it uses `cache_dir`, with no dev-build guard).
- Rejected: a disk tier on the one `Host` client with a flag per session. A flag in each request path would cost a branch for each request in `bare`, and the leak below shows that state of this kind must be explicit.

### A bug that this change found

The workers of a client are shared by all its forks (`parallel.rs`). A worker is made for the first fork, and a job took the jar, site, identity, log, capture and routes of the fork that spawned it, but not the disk tier. A memory session in a process that had a disk session wrote its replies to disk through the worker of the first fork. Fixed in `parallel.rs`: a job also takes the disk tier of its fork (`Client::disk_tier`). Test: `disk_cache_fork_tests.rs`. The MCP test `a_saved_state_with_no_profile_writes_nothing` found it.

### Cost per request

`name()` made the file name with 64 `write!` calls for each lookup. It uses a table now. The part that is left is one SHA-256 and one `open` for each request.

## Privacy

- Written to disk: only what `disk_allowed` and the existing rules allow. A public or immutable GET, with no caller header, no cookie sent and no `Set-Cookie`, no `Vary` other than the encoding. This did not change.
- A reply is never read for a request that has a cookie line (`lookup`), so a profile with a login never gets a shared reply for a credentialed request.
- All profiles of a user share one cache folder, across processes and across time. To stop a page from learning by timing that another site loaded a URL, the disk key now has the site of the page (`Client::set_site`, the top-level site for a frame). Chrome partitions its cache in the same way. `bare --run` and `bare --window` get the same key. Old entries stay unread until the eviction removes them. The cost: a font or a library of a shared CDN is fetched once for each site that uses it.
- Two profiles that open the same site still share its public replies.
- New: the CRL files go to `<cache>/crl` for a process that has a disk session. Public data, named by a hash of the CRL address (one per issuer, not per site).
- A memory session reads what the disk session of its own process put in the shared memory cache (this was true before). It never reads or writes the disk itself.

### A leak on main that this change found (2026-12-29)

`send_once_mode` stored a `public` reply to a request with a caller header such as `x-auth-token` as shared. Another profile of the same process then got the reply from the memory cache, and the reply also went to disk in `bare`. The leak came with #1517, which let such replies into the cache. `Plan::named` now finds a request with an author header other than `sec-fetch-*`, `accept`, `accept-language` and `referer`. The reply of such a request belongs to the profile that asked, and never goes to disk.

### Servers of this machine

A development server often sends `max-age` for a file that changes a minute later. `bare-mcp` and `bare-drive` keep the replies of loopback hosts off the disk, so a new process always sees the new file. A caller that sets `BARE_CACHE_DIR` gets the cache for these hosts too.

Tests: `crates/net/src/http_private_cache_tests.rs` (5): a token header, `private` and `no-store` replies, a profile with a login, `Vary: Cookie`, and a server of this machine.

### Pictures did not use the cache (2026-12-29)

`d221c3dce` gave the request for a picture an `Accept` header. `Plan::cacheable` allowed only the Fetch Metadata and `Referer`, so from then on no picture came from the memory cache or the disk. `Accept` is allowed now. A reply that depends on it says `Vary: Accept`, and `vary_ok` still keeps such a reply out. Test: `images_accept_tests::a_picture_comes_from_the_cache_the_second_time` (2 requests before, 1 after).

## Correctness

Covered by the tests of `2026-11-22-http-disk-cache.md`: stale entries and revalidation with `ETag` and `Last-Modified`, a 304 that makes a reply private, `private` and `no-store`, a corrupt, truncated or old-version file, concurrent writers, the size cap and the order of eviction. New tests: a killed writer (a half-written `.pending` and a torn `.size`), a read-only folder, a file where the folder should be, the fork leak, and the MCP rules above. A full disk fails the write like a read-only folder: the writer ignores the error, and the request is not slower (the write is on the writer thread).

A request with `cache: no-store` or a reload goes through the same decision as for the memory cache. The disk tier is below it, so it has no rule of its own.

## Measurements

Machine: archMachine (Ryzen 9 5900HX), shared with other builds (load average 18). Release builds with symbols. Base: origin/main `36c58101` built the same way (`bare-mcp-main`). Change: this branch. A local Python server serves a page of N assets (one style sheet, scripts, and images of 70 bytes) with a pause on each reply. Each run starts a new empty cache and data folder, then runs three processes in a row. Each process starts `bare-mcp`, calls `open`, waits 0.3 s and closes stdin. 5 runs per cell, median and (min–max) of the `open` call in ms. "Requests" is the number that the server saw in the second process. `public, max-age=31536000, immutable` replies unless noted.

| Assets, ms per reply | First visit, base | First visit, change | Second visit, base | Second visit, change | Requests 2nd, base → change |
| --- | --- | --- | --- | --- | --- |
| 5, 0 | 62 (62–63) | 62 (62–63) | 63 (62–63) | 16 (15–21) | 6 → 1 |
| 5, 20 | 98 (98–99) | 97 (97–99) | 98 (98–99) | 37 (36–43) | 6 → 1 |
| 5, 100 | 256 (255–269) | 256 (255–256) | 264 (254–272) | 118 (112–118) | 6 → 1 |
| 21, 0 | 73 (67–79) | 63 (63–65) | 69 (66–77) | 33 (27–34) | 22 → 1 |
| 21, 20 | 110 (105–117) | 99 (98–103) | 108 (101–130) | 54 (40–55) | 22 → 1 |
| 21, 100 | 263 (257–272) | 257 (253–261) | 261 (256–268) | 119 (119–122) | 18 → 9 |
| 87, 0 | 150 (148–162) | 149 (148–149) | 149 (148–153) | 67 (59–67) | 54 → 37 |
| 87, 20 | 243 (240–244) | 244 (242–286) | 244 (239–244) | 63 (48–68) | 42 → 24 |
| 87, 100 | 637 (636–641) | 642 (640–646) | 636 (636–641) | 126 (122–141) | 32 → 13 |
| 21, 300 (slow network) | 662 (657–673) | 662 (658–670) | 663 (659–674) | 317 (315–322) | 13 → 8 |
| 21, 20, private replies only | 104 (98–111) | 98 (98–103) | 103 (99–119) | 98 (98–102) | 22 → 22 |
| 87, 20, private replies only | 250 (247–255) | 246 (245–250) | 251 (243–260) | 246 (244–248) | 42 → 42 |

- The table is from before the key had the site of the page. With that key, on main `cc667a61`, 5 runs, second visit in ms: 5 assets at 20 ms 101 → 37, 21 at 20 ms 103 → 59, 87 at 20 ms 245 → 68, 87 at 100 ms 651 → 123, 21 at 300 ms 657 → 313. First visits and private replies: equal within the spread. The requests of the second visit are the same as in the table.
- The second visit of a big page still asks for what the first process did not finish. The first process leaves 0.3 s after `open`, so the late images are not stored. Each visit adds what it finishes: one page of 87 assets at 100 ms: 52, 33, 15 and then 1 request in four processes that live 1 s each (`dbg3.py`). A session that lives longer fills the cache in one visit.
- The third visit (`warm2` in the data) of the 87-asset page at 0 ms is slower than the second one (about 115 against 67 ms): all images are present, so the page does the work for all of them before `open` returns. The same page twice in one process (memory cache) took 64 to 98 ms in the first measurement. Hypothesis: the CPU time of the page, not the disk read.
- No visible cost on the first visit, or on a page with private replies only: the medians are equal within the spread. The exit of the process: 14–17 ms for both (`close` of stdin to the end of the process).
- Instruction count of the whole process (open and exit), `perf stat -e instructions:u`, 8 runs: 5 assets 18.64 M → 18.79 M (+0.8%), 21 assets 25.84 M → 26.24 M (+1.5%), 87 assets 36.33 M → 37.16 M (+2.3%). About 0.15 M fixed and 9 000 instructions for each request. That is 0.2 ms of CPU on a 150 ms open. The count is the same with a warm cache.
- A folder with 65 000 files of 4 KiB (254 MiB, below the cap) and one with 65 535 files (crossing the cap on the first writes), copied with `cp -a` and synced: process start 19–31 ms against 24–31 ms for base, `open` 63–70 ms against 64–69 ms, exit 17–22 ms against 14–17 ms. The scan of the folder and the eviction run on the writer thread. The files that eviction removed were 1 100 to 1 800 in the runs that crossed the cap. Start is lazy: `Disk::new` reads nothing.
- Server down after the first visit (assets on a second origin that is stopped): 21 assets on a second origin. Base: the third visit shows `connect refused` for every asset. Change: no error, the page loads from the cache. The document itself is never cached, so the page origin must stay up.
- `CPUQuota=25%` (`systemd-run --user --scope -p CPUQuota=25%`): 21 assets 0 ms: 63 → 63 (first), 69 → 33 (second); 87 assets at 20 ms: 241 → 242 (first), 243 → 78 (second). The 87 assets page at 0 ms gains nothing on the third visit (146 against 147 ms): it is CPU bound.
- `bare-drive` (the page of 6 assets, `drivecheck.py`): default profile 3 → 1 requests, `--profile-mode memory` 3 → 3, `BARE_CACHE_DIR=` empty 3 → 3, `BARE_DATA_DIR=` empty 3 → 3.

### Again on main of 2026-12-29

Base: main `7587957ac`. 5 runs per cell, load average about 15, `BARE_CACHE_DIR` set (loopback). Median (min–max) of the `open` call in ms.

| Assets, ms per reply | First visit, base | First visit, change | Second visit, base | Second visit, change | Requests 2nd, base → change |
| --- | --- | --- | --- | --- | --- |
| 5, 20 | 76 (58–91) | 83 (78–184) | 55 (51–66) | 50 (44–51) | 6 → 1 |
| 21, 20 | 92 (77–110) | 92 (77–104) | 73 (65–165) | 47 (39–52) | 22 → 1 |
| 87, 20 | 149 (144–161) | 162 (142–168) | 138 (134–152) | 51 (47–99) | 73 → 17 |
| 87, 100 | 549 (538–568) | 541 (540–567) | 536 (528–554) | 129 (125–760) | 33 → 13 |
| 21, 20, private replies only | 94 (90–149) | 78 (77–151) | 77 (74–92) | 67 (63–86) | 22 → 22 |

The same `open` of public sites over TLS, one series of three processes for each build: `react.dev/learn` third visit 934 → 669 ms, Wikipedia 969 → 657 ms, `docs.rs/serde` 646 → 467 ms. `github.com/rust-lang/rust` and the Guardian vary more between two visits than between the builds. The text of the pages was the same.

Scripts and data: `~/.cache/10wh-notes/fix/agent-disk-cache/` (`srv.py`, `bench.py`, `ibench.py`, `bigfolder.py`, `drivecheck.py`).

## Tests

- `crates/mcp/tests/open_disk_cache_tests.rs` (6): a second process reads the cache, memory mode neither reads nor writes, a memory session in a disk process writes nothing, a saved state writes nothing, empty `BARE_CACHE_DIR` or `BARE_DATA_DIR` turn it off, a file in place of the folder is a miss.
- `crates/net/src/disk_cache_fork_tests.rs`, `disk_cache_leftover_tests.rs`.
- Existing: the 8 `disk_cache` tests of `bare-net`, and the MCP tests `open_profile_mode_tests`, `open_default_profile_isolation_tests`, `open_profile_lock_tests`.

## Not tested

- Windows and macOS. `--host` mode with the cache (the host reads `XDG_CACHE_HOME`; no test). A disk that is full (the failure path is the one of a read-only folder). Two agents that write the same cache from two processes at once (covered only by the library test for concurrent writers). The full cost matrix, and test262. A site with a login (the tests use a cookie on a loopback server).
- The `bare` browser window and `--run`: unchanged.

## Cost debt

None known. Per request, the disk tier adds one SHA-256 and one `open` in `bare-mcp` and `bare-drive`, as it did in `bare` since 2026-11-22.
