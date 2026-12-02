# Cold parse facts: the mechanism (2026-11-30)

Track: Teams idle PSS toward 600–700 MiB (`design-read-set-memory.md` 3.3, step 3), stages A and B. This PR adds the mechanism. It is off by default. `BARE_COLD_FACTS=1` turns it on. Stage C (a second PR) gives the Teams result.

## Design

- Each unit of `script.rs` (one source text with stubs) keeps the time of its load or of its last lazy compile (`Unit::used`), and the count of its stubs that wait (`Unit::stubs`).
- At the end of each collection (`Realm::collect`, after `source_map::give_back_due`), `LazyCompile::drop_cold` drops the `Facts` of a unit when all of these hold:
  - no lazy compile of the unit ran in the last 60 s (`COLD_AFTER`);
  - the unit has at least one stub that waits;
  - its source text is in the file mapping (`Src::Mapped`, a text of 64 KiB or more).
- The unit keeps the count of entries (`Unit::cold`) and its parse mode (`Unit::parse`: script, module, or eval with strict and `new.target`). The `scoped` and `pre` flags stay on the unit.
- The next lazy compile of the unit runs the same pre-parse again on the mapped text (`Unit::refacts`). The ids are in post-order, so the same text gives the same ids. A count that differs is an error of the compile, not a wrong id. In debug builds the unit also keeps the `(start, end)` of each entry, and a `debug_assert` checks every entry and the asked id after the parse.
- The stubs and `Code::funcs` hold no facts data. A stub has its own name, length and span. `Wait` keeps the facts id, the scope chain and the self-name flag. The chain holds names, not facts.
- The prelude unit (`source: None`) never drops its facts. A text on the heap (under 64 KiB, an eval text, Windows) keeps its facts.
- `BARE_COLD_FACTS_LOG=1` prints each drop pass and each parse again on stderr, with the facts bytes.

## Cost rows

Machine: archMachine, AMD Ryzen 9 5900HX (16 threads), with two Teams runs in parallel (instruction counts only). Base: `fb3c2620` (main). New: `fd8923b2`. `tools/js/instr.sh`, minimum of 3, glibc.

Vex micro rows, row minus its zero row:

| Row                           |     Off |      On |
| ----------------------------- | ------: | ------: |
| interp_load loopfn 3000000    | −0.000% | +0.000% |
| interp_load calls 1000000     | +0.000% | +0.000% |
| interp_load fib 27            | −0.000% | +0.000% |
| interp_load closures 1000000  | +0.000% | +0.000% |
| interp_load objects 1000000   | +0.000% | +0.000% |
| heap_load heap 2000000        | −0.001% | −0.000% |
| gc_load chain 200000 50 (raw) | −0.000% | +0.000% |
| gc_load tree 200000 50 (raw)  | −0.000% | +0.000% |

`gc_load` panics at N = 0 on both trees, so its rows are raw counts.

Parser and loader rows, `tools/js/cost_matrix.sh -g 'js2_parse_load|js2_lex_load|js2_gen_load|loader_load'`:

| Row                       |     Off |      On |
| ------------------------- | ------: | ------: |
| js2_gen_load next 100000  | +0.000% | +0.001% |
| js2_lex_load small 1 1    | −0.000% | +0.000% |
| js2_parse_load full stmts | +0.003% | +0.012% |
| loader_load blocking 1    | +0.116% | +0.128% |
| loader_load blocking 10   | +0.074% | +0.093% |
| loader_load dynamic 1     | +0.038% | +0.115% |
| loader_load dynamic 10    | +0.030% | +0.181% |
| loader_load mixed 1       | +0.100% | +0.128% |
| loader_load mixed 10      | +0.087% | +0.118% |
| loader_load modules 1     | −0.004% | +0.008% |
| loader_load modules 10    | +0.094% | +0.060% |

No row is over +0.5%. The loader rows grow by 0.03–0.18%: one clock read for each unit and each lazy compile, and the stub count. With the feature on, each collection also scans the units.

## Tests

- `crates/vex/src/script_cold_facts_tests.rs`:
  - a 64 KiB script with nested functions, arrows, classes with `super`, a direct `eval`, default parameters, a generator, an async function and a prelude function: the facts drop before each of 6 steps, and the results, `toString` and the stack lines equal those of a run with no drop;
  - a unit with no stub left and a small text on the heap keep their facts;
  - a unit with a recent compile keeps its facts;
  - a syntax error in an inner function fails the load.
- `t`: 235 tests pass (vex 41 + 5 + 189).

## Not tested

- Modules: the drop and the parse again of a module text run no test.
- Windows: `cargo check --target x86_64-pc-windows-msvc -p bare-vex` fails in the build script of `stacker` (no MSVC C compiler here). On Windows no text is mapped, so no unit drops its facts.
- A parse again deep in the JS stack: the parser clamps its depth to the stack that is left. A text that nests deeply could fail there and not at load (hypothesis, not seen).
- test262: not run. With the feature off, the engine only adds the clock read and the stub count.

## Revert (2026-11-30)

The owner session reverted the mechanism. Teams idle PSS was 19 MiB higher with it on, and 31-56% of the cold units came back during the chat switches. A unit is too coarse. This file keeps the result.
