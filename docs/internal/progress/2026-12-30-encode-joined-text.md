# `TextEncoder.encode` joins its text first

#1659 made the encoder read a joined string piece by piece. A stream that encodes many joined strings then ran more instructions: the row
`streams_load flow 10` rose by 2.8% in the full matrix on 3ad9ea7cf. `encode` now makes the text flat once, and later reads of the same string find it flat. The row is now below its value before #1659.

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 3ad9ea7cf, new 9275c3d18, glibc.

| Row | Base | New | Change |
| --- | --- | --- | --- |
| streams_load churn 1 | 28,543,437 | 28,550,353 | +0.024% |
| streams_load churn 10 | 177,219,581 | 177,235,298 | +0.009% |
| streams_load flow 1 | 153,415,688 | 133,011,741 | -13.300% |
| streams_load flow 10 | 1,420,567,835 | 1,214,443,048 | -14.510% |
| streams_load many 1 | 38,073,138 | 38,103,056 | +0.079% |
| streams_load many 10 | 275,893,464 | 276,188,343 | +0.107% |
| streams_load pending 1 | 53,852,003 | 53,849,323 | -0.005% |
| streams_load pending 10 | 435,414,765 | 435,409,907 | -0.001% |

No row is over the rule. The 1,246 tests of `bare-vex` pass.
