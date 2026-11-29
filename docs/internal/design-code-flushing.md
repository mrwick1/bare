# Design: flush the compiled code of cold functions (2026-11-29)

Status: measured, not built. The owner reviews this document before any code is built. This document changes no product code.

Owner request (2026-11-29): take the useful ideas of Ladybird's LibJS. Measure first, then write a design for each idea that passes the bar (5 MiB or 2% CPU). Measurements: `progress/2026-11-29-ladybird-ideas-measure.md`.

## 1. Summary

- **Most compiled code is cold at the end of a page.** On 46 public journeys with a 20 s idle tail, the realms hold 126.8 MiB of compiled code at drop (sum of the medians of 3 runs). Of that, 110.9 MiB was not entered for 15 s or more, and 87.8 MiB was not entered for 5 collections or more.
- **The gain is in long-lived pages.** Two journeys hold most of it: substack (54.9 of 66.0 MiB cold) and craigslist (24.3 of 25.6 MiB). A page that closes soon gains nothing, because the realm drops anyway.
- `design-code-memory.md` measured 3.9 MiB of code that compiled and never ran. That number is correct, but it is a different set. This document is about code that ran and then went cold.
- **Recommendation: F1.** Give each compiled code an age. A call sets the age to 0. Each collection adds 1. A code that reaches the age limit, and that no frame and no suspended generator uses, goes back to its stub. Its next call compiles it again through the lazy path. Leaf functions come first.
- Expected gain: 60 to 90 MiB summed over the public journeys at page end (hypothesis). The Teams gain is not measured (section 8).

## 2. How this was measured

- Machine: archMachine, shared with other agents (load average 2 to 5). Memory counts only; no wall time.
- Build: main `8c09b352` plus a probe (never shipped, `probe.rs` in a scratch worktree). The probe records the time and the collection count at each frame entry of each code (`reload!` in `interp.rs`). At realm drop it adds the bytes of each compiled code: the `Code` record plus the capacity of its tables. It groups the bytes by the time and by the collections since the last entry.
- Inputs: the 48 public journeys of `tools/drive/public`, live sites, each followed by a 20 s idle step (a timer keeps the page alive). curl-se and duckduckgo failed on all runs and are not counted.
- Runs: 3 for each journey. The table gives the sum over the journeys of the median of each journey.

| Bucket (bytes of compiled code at realm drop) | MiB   |
| --------------------------------------------- | ----- |
| Total                                         | 126.8 |
| Never entered after compile                   | 0.6   |
| Last entry less than 1 s before the drop      | 2.8   |
| 1 to 5 s                                      | 0.3   |
| 5 to 15 s                                     | 11.9  |
| 15 s or more                                  | 110.9 |
| 0 collections since the last entry            | 12.3  |
| 1 collection                                  | 7.9   |
| 2 to 4 collections                            | 15.4  |
| 5 collections or more                         | 87.8  |

A second set of 3 runs (the fragmentation probe, a few hours later on the live sites) gave 142.0 MiB total, 133.1 MiB at 15 s or more, and 80.1 MiB at 5 collections or more. The sites change between runs, so the two sets differ by up to 20%.

Limits of the method: the drop happens at page end, so "cold" means cold until page end. A flushed function that runs again must compile again. The recompile rate is not measured; section 6 gives the guard.

## 3. The current design

- `Codes` (`codes.rs`) is the code table of a realm. An entry points to a `Code`. A stub (`Op::Lazy`) shares a canonical record. A compiled code has its own record (384 B before C3a) and its tables (`words`, `atoms`, `roots`, `lines` and others).
- `Lazy` (`script.rs`) keeps one `Unit` for each source text (the text and its parse facts) and one 24 B `Wait` for each stub. At the first call, `Lazy::compile` parses the one function again, compiles it, appends the codes of its inner functions at the end of the table, and calls `Codes::set` on the stub. `Codes::set` retires the old record; `free_retired` drops it later.
- After the compile, the `Wait` stays with `done = true`, and its scope chain (`chain`) is taken. Nothing can compile the function again.
- The feedback of a code (`Feedback` in `interp_rt.rs`) lives in `fbs[ci]` of each machine of the realm pool.
- Memory: a compiled code lives until the realm drops. Time: O(1) after the first call.

## 4. How other engines do it

| Engine         | What triggers a flush                                                                                                                                                                                                                                                                                                                                                                  | Source                                                              |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------- |
| Ladybird LibJS | Each executable counts the collections since a frame last entered it. The interpreter's `Enter`, a generator resume and the JIT prologue set the count to 0. The sweep callback adds 1, and sets 0 for executables that frames still run. Two layers: JIT code goes after a first idle time, the whole executable after a second one. The function goes back to the lazy compile path. | `Libraries/LibJS/Rust/src/bytecode/flushing.rs` at `0656dae1`, read |
| V8             | The bytecode of a `SharedFunctionInfo` has an age. Each major collection makes it older; an execution resets it. Old bytecode is flushed, and the function compiles lazily again.                                                                                                                                                                                                      | From memory: to verify against `src/heap` before the build          |
| QuickJS        | No flushing. Bytecode lives as long as the function object.                                                                                                                                                                                                                                                                                                                            | From memory                                                         |

Common points: every design ages code by collections, resets the age at entry, never flushes code that a frame runs, and reuses the lazy compile path.

## 5. Options

### F1: an age per code, reset at entry, raised at each collection (recommended)

- **Data structures.** `Code` gets an `age: Cell<u8>` (it fits in the padding of the record; to verify). `Wait` keeps its `chain` after the compile (an `Rc` clone instead of `take`). A flushed parent keeps its `funcs` table, so a recompile reuses the slots of its inner functions.
- **Algorithm.** `enter!` and `Vm::call` store 0 in `age`: one byte store for each call. At the end of each collection, the realm walks its compiled codes and adds 1. A code with `age >= N` that passes the guards goes back to its stub: `Codes::set(ci, stub)`, `Wait.done = false`, `fbs[ci] = None` in each machine. The next call takes the lazy path.
- **Guards.** No flush for a code on any frame of the frame stack (the collection walks the frames already). No flush for a generator or async code (`gen_kind != 0`) in this step: a suspended generator keeps a `pc` into its code. No flush during a nested call (`nest != 0`). In the first step, only leaf functions (`funcs` empty) are flushed; parents follow when the slot reuse is built.
- **Complexity.** O(compiled codes) for each collection, which already costs O(live heap). With a list of the compiled codes only, the walk skips the stubs (67% of codes on Teams).
- **Memory.** 1 B for each code. Each kept chain is one `Rc` (8 B), and chains are shared.
- **Expected gain.** With `N = 5`: up to 87.8 MiB summed at page end. Leaf functions are a part of it (not measured). Hypothesis: 60 to 90 MiB once parents are included.
- **Cost.** One byte store for each call (the Vex `interp_load` cost rows decide), and one recompile for each flushed function that runs again.

### F2: an epoch stamp per code, read at collection time

- Like F1, but the entry stores the realm's collection count (`u32`) instead of 0, and the collection compares it with the current count.
- Same gain and the same entry cost (one store). It needs 4 B for each code instead of 1, and it gives the exact idle count for a later time-based rule. F1 is smaller and enough.

### F3: flush by time only, at idle

- **Algorithm.** No per-call store. When the page is idle for T seconds, the host drops all compiled codes that are not on a frame.
- **Gain.** All of the 110.9 MiB, but hot code also goes. Every active page recompiles its hot functions after each idle period. Recompile is 4.2% of CPU for one compile of each function today (`load_compile` 5.2%, `lazy_compile` 4.2%), so repeated drops cost CPU for each idle period.
- Rejected: it makes CPU worse to save memory that F1 saves without that cost.

### F4: no flush; make compiled code smaller

- The code-memory track (C4b, C4c and the source text copy) makes every code smaller. It does not remove cold code. It adds to F1; it does not replace it.

## 6. Recompile guard

A function that is flushed and runs again pays a second compile. To stop a loop of flush and compile, a code that was flushed once gets a higher limit (`2N`), and a code flushed twice is never flushed again (1 bit in `Wait`). The progress file of the build counts recompiles on the public journeys and on one long session.

## 7. Plan

1. Probe: measure the cold bytes of leaf functions only, and the recompile count for `N = 3, 5, 8` (one scratch build).
2. Build F1 for leaf functions behind `BARE_FLUSH=1`. Tests: a function that is flushed runs again and gives the same result; a function on a frame is not flushed; a generator is not flushed; the feedback of a flushed code is gone.
3. Measure: malloc in use at page end and idle PSS on the public journeys, 3 runs; the `interp_load` cost rows; the recompile count.
4. Parents: keep `funcs` and reuse child slots. Measure again.
5. Default on when the gain holds and the cost rows pass.

## 8. Open questions

- Teams and WhatsApp were not measured, because another session works on the Teams login (owner hold, 2026-11-29). They are the main long-lived pages. Measure them before the default switch.
- `N` and the use of time: Ladybird uses collections and time. The idle collection policy of `heap.rs` decides how many collections an idle page gets.
- Is there room for `age` in the `Code` record without growth? To verify with `size_of` after C3a.
