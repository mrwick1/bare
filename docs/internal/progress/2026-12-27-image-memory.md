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
- The painter (`crates/paint`): an `<img>` drawn smaller than its source (and at most 4 Mi px) keeps the result of its own nearest
  pick at the drawn size (`Scaled::nearest`, same formula, so the pixels are the same). The full pixels are released after it.
  Background and mask layers (`Scaled::get`) release them after the box filter. A repaint reads the kept result: no decode.
  A picture that is drawn at a second size keeps its full pixels in the `KEPT` list, so a box that changes size at each frame does not decode at each
  frame.
- Canvas `drawImage`, `createImageBitmap`, `naturalWidth` and border-image read the full pixels through `shared()`.

Rejected: decode at the display size with JPEG scaled IDCT. It makes the decode 4 to 8 times cheaper, but the pixels differ from
the nearest pick of today. The task says the painted pixels stay identical.

Rejected: check only the header at load. It gives `load` for a cut PNG, GIF or WebP, which was `error` before.

## Memory bound

Additive worst case: file bytes 64 MiB per page, kept full pixels 64 MiB per process, transient decode 64 MiB per process, scaled
cache 32 MiB. The test with 200 pictures of 1 MiB checks the kept list.

A picture past the file budget (about 41 photos of 1.5 MB) still fails, with the same event as before.

## Measurements

Machine: archMachine (Ryzen 9 5900HX, 16 threads, 30 GB), shared with other builds (wall times are upper bounds; the claim is the
instruction count). Tool: `bare-mcp` (open, screenshot), release build with symbols, loopback server. RSS: after the first
screenshot; peak: VmHWM. Instructions: `perf stat -e instructions:u` of the `bare-mcp` process, billions. 3 runs per cell.
Spread: RSS up to 2 MB, instructions up to 0.02 G, except where given. Page and scripts: `~/.cache/10wh/fix/image-memory/`.

| page | loaded before | loaded after | RSS MB before | RSS MB after | peak MB before | peak MB after | G instr before | G instr after | first screenshot s before | after |
|---|---|---|---|---|---|---|---|---|---|---|
| 5 photos | 5 | 5 | 97 | 42 | 97 | 94 | 1.36 | 1.37 | 0.10 | 0.10 to 0.15 |
| 40 photos | 5 | 40 | 99 | 102 | 99 | 189 | 1.41 | 11.83 | 0.26 to 0.30 | 1.08 to 1.19 |
| 20 PNG 100x100, 1:1 | 20 | 20 | 33 | 34 | 33 | 34 | 0.15 | 0.14 | 0.01 to 0.02 | 0.01 to 0.02 |

Reading it:

- 5 photos: the same time and instructions. Memory after the screenshot is 2.3 times lower. The peak is the same.
- 40 photos: all of them show now. Each shown photo costs one decode (0.25 G instructions), so the page costs 8 times more than when 35 of
  them failed. The peak is about 90 MB higher for a short time: the kept pixels and the decodes that run at once are each up to 64 MiB.

An earlier version proved each file at the load and never kept those pixels. It decoded 5 photos later than needed (first screenshot 0.11 to 0.24 s). With it,
these cells were measured and are not measured again: 100 and 200 photos load 41 (the file bytes fill the 64 MiB page budget; the rest fail as before);
5 progressive JPEG photos have 1.9 times less memory after the screenshot; a scroll to 4000 px on 40 photos gives the same as no scroll; at
`CPUQuota=25%` the first screenshot of 40 photos took 8.9 to 9.2 s (before: 1.28 s with 5 shown).

A photo whose drawn width changes at each frame: 19 ms for each frame before, 20 to 23 ms after (the second size decodes once more, 55 ms).

With the earlier version too: slow network (loopback server, 1 MB/s per photo, 1 run): 5 photos, 5 of 5 before and after, screenshot 3.39 s and 3.56 s; peak 96
and 53 MB (the decodes spread over the download). 10 photos: 5 of 10 before and 10 of 10 after.

A connection that drops in the middle of photo 3 (5 photos): 4 of 5 before and after, no hang, screenshot 0.13 s and 0.24 s.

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
- `bare-paint` `image_cache_tests`: the new pixels equal the old pixels for 13 sizes and clips (file and vector bitmaps, second
  frame); no decode on a repaint or a scroll; a box as large as the source keeps its pixels; a hidden box decodes nothing; a
  wrong pixel length draws nothing; background layers are identical.
- `t` (all covering tests) passes. `bare-drive --test images` passes (8 tests).

## Known limit

The scaled cache (32 MiB) clears when full. A screen that shows more than 32 MiB of scaled pictures at once decodes them again at each frame. It
needs pictures on top of each other: 16 photos of 1200x750 px in one place cost about 700 ms for each repaint (before: 32 ms, but only 5 of the
16 loaded). Photo sliders do not reach it: hidden slides (`opacity: 0`, or outside a clip) are not drawn, and 16 slides repaint in 26 ms as before.

## Not tested

- DPR 2 on a page with many photos. See the known limit.
- A quiet machine for wall time. Other agents ran builds at the same time.
- Miri: no `unsafe` code changed.
- A real network. The slow network and the cut connection ran on loopback.

## Noticed

- `bare_image::decode` of a GIF panics when a frame starts outside the screen (`crates/image/src/lib.rs`, the slice of `cols * 4`
  bytes). It happened before this change. The picture fails in its worker. Not fixed here.
- The HTTP cache keeps a second copy of each response (`client.keep`, up to 64 MiB). Not changed.
