# `getComputedStyle` sizes use the shared layout

## Problem

`getComputedStyle(el).width` (and `height`, `margin-*`, `padding-*`, `top`, `right`, `bottom`, `left` when they need layout) ran a whole page layout at each read, also when nothing had changed. One read cost about 28 M instructions at 3,000 rows, and the cost grew with the page. `offsetWidth` reads the shared layout and costs almost nothing. A measure loop over k elements cost k layouts.

## Cause

`Dom::used_for` (`crates/bare/src/browser_used.rs`) called `layout_areas` directly. `Dom::layout_shared` (`browser_scroll.rs`) calls the same `layout_areas`, but it keeps the last layout while its key is the same (styles by address, style, text and node revisions, node count, window size).

## Design

- `Used` is now `Rc<Lay>`, the value of `layout_shared`. `Lay` has the same `layout` and `areas` fields as the old `Used`, so the readers (`Ctx::new`, `browser_resize.rs`) did not change.
- `used_for` calls `layout_shared` when no grid track is wanted (`tracks` false). The layout is the same one: both paths call `layout_areas(it, styles, None)` with no probe and no `uncull`. So the culling, the scroll-bar loop and the viewport width are the same as before.
- `s.styles` is the `Rc` that `cascade_for(None)` returns, the same call that `offsetWidth` makes through `cascade_now`. So the key matches across both reads. `s.partial` cannot be true here: the caller takes a full snapshot again when `layout_wanted` is `Some` (`browser_computed.rs`), and `used_for` asserts it.
- A read of `grid-template-columns` or `-rows` of a grid container keeps the direct path with the probe. The probe changes what the layout holds, so `layout_shared` never keeps it. That layout is not kept: it is the cost of the old code, for this read only.
- The edit does not touch `layout_shared`, its key or `browser_geometry.rs`. It works with the key of `perf/layout-damage` too, because it only calls `layout_shared`.
- Rejected: keep the last probe layout with its element. A grid track read is rare, and the extra state needs its own key rules.

## Results

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release build with symbols, `bare --run` on a loopback server. Base commit 2b0c4784 against this branch. Instructions (`perf stat -e instructions:u`), 3 runs each, median; the spread is under 0.1% in every row. Page `d.html` is the one of the parent (n rows, r reads of one element). Page `cards.html`: n rows, then computed `width` and `paddingLeft` of c cards (a masonry or slider loop).

| page | before | after | change |
|---|---|---|---|
| op=none n=3000 r=20 | 99.9 M | 99.9 M | same |
| op=ow n=3000 r=40 (offsetWidth) | 101.8 M | 101.8 M | same |
| op=cs n=3000 r=20 | 666.6 M | 102.1 M | 6.5x |
| op=cs n=3000 r=40 | 1,233.3 M | 104.4 M | 11.8x |
| op=cs n=6000 r=20 | 1,325.2 M | 196.7 M | 6.7x |
| op=cs n=10 r=20 (small page) | 9.2 M | 6.9 M | 1.3x |
| op=none n=10 r=20 | 6.4 M | 6.4 M | same |
| cards n=3000 c=300 (realistic loop) | 8,601.0 M | 198.8 M | 43x |
| cards n=300 c=300 | 882.4 M | 36.6 M | 24x |

- One read now costs about 0.1 M at 3,000 rows (before: 28 M): the first read pays one layout, the next ones hit.
- The `op=cs` rows above the `op=none` row only add the first layout and the 20 or 40 reads. The remaining cost of `cards` is the layout of the page plus 300 `getComputedStyle` objects.
- Peak RSS (`/usr/bin/time -v`, 3 runs): 18 MB before and after at n=3000 (19 MB at n=6000, 20 MB for `cards` before, 19 MB after). The shared layout stays in memory, and it is the one that `offsetWidth` keeps already; no change shows in the peak.
- Old device (`CPUQuota=25%`, wall, one run, upper bound): `cards` n=3000 c=300: 4.71 s before, 0.30 s after. `op=cs` n=3000 r=40: 1.10 s before, 0.14 s after.
- Wall time of the small rows (n=10) is not reliable: other builds ran at the same time. Use the instruction counts.
- Huge input: the n=6000 row. The cost per read is now independent of n.
- Network, storage: not on this path.

## Tests

New file `crates/bare/src/browser_used_shared_tests.rs` (12 tests).
- A hot read gives what a cold read gives (the shared layout is dropped first, so a layout runs). The cold read is what the old code did. Kinds of box: block, inline, inline-block, flex items, grid and grid items, table cell, relative, absolute, fixed, percent and calc, auto margins, `display: none`, transformed, scroll box, closed and open `details`, below the window. Also: after each of 10 kinds of change, after window resizes, after hover and after an image arrives, and 5 seeds of 40 random changes (class, inline style, text, inserted and removed nodes, window size, display, position, overflow, mixed `offsetWidth` reads).
- Known values, a detached and a removed element, a frame document, a grid-track read followed by other reads.
- Counts: 100 reads with no change add no layout after the first read. Reads mixed with `offsetWidth` the same. A read after a change runs one layout and gives the new value.
- On the old code, 8 of the 12 tests passed (all value tests). The 3 count tests failed (161, 202 and 3 layouts against 1), as expected. The frame test was changed after that run to the old result (`,,,0`, a frame reads as empty); it passes on the new code.
- Other tests that cover the changed file (`browser_computed_tests`, `browser_geometry_tests`, `browser_resize_tests`, `browser_resize_device_box_tests`): all pass on the new code: 49, 32, 2 and 7 tests (`t` on the changed file).

## Not tested

- Web font arrival on the base commit, which does not lay out with web fonts. Main does since #1484, and the key of `layout_shared` there has the font state. `browser_used_font_tests.rs` checks it after the merge with main.
- A page that changes its layout with no change of revision (not found in the code). Every case above passes, but the key is the one of `offsetWidth`: a missed input would now show in computed reads too.
- Frame documents: they read as empty before and after.
- Miri: no unsafe code changed.
- Not run: the full test suite, the cost matrix.

## After the merge with main

`browser_resize_device_box_tests::device_pixel_content_box_snaps_fractional_edges` fails on this branch and on plain main in the same way: main puts lengths on the 1/64 px grid now (100.4 is 100.390625), and the test expects 100.4. This change does not touch that path.
