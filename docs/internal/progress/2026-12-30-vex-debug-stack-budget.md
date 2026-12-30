# Vex: a larger stack budget in debug builds (2026-12-30)

Five tests of `reenter_depth_tests` failed on main `48c56d441`. On Linux, one of them passed in some runs. They nest 2,000 calls from native code. A debug build now needs more than 200 KB for each level, so 2,000 levels passed the debug budget of 384 MiB.

Change: the debug budget is 640 MiB. The release budget stays at 64 MiB.

Tests: all 10 tests of `reenter_depth_tests` pass in a debug build on Linux x86-64 and on the Mac (1 run each).

Not measured: which change made the debug frame larger.
