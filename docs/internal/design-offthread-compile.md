# Design: compile scripts on a worker thread while they download (2026-11-29)

Status: measured, not built. The owner reviews this document before any code is built. This document changes no product code.

Owner request (2026-11-29): take the useful ideas of Ladybird's LibJS. Measure first, then write a design for each idea that passes the bar (5 MiB or 2% CPU). Measurements: `progress/2026-11-29-ladybird-ideas-measure.md`.

## 1. Summary

- **Compile is 9.5% of the CPU of the public journeys.** The load compile (`compile_unit`: pre-parse, then the compile of the top level) is 5.2%. The lazy compile of functions at their first call is 4.2%. Both run on the page thread.
- **On some pages compile is a large part of the work before ready.** nodejs.org: 74.9 ms load compile of 237 ms CPU (32%). docs.github.com: 64.0 of 331 ms (19%). python docs search: 28.7 of 129 ms (22%). 11 of 46 journeys have 20 ms or more of load compile.
- **Most of the machinery exists.** `parse_ahead.rs` is a claim table with one worker thread and a generic `Job`. `code_cache.rs` keeps a portable compile result (`PortableUnit`) that a realm binds to its own atoms. Vex has no production `Job`, so the browser does not use the worker today (`progress/2026-11-22-js2-portable-cache.md`).
- **Recommendation: O1.** A `Job` runs `compile_unit` on the worker when the body of a script arrives, and gives a `Send` form of `PortableUnit`. The page thread installs it through the code cache path that exists.
- **Expected gain: time to ready, not CPU.** Up to the load compile time of each page moves off the page thread (nodejs.org up to 75 ms, docs.github.com up to 64 ms; hypothesis). Total CPU stays the same or grows a little. This trades one more busy core for less waiting, which the owner must accept (resource priority).

## 2. How this was measured

- Machine: archMachine, shared with other agents (load average 2 to 5). Thread CPU time (`CLOCK_THREAD_CPUTIME_ID`), not wall time.
- Build: main `8c09b352` plus a probe (never shipped). Spans around `compile_unit` (load compile, which runs only on a code cache miss) and `Lazy::compile` (lazy compile). The two share one depth counter, so nested compiles count once.
- Inputs: the 48 public journeys of `tools/drive/public`, live sites. curl-se and duckduckgo failed on all runs and are not counted.
- Runs: 3. The share is the sum of the medians of each journey over the process CPU (`wait4`). Per run: load compile 4.92%, 5.27%, 5.35%; lazy compile 3.99%, 4.18%, 3.89%.

| Journey               | Load compile ms | Lazy compile ms | Process CPU ms | Load share |
| --------------------- | --------------: | --------------: | -------------: | ---------: |
| substack-home         |            85.2 |            73.0 |           5308 |       1.6% |
| nodejs-org-home       |            74.9 |            27.8 |            237 |      31.6% |
| github-docs-home      |            64.0 |            53.7 |            331 |      19.3% |
| nextjs-docs           |            36.9 |            71.7 |            619 |       6.0% |
| rust-book-search      |            34.1 |             8.7 |            202 |      16.9% |
| wikipedia-main-random |            32.9 |            19.3 |            225 |      14.6% |
| craigslist-home       |            32.3 |            20.1 |            901 |       3.6% |
| python-docs-search    |            28.7 |             3.5 |            129 |      22.2% |

Limits: ready time was not measured, only CPU. How much of the load compile overlaps a wait for the network depends on each page.

## 3. The current design

- The browser downloads a script body, then calls the Vex loader on the page thread. `code_cache::get_or_compile` looks up the text identity. On a miss it runs `compile_unit` and keeps a `PortableUnit` (the source, the atom units and a `UnitCode<u32>` with local indexes).
- `parse_ahead.rs` claims a (text identity, mode) entry before it copies the text, runs one worker thread, and gives the result to each waiter. It has tests and no production user.
- Blockers to run `compile_unit` on another thread:
  - `PortableUnit.source` is `Rc<str>`, and each `Child` holds `Option<Rc<Level>>` (`compile.rs:108`). Neither is `Send`.
  - The cache is per thread (`RefCell` in `code_cache.rs`).
  - `compile_unit` interns atoms in `SharedAtoms`. That is a `Mutex` and is safe on any thread, but the worker would hold the lock against the page thread for each atom.

## 4. How other engines do it

| Engine         | Off-thread compile                                                                                                                                                  | Source                                                    |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------- |
| Ladybird LibJS | `compile_parsed_program_off_thread()`: parse and compile need no VM. The script finishes on the main thread. The syntax tree lives only as long as the compile job. | `Libraries/LibJS/Rust/src/compile.rs` at `0656dae1`, read |
| V8 / Chrome    | Streaming compile: the parser runs on a worker while the bytes download. The top level and the eager inner functions compile there.                                 | From memory: to verify                                    |
| SpiderMonkey   | Off-thread parse of large scripts on helper threads.                                                                                                                | From memory: to verify                                    |
| QuickJS        | None.                                                                                                                                                               | From memory                                               |

## 5. Options

### O1: compile the unit on the worker, install on the page thread (recommended)

- **Data structures.** A `SendUnit`: `Arc<str>` for the source, the atom units as `Box<[u8]>` or `Box<[u16]>` (as `AtomUnits` now), `UnitCode<u32>` with each scope chain flattened to an index into one `Vec<Level>` that the unit owns. A `Job` with `Out = Result<SendUnit, String>`.
- **Algorithm.** When the body of a classic script or module arrives (`browser_fetch.rs`), the browser submits it to `Ahead`. The worker runs `compile_unit` with a local atom table, so it takes no lock on `SharedAtoms`. When the page thread needs the script, it takes the result (it waits only if the job still runs) and installs it through the code cache path that binds atoms and code indexes. The cache keeps the entry, so a later realm with the same text hits it.
- **Complexity.** The same compile work. One more pass over the atoms at install (the cache does it already for a hit).
- **Memory.** One copy of the text for each queued job (the claim table copies it once). The worker thread stack is 8 MiB of reserved address space, not resident memory. The worker ends after 2 s with no work (`Job::PARK`).
- **Expected gain.** Time to ready down by up to the load compile of each page (hypothesis: about half of it, because a script that blocks the parser is needed soon after it arrives). CPU about the same.

### O2: pre-parse on the worker, compile on the page thread

- The worker gives only the facts and the early errors. The page thread compiles the top level.
- Less change, because no code crosses threads. The gain is the pre-parse share of `compile_unit`, which is not measured. Choose O2 only if the probe of the build shows that pre-parse is most of the load compile.

### O3: no thread; a disk code cache

- It removes the compile on a repeat visit only. Its work is paused because verify costs as much as compile (`bare-disk-caches`, 2026-11-22). A cold load gains nothing. It adds to O1; it does not replace it.

### O4: compile lazy functions ahead on the worker

- Compile the functions that the top level calls at once, before the call. It needs a guess that can be wrong, and lazy compile is short per function (4.2% over 1,544 calls on react.dev is about 25 µs each). Not now.

## 6. Plan

1. Probe: split `compile_unit` into pre-parse and top-level compile on the public journeys (decides O1 or O2).
2. Make the unit `Send`: `Arc<str>`, flat scope chains, a local atom table in the compile. Tests: a unit made on another thread installs and runs the same as one made on the page thread (code cache tests).
3. The `Job` and the browser hook in `browser_fetch.rs`, behind `BARE_COMPILE_AHEAD=1`. Tests: a script that is still compiling when it is needed waits and runs; a page that closes cancels its jobs; a syntax error reports the same message and line.
4. Measure: `journeys.sh ready` (time to ready and the CPU of all threads), 5 runs, on an idle machine for wall time, and the cost rows of the touched subsystems.
5. Default on when ready time falls and total CPU grows by less than 2%.

## 7. Open questions

- Owner decision: is a second busy core during load acceptable for less time to ready? The total CPU does not fall.
- `SharedAtoms` interns while the page thread runs. A local table on the worker avoids the lock, but the install pays one more intern pass. The probe of step 1 measures it.
