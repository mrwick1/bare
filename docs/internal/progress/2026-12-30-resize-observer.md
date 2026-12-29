# ResizeObserver measures all its targets with one box tree

In each frame, a page with a `ResizeObserver` measures all observed elements. For each element it built the reader of used values (`Ctx`) again. That reader looks up some 30 names of the document when it starts,
so its start cost more than the measure.

Now one frame makes one reader for all targets. The box tree that this step made for itself is gone too: the reader has one.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 2b3f5bdb6 (the commits up to a79861573 change only `crates/drive`). Instructions per frame, over 60 frames in which one element changes.

| Page | before | after |
|---|---|---|
| one observer, 2,000 targets | 10.53 M | 3.78 M |
| 2,000 observers with one target | 10.73 M | 3.97 M |
| 200 targets | 1.20 M | 0.52 M |

Cost rows, base a79861573: the 4 rows of `observer_load` are within 0.03%. No row is over the rule.

## Checks

- The 15 `resize` tests of `bare` pass (1 ignored).
- No new test: the sizes are the same, and the old tests read them.
- Not tested: a real site with many observed elements.
