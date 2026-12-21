# Goal: Teams idle at 750 MiB (2026-12-20)

The owner set this goal on 2026-12-20. Three model families work toward it. One orchestrator session measures every result.

## Target

| Metric                         | Target                 | Baseline (`36cab21e`)        |
| ------------------------------ | ---------------------- | ---------------------------- |
| Idle-end PSS, median of 5 runs | **≤ 750 MiB**          | 859 MiB (7 runs, 814–968)    |
| Peak PSS                       | no worse than baseline | 1,196–1,224 MiB (3 runs)     |
| Steps                          | 21/21 in every run     | 21/21                        |
| Load L2–7 and chat-switch sum  | no worse than baseline | see the harden verify report |
| Cold-spill stalls              | 0                      | 0                            |

- Journey: `teams-t13-5m.steps` on archMachine, `--profile profiling`, default flags plus `BARE_EVAC_LOG=1`.
- Idle end: the mean PSS in t8+270..300 s.
- Baseline commit: `perf/breakthrough-harden` at `36cab21e`. It is pushed. It is not merged.
- Chrome 155 headless on the same journey: 1,301 MiB idle end, 1,159 MiB after a forced GC.
- The gap to the target is 109 MiB.

## Where the memory is (verified)

Idle end, smaps at t8+285..290, 9 runs on `36cab21e` (harden1..3, diag1..4, probe-d1, probe-d2):

| Group                           | MiB     | Notes                                                                        |
| ------------------------------- | ------- | ---------------------------------------------------------------------------- |
| Vex heap (64 KiB anon blocks)   | 471–572 | Page ~200 live, worker ~150 live. Mapped/live after a compaction: 1.27–1.37. |
| glibc thread arenas             | 215–342 | Arena 1: 249–281 in use, 70–103 free in 48,687–94,636 chunks.                |
| Other anon (large malloc mmaps) | 16–55   |                                                                              |
| Spill and slab files            | 4–22    |                                                                              |

Native live buckets (jemalloc run `p450-je`, 2026-12-17, 314.7 MiB live): Vex code 73.7, shapes 73.6, other Vex 38.8, `gc::summarize` 28.1 (now off), IndexedDB 22.8, CSS 21.0.

Known causes of run-to-run spread:

- `trim_heap` runs only at an idle compaction. Native growth after the last compaction stays resident.
- The page can reach the re-compaction cap (3) early and then miss the compaction near the window (probe-d1: +97 MiB Vex).
- The Teams worker allocates about 40 MiB/s in t8+60..190 s. Live peaks at 355 MiB. 26% of it goes through `crates/bare/src/shims/idb.js`. 97% of its collections are host-forced or external-bytes collections.

Sources: `bare-three-unknowns-2026-12-18.md`, `bare-harden-verify-2026-12-18.md`, `bare-sub450-report-2026-12-17.md`, `bare-heap-sizing-2026-12-18.md` (owner's Downloads folder).

## Candidate levers (not measured)

Each estimate is a hypothesis until the loop below measures it.

| Lever                                                    | Bucket           | Estimate         | Source                |
| -------------------------------------------------------- | ---------------- | ---------------- | --------------------- |
| Swap glibc for mimalloc or jemalloc (no `prof`)          | glibc free space | up to 70–100 MiB | Gemini, 2026-12-20    |
| Fix the cap lockout; trim after the worker churn         | spread, glibc    | 0–70 MiB         | three-unknowns report |
| Raise the non-spill evac fill cutoff above 50%           | Vex mapped/live  | 30–60 MiB        | Gemini, 2026-12-20    |
| Shrink Vex code and shapes                               | native live      | to measure       | sub450 report         |
| Cut copies in the IDB shim; fewer host-forced worker GCs | peak, CPU        | small at idle    | three-unknowns report |

## Roles

| Who                                                    | Job                                                                                                     |
| ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| Owner (Arjun)                                          | Approves each design. Decides when models disagree and data does not settle it.                         |
| Orchestrator (Claude, main session)                    | Keeps this file. Runs every build and every Teams run, strictly serial. Checks all claims against data. |
| Gemini (Chrome, thread "Low-RAM Browser Architecture") | Architect. Proposes 2–3 designs per round. Compares them with Chrome, Firefox and WebKit.               |
| GPT (Codex)                                            | Independent critic. Reviews each design and each patch without Gemini's reasoning.                      |
| Claude subagents                                       | Build, test and profile in worktrees. They run no Teams benchmarks.                                     |

## Round loop

1. The orchestrator uploads this file and the latest results to Gemini.
2. Gemini proposes 2–3 designs for the largest bucket.
3. GPT reviews the designs. It gets the data and the designs only.
4. The orchestrator checks each claim against the data. It marks each one verified or hypothesis.
5. The owner approves one design. A design document goes in `docs/internal/`.
6. Claude subagents build it on a branch off the current best commit.
7. The orchestrator runs at least 3 serial Teams runs on a quiet machine.
8. The result goes in the ledger below. The next round starts.

## Rules

- A change stays only if the median idle end drops by 15 MiB or more in 3 runs and no guard metric gets worse.
- A measurement settles a disagreement. Argument does not.
- Each claim is marked verified or hypothesis.
- One Teams run at a time. Quiet gate: load1 < 3 for 60 s, no `rustc`, no Lighthouse.
- Disk gate: abort a build if `/data` has less than 15 GB free. One shared target directory per worktree.
- No caps that break real pages. No weakened tests.
- No push or merge without the owner's confirmation.

## Ledger

| Round | Date       | Change   | Commit     | Runs | Idle-end median (range) | Peak        | Steps | Kept |
| ----- | ---------- | -------- | ---------- | ---- | ----------------------- | ----------- | ----- | ---- |
| 0     | 2026-12-18 | baseline | `36cab21e` | 7    | 859 (814–968)           | 1,196–1,224 | 21/21 | —    |
