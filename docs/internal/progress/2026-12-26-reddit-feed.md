# The Reddit feed loads more posts

Branch `fix/perf-timing-marks`. Page: `https://www.reddit.com/r/mcp/`, memory profile, no login, scroll of 3,000 px.

| | Posts after the scroll |
| --- | --- |
| main (`feat/shadow-events` merged) | 3, for 60 s |
| `measure` fix only | 3, for 20 s |
| both fixes | 28 |

One run each.

Cause: a layout read (`scrollHeight`) stopped the page with `Limit("computed-work")`. The bound multiplied all elements by the rules of all shadow trees. An element meets only the rules of the document and of its own tree. `styled_work` now sums these for each element. The limit is still 2^30.

Also: `performance.measure(name, 'fetchStart')` threw. It is a valid name.

Not measured: cost rows. The new count runs only for a page with over 2^20 nodes x rules, and it walks the tree once for each change, as before.
