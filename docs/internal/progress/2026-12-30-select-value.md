# The value of a select looks up the name once

Base `a2baa909c`, change `6699e08f3`. Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Counts are `instructions:u`, minimum of the runs of `cost_matrix.sh`, glibc.

## Problem

The full matrix showed `select_load value 1000` at +6.5% after #1642. That PR made the setter compare the value of each option in place. The compare looked up the atom of the name `value` again for each option.

## Change

The setter looks up the atom one time, before the loop. `sel_sync` does the same with the name `selected`.

## Numbers

| Row | Before | After | Change |
| --- | ---: | ---: | ---: |
| `select_load value 1000` | 86,528,439 | 78,535,383 | -9.2% |
| `select_load value 10` | 18,339,842 | 18,258,671 | -0.4% |
| `select_load react 1000` | 965,651,332 | 961,468,810 | -0.4% |
| `select_load churn 1000` | 200,545,565 | 200,180,115 | -0.2% |

20 rows of `select_load`, `form_load` and `platform_load` ran. No row is over the rule.

## Not measured

No real site was measured for this change. The jemalloc side was not run.
