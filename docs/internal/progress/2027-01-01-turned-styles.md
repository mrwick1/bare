# The sides of vertical text are looked up once for a layout

A page with one element of vertical text makes a turned copy of every style in each layout. For each style it searched three tables for each of
about 50 properties. The answer depends only on the direction, so it is found once now.

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Instructions of user code, 3 runs, spread 0.1%.

| Case | Before | After | Change |
|---|---|---|---|
| 400 styles, one vertical box, 100 layouts, `bare-drive` | 291.3 M | 176.6 M | -39.4% |

posthog.com spent 6.0% of its load in this function before. The copy of the styles itself stays.
No cost row has vertical text. Pages without vertical text do not run this code.
