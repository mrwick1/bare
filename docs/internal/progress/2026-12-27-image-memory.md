# A page of large photos shows all of them, and keeps only the pixels that it draws

## Problem

Base 2b0c4784. A page with 40 JPEG photos of 2000x1500 (1.6 MB each) in boxes of 200 px shows 5 of them. The other 35 are
downloaded and then fail.

## Cause

`images::load` decoded each photo at once and charged 4 bytes per source pixel (12 MB per photo) to a page budget of 64 MiB
(`BUDGET`). The sixth photo went over the budget and failed. The painter then read the full pixels on every frame. A 200 px box
needs 0.12 MB of them.

## Design

- A raster picture keeps its file bytes and its true size. `Pixels::file(decode)` (`crates/html/src/dom.rs`) decodes at the first
  read, like the SVG path. `Deref` is gone: a reader calls `shared()` and gets an `Arc<[u32]>`.
- Full pixels sit in one process list, `KEPT` (64 MiB), least recently read first. `shared()` decodes again after an eviction.
  `offer()` keeps the pixels from load only when there is room. It never evicts.
- The page budget (`BUDGET`, 64 MiB) counts the file bytes, not 4 bytes per pixel. A `Held` guard gives them back when the picture
  drops. The 32 MiB file limit and the 16 M pixel limit stay.
- A decode takes a transient reservation of 4*w*h from `DECODING` (64 MiB, process wide). A decode alone never waits, so no
  picture can starve. Four workers on 12 MB pictures wait for each other.
- A load decodes the picture in full while the `KEPT` list has room (`Pixels::room`), and the painter finds the pixels. So a page with a few photos
  paints as fast as before. When the list is full, the load only proves that the file is good (`verify`, below).
- Load must give the same `load` or `error` event as before. The header check is not enough: a cut PNG, GIF or WebP has a good
  size and a failing decode. `bare_image::verify` does this:
  - A baseline sequential JPEG with a plain marker walk (`tables_end`) is proved by decoding the file cut at the end of the scan
    header (7 ms, not 25 to 34 ms). The cut file has all tables, so a damaged table, a damaged last byte or a marker inside the
    scan still fail the same as the full file. Pixels are dropped.
  - Everything else (PNG, GIF, WebP, progressive JPEG, any odd marker) is decoded once, as before. The pixels go to `offer()`.
- The painter (`crates/paint`) keeps the whole box of an `<img>` that is drawn at less than half of its source (and at most 4 Mi px), and
  the full pixels are released after it. What the copy holds is what main draws (`resize.rs`, after the merge of origin/main):
  - `sharp` (`image-rendering: pixelated`): the nearest pick, premultiplied (`Scaled::nearest`).
  - smooth, `resize::level` over 0: the box that `resize` makes (`Scaled::get`, as main kept it).
  - smooth, level 0 (a reduction of less than half): no copy. Main reads two rows of the source for each row of the box with `Axis::drawn`, whose
    weights depend on the place of the box on the canvas (tiles of 254 pixels, runs of 127, the rounding of `f32`). A copy made at one place
    is not the same pixels at another (after a scroll), so this path reads the source, as main does. The source stays in the list of kept
    pixels (the test `a_box_at_any_place_gives_the_pixels_of_main_also_after_it_moved` moves one box over a canvas wider than a tile).
  - A picture at its own size, a larger box and a picture of shapes (SVG) keep what main kept. An SVG picture is drawn at the box
    (`Pixels::at`) and never makes its full raster for the cache. It is not file-backed, so `KEPT` never holds it, and it takes nothing of
    the page budget.
  Background and mask layers use the `Scaled::get` copy (premultiplied, as main). A repaint reads the copy: no decode.
  A picture that is drawn at a second size keeps its full pixels in the `KEPT` list, so a box that changes size at each frame does not decode at each
  frame.
- The scaled cache (`Scaled`) is 64 MiB, the old limit of the decoded pictures of a page. A picture is scaled to a size smaller than its
  source, so every page that the old limit let show fits in it. Each entry has the number of the frame that used it last (`next_frame`,
  called at the start of each draw). When the cache is full, the entries that the last frames did not use go, all at once. An entry that this
  frame uses never goes. A picture that still finds no room is drawn from its source pixels, as the code did before the cache (the source
  stays in the list of kept pixels). So a frame never decodes a picture again because of the cache.
- The list of kept pixels knows the frame (`Pixels::next_frame`, called with `Scaled::next_frame`). Pixels that the frame has read cannot be
  pushed out by a later read of the same frame. When no older pixels are left to push out, the new pixels are not kept (the reader still gets
  them). A cycle of reads that is larger than the list (16 photos of 12 MB, 64 MiB of room) then hits for the 5 that fit, and misses for the rest.
  Before, the least recently read went first, so such a cycle missed every time. The list never holds more than 64 MiB. Before the first frame
  nothing is protected (scripts without a paint keep the old order).
- The cache holds the identity of a picture (`Pixels::id`, a weak handle), not the picture. A picture that the page drops frees its file and
  gives its bytes back to the page budget, though the cache still has its small copy.
- A paint that has to decode a picture for the cache reads it (`Pixels::read`) and does not put it in the list of kept pixels: the pixels
  are released at once, and they would only push out the pixels of pictures that wait for their first paint.
- A decode at the load reserves its room in the list first (`Pixels::reserve`). Workers that run at once cannot hold more than the
  list holds.
- Canvas `drawImage`, `createImageBitmap`, `naturalWidth` and border-image read the full pixels through `shared()`.

Rejected: decode at the display size with JPEG scaled IDCT. It makes the decode 4 to 8 times cheaper, but the pixels differ from
the nearest pick of today. The task says the painted pixels stay identical.

Rejected: check only the header at load. It gives `load` for a cut PNG, GIF or WebP, which was `error` before.

## Memory bound

Additive worst case: file bytes 64 MiB per page, kept full pixels 64 MiB per process (the reservations of the loads count in it),
transient decode 64 MiB per process, scaled cache 64 MiB per page. The test with 200 pictures of 1 MiB checks the kept list.

A picture past the file budget (about 41 photos of 1.5 MB) still fails, with the same event as before.

## Measurements

These first tables are from before the merge with origin/main (see "Merge with origin/main" for the new numbers).

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 16 threads, 30 GB (wall times are upper bounds; the claim is the
instruction count). Tool: `bare-mcp` (open, screenshot), release build with symbols, loopback server, window 1280x800. RSS: after the first
screenshot; peak: VmHWM. Instructions: `perf stat -e instructions:u` of the `bare-mcp` process, billions, with 5 to 20 repaints after the
first screenshot. Repaint: a screenshot after a change of text (stack pages) or of the width of the photo (animation), median of 5 to 20.
3 runs per cell; the spread is under 1 MB of RSS (3 MB for the stacks) and 0.02 G of instructions; time varies 10% to 30% (other builds ran).
Page and scripts: `~/.cache/10wh/fix/image-memory/` (`matrix2.sh`, `meas2.py`, `cmp.py`). Columns: base 2b0c4784, head (346586b0, before this
change of the cache), final.

STACK16 = 16 photos of 2000x1500 on top of each other in a box of 1200x750 (the base shows 5). PHOTOS16 = 16 photos of 1200x750 (350 KB each)
on top of each other, at 1000x625: the copies are 40 MB, and the 16 sources are 57.6 MB, so the old limit holds them all. ANIM = one photo
whose width changes at each frame.

| page | loaded | RSS MB base / head / final | peak MB base / head / final | G instr base / head / final | repaint ms base / head / final |
|---|---|---|---|---|---|
| 5 photos 2000x1500 | 5 / 5 / 5 | 97 / 42 / 42 | 97 / 94 / 94 | 1.54 / 1.54 / 1.54 | 10 / 10 / 10 |
| 40 photos 2000x1500 | 5 / 40 / 40 | 97 / 101 / 101 | 97 / 188 / 190 | 1.59 / 12.3 / 11.7 | 13 / 28 / 30 |
| STACK16 | 5 / 16 / 16 | 97 / 87 / 118 | 97 / 152 / 151 | 3.16 / 52.4 / 8.2 | 22 / 475 / 27 |
| PHOTOS16 (under the old limit) | 16 / 16 / 16 | 90 / 102 / 115 | 90 / 111 / 115 | 3.36 / 15.96 / 3.59 | 33 / 189 / 34 |
| 16 photos 1200x750 at their size | 16 / 16 / 16 | 90 / 94 / 94 | 90 / 94 / 94 | 4.24 / 4.24 / 4.24 | 40 / 45 / 45 |
| 20 PNG 100x100, 1:1 | 20 / 20 / 20 | 33 / 34 / 34 | 33 / 34 / 34 | 0.59 / 0.59 / 0.59 | 10 / 10 / 10 |
| ANIM 1200x750 | 1 / 1 / 1 | 35 / 36 / 36 | 35 / 36 / 36 | 0.86 / 0.96 / 0.96 | 9.2 / 10 / 9.9 |
| ANIM 2000x1500 | 1 / 1 / 1 | 45 / 35 / 34 | 45 / 41 / 41 | 1.06 / 1.36 / 1.36 | 9.2 / 9.4 / 9.7 |

Reading it:

- Every page that the old limit let show (5 photos, PHOTOS16, 16 photos at their size, 20 PNG) has the same instructions as the base (PHOTOS16
  +7%, for the copies) and the same repaint time. The head thrashed: 5 times the instructions and 6 times the repaint time on PHOTOS16, 17 times
  on STACK16. Now each picture decodes once.
- Memory after the screenshot: 5 photos 2.3 times lower. PHOTOS16 is 25 MB higher than the base (115 and 90 MB): the copies are 40 MB, and
  the allocator keeps the holes of the 16 sources that it freed. This is the one page under the old limit that uses more memory than the base.
  The peak is the same as the RSS, so the load does not add to it.
- A photo whose width changes at each frame decodes one more time (the second size), once: 0.1 G for 1200x750 and 0.3 G for 2000x1500.
- 40 photos: all 40 show, and 36 of the 40 boxes are in the window (1280x800 holds 6 boxes of 200x150 in a row, 6 rows). Each shown photo
  costs one decode (0.25 G, 25 ms), so the first screenshot takes 1.1 to 1.5 s (base 0.27 s with 5 shown). The peak is 190 MB. It comes
  from what the page holds, not from a decode: 30 MB the process, 64 MB the files of 40 photos (they stay, so that a photo can decode
  again), 60 MB the pixels of the 5 photos that the workers decoded at the load (the base has these 60 MB too), about 30 MB the decodes
  that run at once. The reservation in the list of kept pixels (`Pixels::reserve`) keeps the loads from going over 64 MiB, but it does not lower
  this peak.
- A page with 40 photos below the window (a spacer of 5000 px first), head build: 3.1 G instructions and 154 MB after the screenshot, the 5 photos
  that the load decoded stay in the list until a paint reads them (base: 1.4 G and 101 MB, 5 loaded, 35 failed).

Second measurement (base and final, 3 runs, 6 repaints): the same counts for 5 photos (1.58 and 1.59 G), 40 photos (1.64 to 1.66 and 11.8 G), PHOTOS16
(2.52 and 2.74 G) and STACK16 (2.48 and 7.03 G). The machine was busier: the first screenshot of 40 photos took 1.7 to 2.0 s (base 0.29 to 0.65 s).

Pixel check: screenshots of the base and of the final build, byte for byte the same PNG, on 11 pages: 5 photos (and after a scroll), 5 stacked,
20 small PNG, 5 progressive JPEG, PHOTOS16, 16 photos at their size, one photo at three sizes and at a taller size, one photo at two sizes, one photo at
800x600, and a fade of 16 photos. The 12th page, 10 photos, is not the same: the base fails 5 of them (not under the old limit).

Decode at a reduced size (JPEG scaled IDCT) for the 40 photos: `zune-jpeg` 0.5.15 has no scaling. It would take a scaled IDCT (1/2, 1/4, 1/8) in
a fork of its `mcu.rs` and `idct/`, about 1000 lines to read and test, and the pixels would differ from the nearest pick of the full decode.
That is a change of the painted pixels. It needs the owner's decision first.

A picture that is covered by an opaque picture is still decoded and drawn (as in the base). A skip needs the display list to know that a later
item covers the box of an image item with opaque pixels. A JPEG has no alpha, but a PNG needs a scan of its pixels, and a clip, an opacity or a
transform between the two items breaks the proof. Not built: the cache makes a page under the old limit cost the same as the base without it.

An earlier version proved each file at the load and never kept those pixels. These cells were measured with it and are not measured again: 100
and 200 photos load 41 (the file bytes fill the 64 MiB page budget; the rest fail as before); 5 progressive JPEG photos have 1.9 times
less memory after the screenshot; a scroll to 4000 px on 40 photos gives the same as no scroll; at `CPUQuota=25%` the first screenshot of 40
photos took 8.9 to 9.2 s (before: 1.28 s with 5 shown).

Slow network (loopback server, 1 MB/s per photo, 1 run, final version of the earlier change): 5 of 5 photos before and after, first screenshot
3.28 s and 3.33 s. A connection that drops in the middle of photo 3 (1 run): 4 of 5 before and after, no hang. Not run again for this change: it
does not touch the load of the bytes.

## Merge with origin/main (36c58101, then cc667a61)

Main changed how pictures are drawn (`resize.rs`: soft edges, premultiplied, `sharp`, SVG shapes at the drawn size) and `Pixels` (`vector`, `at`). The
merge needed these decisions:

- `dom.rs`: `LazyPixels` has both fields, `file` (mine) and `draw` (main's vector). A picture is one or the other. `Deref` stays removed: main's new code
  that read `&*pixels` calls `shared()` now (a file picture has no slice to borrow).
- `layer.rs`: main's `Scaled::get` (premultiplied `resize`, cleared when full) is kept as the result, with my frame stamps, weak ids and
  64 MiB. `get` always gives pixels (when there is no room it makes them again from the source, no store); `kept` and `nearest` give `None`
  when there is no room, and `draw_image` then draws from the source as main does. `get` of a vector picture never reads the source.
- `canvas.rs`: main's `draw_image` with a copy in front of each of its three paths, used only where the copy is the same pixels (above).
  A copy is not used for a picture that is not smaller than its source: that one reads the source, as in main.
- `images.rs`: the SVG branch is main's (`Pixels::vector`); a test checks that it takes nothing of the page budget.
- Tests: `tests/image_frames.rs` moved into the crate (`image_frames_tests.rs`), because `draw_image` is `pub(crate)` now; the reference is a copy of
  main's `draw_image` (`main_draw`), with `sharp` and smooth. The tests that touch `KEPT` run one at a time (`alone`).

A first build of the merge of 36c58101 kept a copy of the box at level 0 too. That copy was the pixels that `stretch` gives, and main drew
the same then. It brought 16 stacked 2000x1500 photos from 808 ms to 35 ms. Main's #1522 (466fbae66) changed the level 0 drawing to
`Axis::drawn`, which depends on the place of the box. So the copy at level 0 is gone (see the design), and so is its gain.

The second merge (cc667a61, #1512 "added pictures") brought `Pixels::counted` and `WeakPixels` (elements with one URL share one bitmap). The
budget refund of `counted` is what `Held` does here, so `counted` is not used and was not kept. `weak` is used, and works on a file picture.
The conflicts: `dom.rs` (the `_count` field and `counted`), `images.rs` (main's `Count` against my `Held` and the load), two test
files (`Arc::new(AtomicUsize::new(0))`: main's side).

The third merge (466fbae66, #1522; then e64f382ed) had one conflict: the last `else` of `draw_image` in `canvas.rs` (the level 0 copy; main's
`Axis::drawn`). Main's new `layer.rs::draw_part` read `Pixels` through `Deref`: it uses `shared()` now. A source whose pixels are not the size
of the picture draws nothing there, as before.

Same-main comparison. Reference: `bare-mcp` built from origin/main e64f382ed in `~/.cache/10wh/base-src`; merged build = this branch (merge of
e64f382ed). Same machine, tool and pages as above, window 1280x800. `round4m.sh` and `matrix4.sh`, 3 runs, median [min-max]. On `gal_40` and
`stack_16` main loads 5 and the merged build loads all, so those rows do different work.

| page | loaded main / merged | RSS MB main / merged | peak MB main / merged | G instr main / merged | repaint ms main / merged |
|---|---|---|---|---|---|
| gal_5 (5 photos 2000x1500) | 5 / 5 | 100.3 / 46.2 | 100.3 / 97.8 | 1.62 / 1.62 | 12.0 / 11.7 |
| gal_40 | 5 / 40 | 102 / 105.7 | 102 / 152.9 | 1.67 / 10.85 | 12.6 / 21.6 |
| mstack_16s (16 x 1200x750 at 1000x625) | 16 / 16 | 91.2 / 95.0 | 91.2 / 95.0 | 11.71 / 11.60 | 68.9 / 74.4 |
| sharp_stack_16 (pixelated) | 16 / 16 | 91.2 / 116.9 | 91.2 / 116.9 | 4.68 / 2.61 | 32.4 / 19.5 |
| stack_16 (16 x 2000x1500 in 1200x750) | 5 / 16 | 98.2 / 117 | 98.2 / 122.8 | 6.61 / 37.44 | 40 / 353 |

gal_40 first screenshot: 0.32 s on main (5 shown), 1.43 s merged (40 shown, 36 boxes in the window). Spread of every cell: RSS and peak under
4 MB, instructions under 0.2 G, except stack_16 merged (repaint 331 to 434 ms).

- 5 photos: same instructions and repaint time as main, 54 MB lower RSS after the screenshot, 2.5 MB lower peak.
- 40 photos: all 40 show (main 5). Peak 153 MB (main 102), 6.5 times the instructions, first screenshot 1.43 s. This is the work of 35 more
  decodes, and it is the page that main shows broken. The peak was 189.5 MB in the earlier measurement (main cc667a61); the cause of the
  lower number is not known (hypothesis: a different main, and the frame rule keeping fewer decodes alive).
- Under the old limit with the same photos (mstack_16s): the same as main (+4 MB RSS, +8% repaint, same instructions). The copy at level 0 is gone, so
  the gain of the earlier merge (3.5 times fewer instructions) is gone too. `sharp` and the pictures drawn at less than half keep their copy
  (pixelated: 1.8 times fewer instructions, +26 MB RSS).
- stack_16 (16 photos of 2000x1500 drawn at 1200x750, level 0): 16 show (main 5). Each repaint reads 16 sources of 12 MB. The list holds 5 of
  them (64 MiB), and the other 11 decode at each repaint: 353 ms and 37 G, against 40 ms and 6.6 G for the 5 that main shows. This is the cost
  of showing the 11 photos that main does not show, 22 ms for each one. It is the one place where this change makes a repaint slower than
  main on a page that main can show in part.

Pixel check against the main build, byte for byte, same PNG: gal_5 (and after a scroll), 5 stacked, 20 small PNG, 5 progressive JPEG, mstack_16,
mstack_16s, a photo at three sizes and at a taller size, a photo at two sizes (width animation), a zoom, a fade of 16 photos, 5 pixelated photos,
16 pixelated stacked photos, 5 photos as `background-size: cover`, two SVG pictures (a circle at 300x200, a triangle at 77x51): 15 pages, all equal
(a first run of gal_5 was different once: main's first screenshot came before its 5 photos had loaded, on a cold server; 3 more runs are equal).
Not equal, as expected: gal_10, gal_40 and stack_16 (main fails photos that the merged build shows; which 5 of 10 main shows changes from run
to run).

### A capture at 2 pixels for each CSS pixel

`open` with `device_scale_factor: 2` sets `devicePixelRatio` and nothing else: `bare-mcp` still paints at 1 pixel for each CSS pixel (the screenshot is
1280x800). To draw at the size that a 2x capture draws, the pages have `zoom: 2` and the window is 2560x1600 (`z2_*.html`, `open` with `width` and
`height`): each box is 2 times wider and taller. 3 runs, main / merged:

| page | loaded | RSS MB | peak MB | G instr | repaint ms |
|---|---|---|---|---|---|
| z2 gal_5 | 5 / 5 | 108.9 / 58.1 | 123.8 / 109.5 | 2.32 / 2.32 | 30.3 / 31.6 |
| z2 gal_40 | 5 / 40 | 111.3 / 126.8 | 126.0 / 164.4 | 2.37 / 12.75 | 41.7 / 81.5 |
| z2 mstack_16s (boxes 2000x1250, larger than the 1200x750 source) | 16 / 16 | 99.2 / 103.0 | 114.1 / 117.6 | 44.42 / 43.98 | 350.6 / 333.3 |
| z2 stack_16 (boxes 2400x1500, larger than the 2000x1500 source) | 5 / 16 | 105.9 / 124.7 | 121.0 / 139.5 | 23.7 / 83.97 | 216 / 694 |

Byte for byte equal to main: z2 gal_5, z2 mstack_16s, z2 sharp_stack_16 (and the other z2 pages that main loads in full). z2 gal_40 and z2 stack_16
differ because main loads 5.

- Memory is not worse than main where both show the same photos: gal_5 50 MB lower after the screenshot and 14 MB lower at the peak, mstack_16s
  4 MB higher and 3.5 MB higher.
- At 2x, a box is larger than its source (upscale), so no copy is made and the picture reads its source. Sixteen such photos of 2000x1500 need 192 MB
  of sources, and the list of kept pixels holds 64 MiB. With the frame rule the list keeps 5 of them and 11 decode at each repaint: 694 ms
  for the 16 photos (581 to 788 ms). The measurement before the rule was 833 ms and 108 G, on the earlier main (cc667a61, a different build), where
  all 16 decoded at each repaint. I did not build the same main without the rule, so the gain (about 17% of the time) is a hypothesis for the part
  that the rule brings. Main shows 5 of them (216 ms). A larger list would raise the peak for every page, so it is not done.

## Tests

- `bare-html` `pixels_file_tests`: decode once, release, order of eviction, `offer` never evicts, drop gives the room back, 200
  pictures of 1 MiB stay in the bound, a picture over the bound is not kept.
- `bare-image` `scan_tests`: the file table of 12 fixtures (PNG, GIF, WebP, gray, noisy, progressive and baseline JPEG), the
  marker walk (including a length of 0 and 1), and `verify` against `decode` for every cut. The bit flips run on all 8 bits of the
  files that the scan can prove (baseline JPEG) and on bits 0 and 5 of the other files, so the test takes about 64 s in a debug
  build.
- `bare` `images_lazy_tests`: the answer of `load` equals the old decode answer over cuts and flips of 11 fixtures; the budget is
  held until the picture drops; a picture over the budget fails and gives nothing back; a page of 40 PNG 2000x1500 gives 40 done
  and 0 failed, with the right color painted, and the kept list is inside its bound; two elements with one URL; `load` and `error`
  events for a good, a cut and a junk file.
- `bare-paint` `image_cache_tests`: the new pixels equal the pixels that main draws (`main_draw`, a copy of main's `draw_image`) for 13 sizes and clips, with
  `sharp` and smooth (file and vector bitmaps, second frame); a picture of shapes is drawn at the drawn size once and never at its own size; no decode on a repaint or a scroll; a box as large as the source keeps its pixels; a hidden box decodes nothing; a
  wrong pixel length draws nothing; background layers are identical.
- `bare-html` `pixels_file_tests` (new): a reservation cannot go over the list and gives its room back; `read` puts nothing in the list.
- `bare-paint` `image_frames_tests.rs` (was `tests/image_frames.rs`; also 16 pictures scaled down smoothly): 16 pictures whose copies fit the cache, and 24 whose copies do not (20 copies and 4 drawn from the
  source), decode once in six frames and draw the pixels of the source (with the old clear-when-full code the first one decodes six times);
  pictures at their own size are not copied; a scroll to other pictures drops what the frame before used; a picture that the page
  drops frees its file though the cache has its copy.
- `bare` `images_lazy_tests` (new): a scroll, a resize of the box, a new `src` and a larger window repaint with the right pictures; a canvas
  `drawImage`, `getImageData`, `naturalWidth`, `img.decode()` and `createImageBitmap` read a picture that the painter let go of; a cut file
  and an animated GIF (`tools/fixtures/img/animated.gif`) are what they were.
- `bare-paint` `image_cache_tests` (third merge): `main_draw` uses `Axis::drawn`; `a_box_at_any_place_gives_the_pixels_of_main_also_after_it_moved`
  moves boxes of 6 sizes (smooth and `sharp`, at less than half and by less than half) over a canvas of 700x400 with one `Scaled`, at places on and near
  the edges of the tiles of 254 and the runs of 127, and with a clip that cuts them: the pixels are main's each time. `draw_image` takes boxes on
  whole pixels, so fractional boxes are not reachable here; the test of `Axis::drawn` with fractions is main's.
- `bare-html` `pixels_file_tests`: `a_cycle_of_reads_keeps_the_pixels_that_the_frame_read_and_never_grows` (3 pictures, room for 2, 4 frames: the first
  2 decode once, the third at each frame; the list stays in its bound; a scroll gives the room to the one that is read next).
- `t` (all covering tests) passes. `bare-drive --test images` passes (8 tests).

## Known limit

A frame that needs more than 64 MiB of copies at once (the old limit of the pictures of a page) draws the rest from their source pixels, and the
list of kept pixels holds 64 MiB of sources. A page with pictures on top of each other that needs more than both decodes the ones that do not
fit again at each repaint (the 5 that fit stay). No page that the base could show reaches it. Photo sliders do not reach it either: hidden slides (`opacity: 0`, or
outside a clip) are not drawn.

A picture that is drawn at its own size or larger, or at more than half of its size (a reduction of less than half, level 0), is not copied: it
reads its source, which stays in the list of kept pixels. Photos of that kind that together need more than 64 MiB of pixels decode again at each
repaint (see stack_16 and the 2x table). This was a design change of the third merge: the weights of main's `Axis::drawn` depend on the place of
the box. The way to remove this cost is not to decode a photo that an opaque photo covers (see above), or a larger list for pages that need it.

## Not tested

- A real capture at 2 pixels for each CSS pixel: `bare-mcp` has none. The 2x boxes were drawn with `zoom: 2` in a 2560x1600 window (see above).
- A quiet machine for wall time. Other agents ran builds at the same time.
- Miri: no `unsafe` code changed.
- A real network. The slow network and the cut connection ran on loopback.

## Noticed

- `bare_image::decode` of a GIF panics when a frame starts outside the screen (`crates/image/src/lib.rs`, the slice of `cols * 4`
  bytes). It happened before this change. The picture fails in its worker. Not fixed here.
- The HTTP cache keeps a second copy of each response (`client.keep`, up to 64 MiB). Not changed.

## Measured again on main 56ec7bdfd

`bare-mcp`, 3 runs, median. 5 photos: memory after a screenshot 101 → 46 MB, peak 101 → 98 MB, 1.62 → 1.61 G instructions. 40 photos: 5 → 40 shown, peak 104 → 154 MB, 1.70 → 10.9 G, first screenshot 0.15 → 1.36 s. 16 stacked photos of 1200x750: 11.7 → 11.6 G, the same repaint time. 16 stacked photos of 2000x1500: 5 → 16 shown, one repaint 58 → 480 ms.

Main now places a box at parts of a pixel (`by` in `layer.rs`) and draws SVG pictures in a layer at the size of the box. The merge keeps both. 15 pages are equal to main byte for byte. The 3 other pages are the ones where main fails photos.
