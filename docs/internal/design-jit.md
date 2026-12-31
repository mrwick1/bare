# Design: a baseline JIT for Vex, and a review of the engine (2026-12-30)

Status: proposal. No code is built. The owner reviews it first.

Owner request (2026-12-30): start with the JIT design, and look into the other parts of the engine. The trigger is the load of Microsoft Teams on the MacBook. One script task holds the page for 0.5 to 1.0 s.

This document continues `design-engine-rewrite.md` 6.6, 6.10 to 6.12. Section 6.12 allows a JIT only when a profile of a daily journey shows hot code. Section 2 is that profile.

## 1. Summary

- **Teams runs hot code.** About 98% of the bytecode ops of a load run in functions that are already warm. 45 functions of 77,000 run 72% of the ops.
- **The interpreter is near the limit of interpreters.** On six kernels it is 1.2 to 1.7 times slower than the interpreter of JavaScriptCore, which is written in assembly. Better dispatch cannot give more than that.
- **A baseline JIT gives more.** On the same kernels the baseline tier of JavaScriptCore is 3.1 to 9.3 times faster than Vex.
- **Recommendation: a baseline JIT on the frame of the interpreter (option A).** It makes one pass over the bytecode. It has no speculation and no deoptimization. It can leave to the interpreter at any op, so we can build it op by op. arm64 comes first, then x86-64.
- **The JIT alone does not fix the load.** It works on about 40% of the page-thread samples of a load. Parse and compile take 17% to 23%, natives about 10%, and garbage collection 8% to 9%. Section 8 gives a fix for each.
- **Expected result (hypothesis):** the longest freeze falls from about 0.95 s to 0.5 to 0.65 s. A freeze below 50 ms needs an optimizing tier, less work in natives and GC, or all of them.
- **The main cost is security.** Bare is one process. The Mac build has no sandbox. A bug in a JIT can give a page control of that process. The owner must decide this first (section 7, question 1).
- **Order:** three small fixes that also help the interpreter (E1 to E3), then a JIT spike with a kill test (J0). The rest of the JIT follows only if the spike passes.

## 2. Measurements

### 2.1 Setup

- Machine: MacBook Pro, M1 Pro, macOS 27.2.
- Input: Teams at `teams.cloud.microsoft`, signed in, 1280x800, from open to the chat list.
- Op counts: an instrumented release build, 3 runs.
- Time shares: `sample` for 8 s on a build with symbols, 3 runs, about 3,400 to 3,800 samples of the page thread. These runs used the address that starts the app twice. They are from before #1687, which removed a part of the network waits.
- The probes were temporary. They are not in this PR.

### 2.2 Where the time goes

| Part of the page thread       | Whole load | Longest freeze only |
| ----------------------------- | ---------: | ------------------: |
| Interpreter loop              |     28–30% |              45–47% |
| Slow property paths           |       7–8% |             8–14.5% |
| Compares and conversions      |       3–4% |                 ~5% |
| **Work that a JIT can speed** |   **~40%** |            **~62%** |
| Parse and compile             |     17–23% |                 ~3% |
| Waits for the network         |   14–17.5% |                   – |
| Native functions              |       ~10% |              15–19% |
| Garbage collection            |       8–9% |               9–11% |
| Layout, style and DOM         |       4–5% |                   – |

The second column comes from 4 windows of one second inside the freeze. A clean build loads in 6.0 to 6.9 s. Its longest tick is 0.54 to 1.04 s.

### 2.3 How hot the code is

A load runs 455 to 530 M ops. The longest tick runs 110.8 M ops, about 8.6 ns for each op.

"Heat" is the number of calls plus back edges of a function. This table shows what a JIT compiles at each threshold.

| Heat above | Functions | Bytecode words | Share of all ops |
| ---------: | --------: | -------------: | ---------------: |
|         64 |     3,630 |          124 K |            98.6% |
|        256 |     1,919 |           72 K |            97.2% |
|        512 |     1,309 |           49 K |            96.1% |
|      1,024 |       927 |           38 K |            94.6% |
|      4,096 |       429 |           21 K |            89.8% |

All functions that ran hold 2.27 M words. A threshold of 512 compiles about 2% of them.

The hot functions are lodash `merge` and `isEqual`, a GraphQL visitor and lexer, SHA-256, zlib deflate and CRC. The most frequent ops are `Mov` 15%, `GetCtx` 10%, `JmpIfNot` 9%, `CallU` 6%, `GetField` 5% and `Ret` 4.4%.

### 2.4 What a tier is worth

We ran the same kind of functions in Vex and in Apple's `jsc` on the same Mac. Times are steady milliseconds, median of 3. The factor is the gain against Vex. All results were equal.

| Kernel         |   Vex | jsc interpreter |  jsc baseline | jsc optimizing (DFG) | jsc all tiers |
| -------------- | ----: | --------------: | ------------: | -------------------: | ------------: |
| lodash merge   |  22.2 |     13.7 (1.6x) |   4.89 (4.5x) |          2.38 (9.3x) |    1.37 (16x) |
| lodash isEqual |  7.57 |     4.46 (1.7x) |   1.45 (5.2x) |          0.467 (16x) |   0.253 (30x) |
| assoc lookup   |  4.74 |     3.54 (1.3x) |  0.843 (5.6x) |          0.258 (18x) |   0.160 (30x) |
| SHA-256        |  1.13 |    0.854 (1.3x) |  0.362 (3.1x) |          0.040 (28x) |   0.030 (38x) |
| CRC            |  1.84 |     1.31 (1.4x) |  0.197 (9.3x) |          0.048 (38x) |   0.046 (40x) |
| tree visitor   | 0.739 |    0.619 (1.2x) |  0.165 (4.5x) |          0.052 (14x) |   0.034 (22x) |

These factors are an upper guide, not a promise. The baseline tier of `jsc` is mature. It also has faster natives and a generational collector, and those help in the same runs.

### 2.5 Executable memory on macOS

We tested a small C program on the Mac (1 run for each signature).

| Signature                                | `MAP_JIT`                | Write, then `mprotect` to execute |
| ---------------------------------------- | ------------------------ | --------------------------------- |
| Ad hoc (our build today)                 | works, 3 regions of 64 MiB | works                             |
| Hardened runtime, no entitlement         | refused (`EINVAL`)       | the system kills the process      |
| Hardened runtime plus `cs.allow-jit`     | works, 3 regions of 64 MiB | the system kills the process      |

So we use `MAP_JIT`. A signed `Bare.app` with the hardened runtime needs the entitlement `com.apple.security.cs.allow-jit`. One change of write protection, a write and an instruction cache flush of 2 KiB take about 1 µs.

## 3. The engine today

| Part            | Structure                                                                       | Cost of one use                                     |
| --------------- | ------------------------------------------------------------------------------- | --------------------------------------------------- |
| Values          | NaN-boxed, 64 bits                                                              | one or two instructions for a type test             |
| Code            | Register bytecode, 32-bit words, one word for most ops | one decode and one indirect jump for each op        |
| Frame           | 10 record words, then the registers, in one growable `Vec<Value>`               | a call writes the record; no native recursion       |
| Own property    | Site cache: one shape id and one slot place                                     | O(1), inline                                        |
| Prototype read  | Site entry that one global epoch guards                                         | O(1); any change of a watched prototype drops all   |
| Up to 4 shapes  | Pool of the site                                                                | O(4), outside the loop                              |
| More shapes     | No cache                                                                        | a lookup for each object on the prototype chain     |
| Root maps       | A table for each code, with `pc` as the key                                     | read only in a collection                           |
| Collector       | Mark all live cells, lazy sweep, no generations                                 | O(live cells) for each collection                   |
| Compile         | Pre-parse at load, full compile at the first call                               | O(source), on the page thread                       |

Three facts make a JIT simple here:

1. A script call does not use the native stack. The frames are in the Vex stack.
2. `Code` holds no pointer to a realm. Site data is in `Feedback`, one for each realm.
3. The collector finds roots from the bytecode `pc`, not from machine registers.

One fact makes it harder: the Vex stack is a `Vec` that can move when it grows.

### 3.1 Slow paths in one load

| Path                                                 | Calls for each load |
| ---------------------------------------------------- | ------------------: |
| `get_field_slow`, all                                |       14.7–16.3 M   |
| – `length` of an array                               |         5.2–5.9 M   |
| – receiver is not an object (strings and others)     |         2.9–3.1 M   |
| – more than 4 shapes                                 |         2.7–3.0 M   |
| – first use and other                                |         1.7–1.9 M   |
| – prototype entries found outside the loop           |         1.5–1.6 M   |
| Native calls, all                                    |            ~16 M    |
| – `isArray` 2.5 M, `Function.call` 2.2 M, `charCodeAt` 2.0 M, `push` 1.9 M, `hasOwnProperty` 1.6 M, `pop` 0.94 M | ~11 M |
| Collections on the page thread                       |            52–63    |

The collections take 931 to 975 ms in total for the load that starts the app twice.

## 4. How other engines do it

- **V8, Sparkplug.** One pass over the bytecode, no intermediate form, the same frame as the interpreter. Most of its code calls shared built-ins. V8 reports 5% to 15% less main-thread time. Its interpreter already had fast handlers, so it had less to gain. ([source](https://v8.dev/blog/sparkplug))
- **JavaScriptCore.** Baseline code starts at 500 points: a call gives 15 and a loop turn gives 1. WebKit measured about 2 times the speed of its interpreter on average. Our kernels gave 2.4 to 6.6 times. Its inline caches began as patches in machine code. ([source](https://webkit.org/blog/10308/speculation-in-javascriptcore/))
- **SpiderMonkey.** The interpreter and the baseline JIT share the frame and the inline caches. The JIT starts at 100 calls and loop turns. A Google Docs load took 901 ms with the C++ interpreter, 676 ms with the generated interpreter and 633 ms with the JIT also on. ([source](https://hacks.mozilla.org/2019/08/the-baseline-interpreter-a-faster-js-interpreter-in-firefox-70/))
- **Ladybird, LibJS.** It moved from a C++ interpreter to one in generated assembly, with gains of 1.37 to 1.69 times on public benchmarks. This figure is from a secondary source. A JIT exists there again in December 2026. We do not know its design.

The Google Docs row is the best warning for us. Whole-page gains are much smaller than kernel gains.

## 5. Options

| Option                                      | Work and memory                                                                       | Gain on hot code                       | Problems                                                                                     |
| ------------------------------------------- | ------------------------------------------------------------------------------------- | -------------------------------------- | -------------------------------------------------------------------------------------------- |
| **A. Baseline JIT, same frame** (recommended) | O(words), one pass. No graph. About 40 B of code for each word (hypothesis)            | 2 to 4 times at first (hypothesis)     | An emitter for each CPU. Executable memory.                                                  |
| B. Cranelift                                | SSA graph and register allocation, more than O(words)                                 | A little above A without speculation   | Measured: 1.65 M instructions for each inline property op, and +3.0 to 4.9 MB of binary      |
| C. Tail-call interpreter                    | No compile, no executable memory                                                      | At most about 1.2 to 1.7 times         | A toy fell from 219 to 175 instructions for each turn. We found no record of a real spike.      |
| D. Optimizing tier first                    | SSA graph, type feedback, deoptimization                                              | 9 to 38 times on the kernels           | The largest risk and size. It still needs a middle tier for the code that is only warm.      |

**Why A.** B costs too much compile time for functions that run a few thousand times. C is safe, but its ceiling is low. D needs the feedback and the entry points that A creates, so A is also its first step.

**C is the fallback.** If the owner refuses executable memory, C with section 8 is the best remaining plan.

## 6. The design of option A

### 6.1 Compile

- One function is the unit. The compiler walks `Code::words` once and emits a fixed template for each op.
- A table holds the machine offset of each word during the compile. Forward jumps are patched at the end.
- There is no register allocation. Bytecode registers stay in the Vex frame. Two peepholes are allowed: a compare plus a jump, and a `Mov` whose source is in a machine register.
- Compile is lazy and runs on the page thread. Estimate at 300 instructions for each word: 49 K words take 15 M instructions, about 5 ms for a load (hypothesis).

### 6.2 Machine state

| Register (arm64, callee-saved) | Content                                    |
| ------------------------------ | ------------------------------------------ |
| `x19`                          | JIT context: realm, exit state, stack limit |
| `x20`                          | Registers of the current frame             |
| `x21`                          | Site caches of the current `Feedback`      |
| `x22`                          | Current closure context                    |
| `x23`, `x24`                   | Tag constants                              |

Other registers are free inside one op. No value lives in a machine register across a call of a helper. So the collector needs no new root map.

### 6.3 Enter and leave

- One small assembly entry saves the registers and jumps to an address. The interpreter calls it at a function call and at a loop header (`Code::loops`), when the code exists.
- JIT code can leave at any op. It writes the `pc`, returns a status and the interpreter continues in the same frame.
- **This exit is the key of the design.** An op without a template leaves. A throw leaves, and `unwind` handles it as today. An empty fuel budget leaves. Generators and `async` functions stay in the interpreter at first.
- The loop headers bring the function back to machine code. A counter for each function records exits. A function that leaves too often returns to the interpreter for good, so the two tiers cannot bounce.

### 6.4 Calls

- A script call from JIT code writes the same 10-word record and jumps. The native stack does not grow.
- `Ret` must know if the caller is machine code. The word for the next `pc` has 32 free bits, so it can also hold a machine offset. Offset 0 means "return to the interpreter". Step J0 checks this packing against `int_at`.
- A native call goes through one helper with the C calling convention. The helper receives the `pc`, so the collector finds the root map.
- After each helper that can run script, the code loads `x20` again, because the stack can move. A reserved address range for the stack would remove this load. That is a separate change.
- A panic must not cross machine code. Each helper aborts on a panic, or catches it and returns a status. Step J1 chooses one after a check of the current panic behavior.

### 6.5 Inline caches

**The machine code reads the site record of the interpreter. It does not patch itself.**

An own-property read is about 10 instructions: test the tag, load the header, compare the shape with the record, load the place, load the slot.

- The caches are warm when the JIT starts.
- A change of a cache needs no change of write protection and no cache flush.
- Machine code holds no shape id and no cell pointer. All realms of the thread can share it, and the collector ignores it.
- The cost against patched code is one or two extra loads for each site.

Integer math, compares, jumps, `Mov`, `GetCtx`, dense element reads and global reads are also inline. All other ops call the helper that the interpreter uses.

### 6.6 When a function compiles

- Each `Feedback` gets a 32-bit counter. A call and a back edge add 1.
- The first threshold is 512. The table in 2.3 shows that 256 or 1,024 changes little. Step J3 tunes it.
- The counter costs an add at each call and back edge in the interpreter. The cost gate applies to it.

### 6.7 Memory

- One reserved region for the process: 64 MiB of addresses, with pages in use only when code exists. Each thread takes blocks of 64 KiB.
- Estimate for Teams at threshold 512: 49 K words × 40 B = about 2 MB. At 256: about 3 MB (hypothesis).
- Start with a cap of 16 MiB. When it is full, the thread drops all its machine code at a point with no JIT frame. Hot functions compile again.
- A page with no function above the threshold uses no memory for this. The region is reserved at the first compile.

### 6.8 Platforms

| Platform    | Memory                                                                 | Order       |
| ----------- | ---------------------------------------------------------------------- | ----------- |
| macOS arm64 | `MAP_JIT`, write protection for each thread, instruction cache flush   | first       |
| Linux x86-64 | Two mappings or `mprotect`; the page is never writable and executable | second      |
| Linux arm64 | The arm64 emitter with the Linux memory code                           | with second |
| Windows     | `VirtualAlloc`, `VirtualProtect`                                       | last; until then the interpreter runs |

We write a small emitter of our own, with about 40 instruction forms for each CPU. `dynasm-rs` is the alternative. It is complete, but it adds a dependency and a macro at build time. The need here is small.

The emitter needs fixed offsets for `Realm`, `Feedback`, `Cache` and the element records. These come from `offset_of!`, not from numbers in the code.

## 7. Security

- Today a bug in Vex is mostly a wrong result or a panic. The unsafe modules can be checked with Miri. A bug in a template can write any memory of the process.
- The process holds all pages, cookies and logins. The Mac build has no sandbox.
- `decisions.md` lists "no JIT" as a mitigation for Spectre, because all pages share one process. A JIT makes such an attack easier.

Measures in this design:

1. Memory is never writable and executable at once for a thread.
2. There is no speculation on types. Each template tests its input. This removes the class of bugs in which an optimizer drops a needed check.
3. Machine code has no constants that a page chooses, except small immediates. Larger numbers stay in the constant table.
4. `BARE_JIT=off` and a setting turn it off. The interpreter always remains complete.
5. A setting for each site can allow the JIT only where the owner wants it, for example Teams. This is the safest first release.

These measures reduce the risk. They do not replace a sandbox or separate processes.

## 8. The rest of the engine

| Step | Problem (measured)                                                                | Change                                                                                                                                                     | Expected gain (hypothesis)                       | Size  |
| ---- | --------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------ | ----- |
| E1   | `length` of arrays goes to the slow path 5.2 to 5.9 M times. Strings add up to 3 M | A test for array and string in `GetField`, for sites whose name is `length`. A flag of the site selects it.                                                | 2% to 3% of the page thread                       | S     |
| E2   | A site with more than 4 shapes has no cache: 2.7 to 3.0 M reads                    | One table for each realm with the key (shape, name): 1,024 entries of about 24 B. A hit is one hash and one compare. An entry for a prototype uses the epoch, as today. A collection clears it.                      | 1% to 2%                                          | S     |
| E3   | About 11 M calls go to six small natives                                          | A direct path in the call op for `isArray`, `charCodeAt`, `push`, `pop` and `hasOwnProperty`. `Function.call` moves its arguments in place; today it copies them through a vector.   | 3% to 5%                                          | M     |
| E4   | 52 to 63 collections walk all live cells                                          | First: a higher trigger while a page loads. Then: the generations of `design-gc-generations.md`.                                                           | 4% to 6%; the first part uses more memory         | S, L  |
| E5   | Parse and compile hold the page thread for 17% to 23%                             | The worker thread of `design-offthread-compile.md` for the load compile. For a second visit: a disk cache with a proof that one linear pass can check.     | Up to half of it leaves the page thread           | M, L  |
| E6   | Nested calls have their own `Feedback`, so caches warm up again                   | Share one `Feedback` table for each realm. Measure the duplicates first.                                                                                   | Not known                                         | M     |

E1 to E3 come first. They are small, they help all machines today, and the JIT calls the same helpers later. The disk cache stays paused by the owner decision of 2026-11-22. E5 does not change that decision without a new proof format.

## 9. Expected result

This table applies a gain to the JIT share of section 2.2 only. It assumes that all other parts stay the same.

| Gain on the JIT share | Longest freeze (0.95 s now) | Page-thread samples of a load |
| --------------------: | --------------------------: | ----------------------------: |
|                    2x |                      0.66 s |                          −20% |
|                    3x |                      0.56 s |                          −27% |
|                    4x |                      0.51 s |                          −30% |

All rows are hypotheses. With E1 to E5 the freeze could reach about 0.4 s. More speed then needs an optimizing tier. That tier is not part of this proposal.

## 10. Plan

Each step is one or more PRs. A step that fails its kill test stops the plan, and the owner decides again.

| Step | Content                                                                                                         | Check and kill test                                                                                                       |
| ---- | --------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| E1–E3 | The three small fixes of section 8                                                                             | The slow-path counts fall. The cost gate passes.                                                                          |
| J0   | Spike on a branch, arm64 Mac, not merged: the ops of the CRC and assoc lookup kernels                           | **Stop if either kernel gains less than 2x**, or if the compile takes more than 1,000 instructions for each word           |
| J1   | Memory region, emitter, entry, exit at any op, off by default                                                   | All Vex tests pass with threshold 0                                                                                        |
| J2   | Templates for the ops of section 2.3, calls, inline caches                                                      | Six kernels at 2x or more. Teams: **stop if the longest tick falls by less than 25%** (3 runs for each build)               |
| J3   | Threshold, memory cap, exit counter, setting                                                                    | Public journeys: no journey with more CPU above noise. Peak memory +5 MiB or less.                                         |
| J4   | x86-64 emitter for Linux                                                                                        | The same checks on archMachine                                                                                            |
| J5   | On by default, or for chosen sites, as the owner decides                                                        | One week of daily use without a fault that `BARE_JIT=off` removes                                                          |

### Tests

- The existing Vex tests and test262 run in two modes: interpreter only, and JIT at the first call.
- A random program generator runs both modes and compares the results, the exceptions and the fuel.
- A test mode forces an exit at each op in turn. This checks that every exit leaves a correct frame.
- A test mode collects at each helper call. This checks the root maps.
- Miri cannot run machine code. It continues to check the helpers and the interpreter. The emitter has tests that compare its bytes with those of a system assembler.

## 11. Not measured

- Chrome or Safari on the same Teams load. We do not know how long their longest tick is.
- Other daily sites. Teams is the only page in this profile. Small public pages may gain nothing.
- Energy use.
- Linux and x86-64 for these kernels.
- The code size, the compile cost and the 2x to 4x gain. J0 measures them.
- How many caches the nested calls duplicate (E6).
- WebAssembly. It runs in an interpreter (`wasmi`) and this design does not change it.

## 12. Questions for the owner

1. **Do we accept executable memory in a process that holds all pages and logins?** Recommended: yes, but first only for sites that you choose, such as Teams. The Mac sandbox should come before the JIT is on for all sites. If no: build E1 to E5 and option C.
2. **Is arm64 first correct?** Recommended: yes, because the MacBook is the first daily machine. archMachine gets nothing from the JIT until J4.
3. **Do E1 to E3 go first?** Recommended: yes. They are small and useful in both cases.
4. **Is the kill test of J0 correct (2x on both kernels)?** Recommended: yes. Below 2x, the gain on a page does not pay for the risk.
