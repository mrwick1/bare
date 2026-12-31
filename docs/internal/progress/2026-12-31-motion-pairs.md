# A cascade compares the transitions of two styles once

After each cascade, `motion_seen` looks for transitions to start. For each element with a transition it compared the old style with the new one. A style with a `calc()` or a transform that is not a plain move (`translateZ(0)`)
could not use the fast comparison, because the numbers of these values belong to one cascade. Then each element made a text of each of these values, two times. A page with 3,000 such links paid 80 million instructions for each
animation frame, also when nothing on the links changed.

## Design

- Elements share styles. What changed is now found once for each pair of an old and a new style (`pairs`), and not once for each element. An element with a running transition still has its own look, because it also keeps its
  transition alive.
- `differs` compares the values themselves: the length and the percent of a `calc()`, the steps of a transform. It makes a text only for two different track lists.

Another design: keep the numbers of `calc()` and of lists the same between cascades, so that two styles are equal bit for bit. It changes the storage of all styles, and the walk over the elements stays.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each. Before: main 8dc1d3687. Both sides were built on the Mac. A page with 3,000 links with `transition: all`, and 100 animation frames that each change one
other element. M is a million instructions.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| 4 styles, `calc()` and `translateZ(0)` | 8,482 to 8,483 | 234 (36x) |
| Each link has its own style | 9,422 | 3,159 (3.0x) |
| 4 styles, plain values | 232 | 234 (+0.7%) |

stripe.com, vercel.com, github.com and tailwindcss.com are the same within their spread. vercel.com has two versions of its page, one with 6,700 M and one with 9,900 M.

Cost rows of stylesheets, animation, scheduler and `browser_load` (41 rows): mean change +0.080% under glibc. Two rows are over the rule:

| Row | glibc | jemalloc |
| --- | --- | --- |
| `browser_load lookup 1` | +0.660% | +0.608% |
| `browser_load lookup 10` | +0.853% | +0.836% |

Hypothesis: the compiler places other code differently. These rows only look elements up, and their page has no transition. Not checked with `codegen-units=1`.

## Checks

- `browser_motion_walk_tests.rs` makes 600 random changes and compares the events and the values with fixed hashes. It passes with no change.
- `browser_motion_pairs_tests.rs`: four elements share a style and one of them moves already. Each starts and ends its own transitions.
- All 45 tests with `motion` in their name pass on the newest main.
