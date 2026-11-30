# Run the same script text again with no new code (2026-11-30)

## Cause

Each run of a classic script (`Realm::a_run_script`) and each indirect eval compiled the text again. The compile appended the codes to the realm's program (`Codes`), a unit to `Lazy::units` and `Lazy::spans`, and the info to `Realm::fn_info`. Nothing removed them. A cache hit in `code_cache::get_or_compile` did not help: `bind_unit` still appended a new copy. A text under `MIN_SOURCE` skipped that cache.

Teams (2026-11-30, jemalloc heap profile): a journey check ran the same 80-byte expression 127,834 times in 10 min. Live malloc grew by 210 MiB in `script::Loader::add` and by about 25 MiB in `bind_unit`.

## Change

- `Realm::reuse` (`interp_rt.rs`): at most 64 entries, oldest first. Each entry is the hash of the text, the mode and the name, the mode, and the code index of the top level.
- `Realm::script_code_reused` (`api_script.rs`): `a_run_script` and indirect eval call it. A hit runs the same code index again and adds nothing. The hit is checked against the text of the unit (`source_of`) and its name (`name_of`), so the map keeps no copy of the text.
- An entry is added only when the text compiled to exactly one code (no inner function, so no stub) and the code has no `Op::GetTemplate`. A tagged template keeps its object per code index (`Feedback::tmpl`). The spec needs a new template object for each evaluation of the text.
- Codes are never removed. Error stacks and function objects keep code indexes.
- Direct eval (with a caller chain), `new Function`, event handler code and `Realm::run_text` do not use the map.

## Tests

New file `api_script_reuse_tests.rs` (7 tests):

1. The same script text 1,000 times: the program length stays at its length after run 1, and `n == 1000`.
2. The same for indirect eval.
3. A text with an inner function still makes a new function each run.
4. A text that throws gives the same stack (`at https://a.test/t.js:2:9`) on run 2.
5. Two texts compile apart. The same text with two names keeps each name in its stack frames.
6. ``seen.push(t`a`)`` twice: `seen[0] !== seen[1]`.
7. A top-level code run twice acts as two fresh compiles of the text (18 texts, script and indirect eval mode): `var`, `let` and `const` (the second run throws the same SyntaxError), `this`, strict mode, the completion value, regexp, object and array literals, implicit globals, class and function declarations.

Before the fix, tests 1 and 2 fail (the program grows from 4 to 5 codes on run 2). Tests 3 to 7 pass before and after. With the `GetTemplate` check removed, test 6 fails.

`t`: `api::api_script::` 14 passed, `interp_rt::` 5 passed. Also run: `api::tests::` 14, `api_host::tests::` 21, `api_host::lazy_name_tests::` 2, `code_cache::tests::` 5, `api::error_stack_tests::` 1, all passed.

## Cost rows

`interp_load`, `perf stat -e instructions:u` through `tools/js/instr.sh` (minimum of 3 runs). archMachine (AMD Ryzen 9 5900HX, 16 threads). Base `ad77b27a` (origin/main), new = this branch.

| Row               |     glibc |  jemalloc |
| ----------------- | --------: | --------: |
| `loopfn 1000000`  | +0.0009 % | +0.0011 % |
| `calls 1000000`   | +0.0005 % | +0.0004 % |
| `fib 30`          | +0.0002 % | +0.0003 % |
| `closures 200000` | +0.0007 % | +0.0008 % |
| `objects 200000`  | +0.0020 % | +0.0018 % |

All rows are within +0.5 %. The rows run hand-written bytecode and do not use the script path.

## Not tested

- The Teams journey after the fix (live malloc over 10 min).
- test262 counts.
- The Windows VM.
- A page that runs more than 64 distinct single-code texts in turn: the oldest entries drop, and those texts compile again as before.
