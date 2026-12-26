# Style sheet texts are shared, not copied

Branch `fix/sheets-dynamic-cost`. It fixes the row `sheets_load dynamic 10`, which grew by 0.8% with the shared shadow rules.

A plan of the sheets copied the text of each sheet, in each pass. The change to `Rc<str>` made that copy more expensive. `SheetPart::text` and the parts of a plan are now `Rc<String>`: an external sheet is shared, and the text of a `<style>` moves into the plan.

Instructions, callgrind, profiling build, one run each (callgrind is deterministic). "Before" is main without the shared shadow rules (`b3c123f0^`).

| Row | before | main | new | new against main |
| --- | --- | --- | --- | --- |
| `dynamic 10` | 40,292,954 | 41,036,074 | 39,893,940 | -2.78% |
| `linked 10` | 29,548,582 | 29,593,534 | 29,493,637 | -0.34% |
| `imports 10` | 18,434,081 | 18,409,161 | 18,445,150 | +0.20% |

Not measured: jemalloc, peak memory.
