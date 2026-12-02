# Script source text in a file mapping (2026-11-30)

Track: Teams idle PSS toward 450 MiB (`design-read-set-memory.md`, PR #1186), tier 2, "source text".

## Cause

A unit keeps its script text for its whole life: `Unit::source` (`script.rs`) and `PortableUnit::source` (`code_cache.rs`) held an `Rc<str>` on the heap. The engine reads the text seldom after the load: a lazy compile, `Function.prototype.toString` and a stack line read slices of it. The heap copy counts as anonymous memory for the life of the realm. On Teams the engine holds about 88 MiB of unique script text (probe of 2026-11-30, main `c88f45f0`).

## Change

- `bare_os::spill` (new, `crates/os/src/spill.rs`): one spill file per process. It is made in the cache root (`bare_os::cache_dir`), else in the temp dir, with mode 0600, and is unlinked at once. No text outlives the process. `spill(text)` writes the text at a 64 KiB aligned offset (`pwrite`) and maps it read-only (`mmap` `PROT_READ`, `MAP_SHARED`). `Mapped::give_back` calls `madvise(MADV_DONTNEED)`: the pages are clean file pages, so they leave the process and the next read takes them from the page cache (a minor fault). A drop unmaps the text and, on Linux, punches a hole in the file (`fallocate`), so the disk blocks go back too. Windows, Miri and other systems have no spill: `spill` fails and the text stays on the heap.
- `source_map::Src` (new, `crates/vex/src/source_map.rs`): `Heap(Rc<str>)` or `Mapped(Rc<Mapped>)`. It derefs to `&str`, and a clone shares the text, so the code cache still shares one text between realms. `Src::new` maps a text of at least 64 KiB (`MIN_MAPPED`). A smaller text, or a failed spill, stays on the heap.
- Give-back: the copy is made after the compile, so the compile reads the caller's text and the mapped pages are never touched at load. A code cache hit compares the texts and then gives the pages back. At the end of each collection (`Realm::collect`), `give_back_due` gives back every mapped text of the thread, at most once in 2 s per thread.
- `Unit::source`, `PortableUnit::source`, `get_or_compile` and `bind_unit` take `Src` in place of `Rc<str>`. Nothing else changes in `script.rs`.
- Windows: the text stays `Heap`. `VirtualAlloc` has no file mapping here, and the gain was not measured there.

The vex crate denies `unsafe` outside a fixed list of modules, so the mapping lives in `bare-os` (the OS layer, the same place as `pages.rs`).

## Tests

- New file `crates/vex/src/script_source_map_tests.rs` (3 tests and 1 measurement, which is ignored by default): a large text maps and a small text stays on the heap; the mapped bytes read right after a give-back and after a drop of a clone; a 3,000-function script through `Realm::run_text`: after `give_back_all`, `f0`, `f1500` and `f2999` compile lazily and return the right values, `f1234.toString()` gives the exact text, and the stack of `thrower()` gives `<anonymous>:3001:29`. Before the change the file did not compile (`unresolved import crate::source_map`).
- New unit test in `crates/os/src/spill.rs`: two texts (one with UTF-8 multibyte characters) read right after a give-back and after a drop of the other.
- `t`: `script::source_map_tests::` 3 passed, `spill::` 1 passed, `code_cache::` 8 passed, `interp_rt::` 5 passed. Also run: `error_stack`, `fn_source`, `api_script` filters, 30 passed.
- `cargo check -p bare-vex -p bare`: exit 0. `cargo check -p bare-os` for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`: exit 0. `bare-vex` for those targets was not checked: the build scripts of `stacker` and `psm` need a C cross compiler that this machine does not have.

## Measurements

archMachine (AMD Ryzen 9 5900HX, 16 threads). Base main `c88f45f0` (worktree with the same test file), new = this branch. Sibling agents ran builds and Teams journeys at the same time, so wall time is not used.

### One page: Pss_Anon of a 2 MiB script

`measure_pss_anon_of_a_2_mib_script` (release): a 52,000-function script (2,060 KiB) runs through `Realm::run_text`, then a call of 2 functions, `String(f7)`, a stack, and a collection. Pss_Anon growth in KiB, 3 runs per tree, spread 0 to 4 KiB.

| Allocator setting                                          | Base after load | New after load | Base after call and GC | New after call and GC |
| ---------------------------------------------------------- | --------------: | -------------: | ---------------------: | --------------------: |
| glibc default                                              |          28,336 |         28,340 |                 28,308 |                28,312 |
| glibc, `GLIBC_TUNABLES=glibc.malloc.mmap_threshold=131072` |          22,920 |         20,860 |                 24,116 |                22,056 |

With a fixed mmap threshold, the new tree holds 2,060 KiB less: the size of the text. With the default dynamic threshold, there is no difference in this test. Hypothesis: the test builds the 2 MiB string first. Its freed growth buffers raise the dynamic threshold, so the base copy of the text reuses heap memory that already counted in "before".

### Teams

`/data/bare-tmp/gc-agent/measure-teams.sh` with a release `bare-drive`. Base: `/data/bare-tmp/teams-2026-11-30/base5m/b1` (main `c88f45f0`, 1 run).

| Run     | Idle-end PSS (MiB) | Peak PSS (MiB) |    Steps |
| ------- | -----------------: | -------------: | -------: |
| Base b1 |              1,134 |          1,230 |    21/21 |
| New m1  |                  – |            760 |     5/21 |
| New m2  |              1,077 |          1,132 |    21/21 |
| New m3  |              1,073 |          1,102 | 21/21 |

m1 stopped at L6: a Teams dialog "Something went wrong" covered the chat list. The console has no SyntaxError and no engine error. The new errors were Teams errors in its worker (`Invalid id undefined at getConversation`). During m1 a release build ran, and two sibling agents ran Teams journeys on the same account. Steps L3 to L5 took 55 s (base 35 s). m2 and m3 ran with the same account in use by siblings and passed. Mean of m2 and m3 against b1: idle -59 MiB (-5.2%), peak -114 MiB. The base has 1 run, so its spread is not known.

During m3, `/proc/<pid>/smaps` showed the spill at work: at load, 31 mapped texts, 40,284 KiB mapped, 10,924 KiB resident. At the start of the idle step (L9): 111 texts, 74,248 KiB mapped, 31,084 KiB resident. About 4 min into the idle step: 129 texts, 80,076 KiB mapped, 256 KiB resident. The give-back at the end of the collections took about 30 MiB out of the process.

### Cost rows

`tools/js/instr.sh` (`instructions:u`, minimum of 3 runs), both allocators. `code_cache_load` loads one text in N fresh realms (`cold`: the cache is cleared before each). `big2m.js` is the 2 MiB script above (mapped path), `eval_webpack.js` is `crates/vex/examples/data/eval_webpack.js` (6 KiB, heap path).

| Row                                        |   glibc | jemalloc |
| ------------------------------------------ | ------: | -------: |
| `interp_load loopfn 1000000`               | +0.001% |  +0.001% |
| `interp_load calls 1000000`                | +0.000% |  +0.000% |
| `interp_load fib 30`                       | +0.000% |  +0.000% |
| `interp_load closures 200000`              | +0.001% |  +0.001% |
| `interp_load objects 200000`               | +0.002% |  +0.002% |
| `code_cache_load big2m.js 5 cold`          | -0.020% |  -0.194% |
| `code_cache_load big2m.js 20`              | -0.026% |  -0.046% |
| `code_cache_load eval_webpack.js 200 cold` | +0.008% |  +0.010% |
| `code_cache_load eval_webpack.js 2000`     | -0.016% |  +0.022% |
| `js2_parse_load full stmts 1`              | -0.000% |  -0.001% |

All rows are within +0.5%. The `cost_rows.txt` rows `loader_load` and `preload_load script` were not run (the `bare` examples were not built for both trees).

`instructions:u` does not count the kernel. `perf_event_paranoid` is 2 here, so kernel instructions could not be counted. User-mode page faults (`perf stat -e page-faults:u`, 3 runs, spread 5 or less): `big2m.js 5 cold` 54,333 to 54,452 (+0.2%); `big2m.js 20` 51,507 to 53,003 (+2.9%). Each cache hit compares the texts, which maps the given-back pages again (minor faults from the page cache). `sys` time was 0.055 to 0.083 s on both trees, inside the noise of a loaded machine.

test262: not run. The change does not touch the parser, the compiler or the interpreter.

## Limits and notes

- The text is valid UTF-8 because the spill wrote it from a `&str`. A process of the same user can open the unlinked file through `/proc` and change it. Such a process can also change this process's memory.
- A write-back error on the spill file (for example a full disk) can make a later read give zeros in place of the text. Hypothesis: on Linux, a page that failed write-back stays in the page cache until it is evicted.
- When the cache root is unset or cannot be made, the spill file goes to the temp dir. On a tmpfs temp dir the pages are shared memory: they leave the process PSS but still use RAM.
- `PortableUnit::bytes` still counts the mapped text in the 32 MiB budget of the code cache. Not changed here.
- A cache hit compares the whole text. With a hash of the text in the key, the compare (and its faults) could go. Not changed here.
- Not tested: the Windows VM, macOS, a full-disk spill, test262.
