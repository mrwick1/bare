# Functions of other scripts see a top-level `let` while its script runs

A page has two scripts. The first one has `function show() { return state }`. The second one has `let state = 1; show()`. The call threw
`ReferenceError`, because Vex kept `state` in a register and gave it to the realm only at the end of the script. A write from the function of the
first script was lost in the same way.

The top-level `let`, `const` and `class` names of a script are now in context slots from the start. The realm knows them before the first statement
runs. The code that handed the registers over at the end, also after a throw, is gone. `eval` keeps its own names.

## Cost

A loop at the top level of a script now reads and writes context slots. M instructions, 1,000,000 iterations, one run each. Machine: archMachine
(Ryzen 9 5900HX), shared with other builds.

| Script | Before | After |
| --- | --- | --- |
| `let s = 0; for (let i ...) s += i` | 159 | 235 |
| `let s = 0, i = 0; while (i < 1e6) { s = s + i; i++ }` | 179 | 465 |
| reads of a top-level `const` in a loop | 385 | 557 |
| 600 names, no loop | 15 | 9 |

The same loop inside a function does not change. V8 keeps these names in a script context too.

The 38 cost rows of `platform_load`, `browser_load`, `console_load` and `streams_load` (base 41aeb1cea): mean -0.001%, none over the rule.

## Checks

`top_lex_tests.rs`: 4 tests (visible names, the dead zone, a throw, a name that exists already). The 1,250 tests of `bare-vex` pass.
