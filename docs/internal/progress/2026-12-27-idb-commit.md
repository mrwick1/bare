# An IndexedDB transaction commits at the next task

## Problem
Apps run many small transactions one after another. Each transaction waited about 4 ms of idle time before it committed. A chain of 2,000 transactions took 9 s of wall time and 0.7 s of CPU.

## Cause
`kick` in `crates/bare/src/shims/idb.js` checked for the commit with `setTimeout(f, 0)`. A nested `setTimeout` has a minimum of 4 ms. The chain of `oncomplete` handlers nests the timers.

## Design
The commit check uses `task(f)` of the same file: a `MessageChannel` task. It has no minimum delay. Its callback runs in a new task, after all microtasks of the current one. So a request that comes several microtask hops later (an `await` chain, the `idb` wrapper) still reaches the transaction. The rule is the same as before: commit only when control returned to the event loop with no request pending.
Rejected: commit at the first empty microtask. It breaks the `idb` wrapper pattern.

Order against other tasks. The scheduler has one queue ordered by (due time, sequence). A message is due at `now`; a `setTimeout(0)` is due at `now` while the nesting level is below 6.
- A timer or a message that the page queued BEFORE the transaction went idle runs before the commit task, as before. It can still make a request on the transaction. Chrome and the standard throw `TransactionInactiveError` there, so bare stays more tolerant than Chrome, as before. Tests record this (`a_request_from_a_task_queued_before_the_transaction_went_idle`).
- Changed (hypothesis, from the scheduler rules, not tested): a timer from the 6th nesting level (clamped to 4 ms) that was queued before the idle point used to run before the commit timer (same clamp, earlier sequence). Now the commit task runs first, and that request throws `TransactionInactiveError`, as in Chrome. A page that depends on this is rare: it must chain 5 timers and then touch an old transaction.

`tasks` (the queue of `task`) holds one entry for each pending message. It is short: one entry for each transaction that waits to commit, plus one step task for each transaction that runs a long batch. `Array.prototype.shift` on it is cheap for the chains here.

## Numbers
Machine: archMachine (Ryzen 9 5900HX), shared with other builds, so wall times are upper bounds. Pages: `~/.cache/10wh/probe/p/idbtx_N.html` (N transactions in a chain, one `put` each). 3 runs each. Instructions are identical in the 3 runs (spread under 0.1%).

| Page | Before wall | After wall | Before instr | After instr | Before CPU | After CPU |
|---|---|---|---|---|---|---|
| 100 tx | 0.53 s | 0.08 s | 45 M | 36 M | 0.05 s | 0.02 s |
| 400 tx | 1.84 s | 0.10 s | 127 M | 89 M | 0.14 s | 0.04 s |
| 2,000 tx (huge) | 8.9 s | 0.18 s | 567 M | 379 M | 0.58 to 0.71 s | 0.14 s |
| 2,000 readonly tx | 8.9 to 9.0 s | 0.14 to 0.17 s | 580 M | 388 M | 0.58 s | 0.09 to 0.13 s |
| 400 tx, old device (CPUQuota=25%) | 1.86 to 1.88 s | 0.23 to 0.39 s | 127 M | 89 M | | |

Wall times of the first three rows are the total of 3 runs divided by 3. Peak RSS: 17.8 MB before, 18.9 to 20.2 MB after (the `MessageChannel` is created at the first use).
Small input did not get slower: 100 tx is 20% fewer instructions.

Cost rows (`idb_load`, glibc, min of 3): scale 1: 342.5 M to 343.0 M (+0.1%); scale 10: 3,259.0 M to 3,262.4 M (+0.08%). Under the +0.5% rule. Jemalloc not run (the row is under the limit under glibc).

## Durability
The commit calls `idb(4, id)`. It moves the ops into the pending frames in memory (`browser_idb_log.rs`). The frames go to the file at most once a second, with `fsync` at close and after a snapshot. This change moves the commit call earlier by 4 ms. It does not add a write or an `fsync`. With the chain faster, more commits fall in one second, so the write rate is not higher than 1 for each second, and the old slow chain (9 s) wrote more often over its life than the new one (0.2 s). `bare --run` has no profile (`strace -c` shows 4 `write` calls and 1 `pwrite64` before and after, and an empty data folder), so the log write rate was not measured with a profile folder. A test with a profile folder (`a_chain_of_commits_with_a_profile_survives_a_restart`) writes 300 commits and reads 300 rows after a restart.
A crash or a killed process can lose the commits of the last second that are not in the file. This did not change.

## Not changed: `done` and `blocked`
With 1,000 write transactions open at once, `done` calls `blocked` for every waiting transaction, and `blocked` walks the list. It is cubic in the worst case. Measured on `idbopen_1000.html` (1,000 overlapping `readwrite` transactions made in one loop): 5,953 M instructions before, 5,803 M after, 1.4 s CPU. The commit change does not touch it. A fix needs a list of waiting transactions for each store, so it is more than a few lines. Reported, not fixed.

## Tests
New file `browser_idb_commit_task_tests.rs`: 10 tests. They pass on the old code, except `the_chain_needs_no_timer_wait`, which counts the virtual time of 30 transactions (104 ms before, at most 3 ms after). The profile test was added after and ran on the new code only.
Run: `cargo test -p bare --lib browser_idb` (39 tests before the profile test was added, all pass).

## Not tested
A real device. A page that chains 5 or more timers and then uses an old transaction. A profile folder with the log write count. The jemalloc cost rows. `t` over all covering tests (only the `browser_idb` filter ran).
