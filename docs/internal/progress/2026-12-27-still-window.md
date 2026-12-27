# A still window draws nothing, and a canvas frame lays out nothing (2026-12-27)

Base: `2b0c4784`. Hunter report: `~/.cache/10wh/hunt/w2-layoutpaint/REPORT.md`, sections 1 and 2. Two commits.

## Problem

1. A page with a `requestAnimationFrame` loop, a timer or a poller that changes nothing still painted the whole window on each task. With a
   `box-shadow: 0 0 100px` on 1000 cards, one paint cost 198 M instructions: one core at 100% for a page that does nothing.
2. A canvas (or a video frame) that a script redraws at its own size laid out the whole page on each frame.

## Cause

1. `Page::tick` and `Shell::tick` asked the window for a frame whenever a task ran (`ran`). `paint_at` always draws.
2. `Document::set_image` logs `Mark::Image` for every new picture. The mark seeds a dirty box (`refresh_once`), so a kept layout runs: O(page).

## Design

### Fix 1: ask for a frame only when the frame would differ

The window code is not changed. The skip happens where the frame is requested, not in `App::frame`. Reason: `Shell::frame` draws the chrome band
over the page and turns `false` from the page into a white page, so `false` is not "keep the old frame" for the real window. The loop of the
window (`tick` is called each round, on its own `next` time) does not wait for frames, so rAF callbacks, timers and input run at the same rate.

- `Page::pass(canvas, top, record)` is the old body of `paint_at`. With a canvas it draws as before. `record` is set only by `App::frame`
  (a frame of the window): it stores a `Shown` key of what that frame was drawn from.
- `Page::changed()` runs the same pass with no canvas: it brings the frame and the display list up to date (the work that the next paint
  needs first anyway), builds the key and compares it with the stored one. It draws nothing.
- `Page::tick` (App) and `Shell::tick` call `redraw` only when `ran && changed()`. The shell also redraws when `follow_focus` changed the
  key mode, because the mode shows in the overlay.
- Every other request for a frame (input event, resize, scale, wake, message, tab change, load state) is as before and always draws.
- Headless `paint()`, `paint_at(top)` (driver) and screenshots do not record and do not skip. They draw a full picture.
- Rejected option: return `false` from `paint_at` when the key is equal. It changes the meaning of `false` for the shell (blank page) and
  needs the window to know what is on screen (buffers, buffer age, a resized or lost buffer). Asking for no frame leaves the compositor
  with the buffer that it holds, so none of that can be stale.

Cost: one probe per task that ran. The probe is the work that a paint did before the draw (`frame_now`, the control check, the field
state). Complexity is O(controls in the band) and a clone of the scroll map. The key has `Shown { doc, epoch, lists, scroll, dev, scale, fields }`.

### Every input that paint reads, and how the key covers it

`paint_at` reads: `Page` (frame, painter, size, scale), the browser (scroll, focus, document, field state) and, through `Painter::draw_view`,
the display list, the offsets, the page bars and the field closure. The list reads the document, the styles and the layout.

| Input | Covered by |
|---|---|
| structure, text, attributes, style, sheets, form state that a rule reads, `:hover` `:active` `:focus` that a rule reads | `render_key` (`Browser::render_key`). A move bumps `Page::epoch` in `frame_now`. |
| images (`<img>`, canvas, video, WebRTC frames) | `Document::set_image` moves `revision`, so `render_key` moves, `epoch` moves. |
| CSS pictures (`background-image`, masks, markers), arrived late | `Page::relist` clears `listed`, the next pass builds the band again: `lists` moves. |
| web fonts | The version of the face set is in the key of `frame_pass` (since #1484), so a face that loads moves `epoch`. Test: `page_still_font_tests.rs`. |
| display list (band of the window) | `lists` counts each `build_band`. A scroll out of the band, a changed `select`, checkbox, radio or file text clears `built` or `listed`, so it builds and `lists` moves. |
| page scroll, scroll of each inner scroller | `Shown.scroll` is a copy of `Browser::scroll()` (page x, y and the map of nodes). Compared with `==`. |
| window size, dpr | `Shown.dev` and `Shown.scale`. A resize or a new scale also asks for a frame by itself. |
| hover, active | `rehover` runs inside the pass (same as a paint). Its effect goes through `render_key` when a rule reads the state. With no rule, nothing is drawn, so nothing changes. |
| focus, focus ring | the same, through `render_key` (`:focus`, `:focus-visible` rules). For a text field, `Shown.fields` holds the focus through the selection (`sel.filter(focused)`), so the caret appears and goes. |
| caret position, selection, field text, composition | `Shown.fields`: for each text field in the band, the node, its value, its selection (only when it has the focus) and the scroll of a textarea. There is no composition state in `Page`. The caret has no blink, so no time input. |
| textarea scroll (`area_top`) | in `Shown.fields`, taken after the caret reveal. |
| select popup, file dialog, drag | Not drawn by `Page`: the select shows its option through `chosen` (list). The picker is a portal. A drag draws nothing. |
| dialogs (`<dialog>`, modal), `<details>` | They are tree and style changes: `render_key`. |
| CSS animation and transition step | `frame_now` calls `motion_step`: the step is in `style_revision` (`set_animated`). A step that changes a style moves `render_key`. A step with no visible change draws nothing new. |
| video, canvas bitmaps, GIF | video and canvas: `set_image` (above). A GIF has no frame clock in `Page`. Not tested with a real video. |
| the find bar, hints, message, tabs, URL, load state (the chrome of `Shell`) | not read by `Page`. `Shell::tick` and `Shell::sync` ask for a frame for each change of them, as before. |
| the previous document while the next loads | `pass` with a loading session returns `true` for a probe (it asks, as before) and `false` for a frame (the old frame stays). No key is stored. |
| no frame (error, none) | a probe says `true` and the frame stores no key. The page keeps painting as before. |
| document id | `Shown.doc`. |
| child frames (iframes) | Not painted into the parent. Layout makes a replaced box and the display list has no child document, so a child page cannot change the parent picture. The child page that changes its own layout moves nothing here. |
| the buffer of the window (new, resized, two buffers, lost) | Not an input: a frame is always drawn in full into a free buffer, and the skipped frame leaves the buffer that the compositor holds. A new size or scale asks for a frame by itself. |

Where a class has no cheap revision, the probe says "changed" (no frame, loading, never drawn). `paint_fresh` (`check_frames`, tests) saves and
restores the key, the list count and the epoch, so a check does not change what the window compares with.

### Fix 2: a paint-only mark for a picture of the same size

`set_image` compares the size of the old and the new picture. When both exist and have the same width and height it logs `Mark::Pixels { el }`
instead of `Mark::Image { el }`. `revision` still moves, so `render_key` moves and the frame is updated.

What reads the mark:

- `refresh_once` (`browser_ui.rs`): `Mark::Pixels` seeds no box and gives `Change::Paint` when nothing else changed: the layout stays and the
  display list is built again (it holds a clone of the bitmap).
- `bare_css::cascade` (`Scopes`): no scope. The hints of the element are the size of the picture, and the size is the same.
  `has_names` and `browser_computed` (`sheet` touched): no effect, as for `Image`.
- Image cache, `object-fit`, `object-position`, `aspect-ratio`, background images: read the size only (`fitted_image`, hints) or are in the
  list (rebuilt). The first picture, a lost picture (`None`), a failed picture and a picture of a new width or height keep `Mark::Image`.
  A lazy image (`<img loading=lazy>`) and a late CSS picture do not go through this mark (`set_image` of a node: first picture is `Image`).
- Rejected option: a `same_size: bool` field on `Mark::Image`. It changes each match in four crates and says less.

## Measurements

Machine: archMachine (Ryzen 9 5900HX), shared with other builds, headless `cage` (pixman), `bare --window URL` (with the tab band), 5 s each, 3 runs per cell. Pages: `wgen.py`
in `~/.cache/10wh/fix/still-window` (cards `height:30px`, `box-shadow: 0 1px 3px #0003` unless said, 1000 cards).
Instructions: `perf stat -e instructions:u` on the process. Frames: `WAYLAND_DEBUG=client`, count of `wl_surface.commit()` (one extra run).
rAF: callbacks in the first 4 s of the page, counted by the page itself. Spread: the three runs.

Instructions of the whole process in 5 s (millions, range of 3 runs). "base" is `2b0c4784`, "fix1" is the first commit, "fix2" is both.
Frames are the `wl_surface.commit()` count in 5 s (one extra run). rAF is the callback count in the first 4 s.

| Page (1000 cards unless said) | base | fix1 | fix2 | Frames base -> fix | rAF in 4 s |
|---|---|---|---|---|---|
| raf_noop, small shadow | 5,174-5,186 | 107 | 107 | 658 -> 3 | 241 on all |
| raf_noop, shadow `0 0 100px #0008` | 99,000-110,000 | 489 | - | 517 -> 3 | 208-240 (base) -> 208-241 |
| idle | 74-75 | 67 | - | - | - |
| clock (1 s timer and rAF) | 5,150-5,350 | 274-275 | 273-275 | 669 -> 13 | 241 on all |
| a box that moves each frame (`left`) | 10,600-11,000 | 10,960 | 10,950 | 660 -> 657 | 241 on all |
| CSS animation of a background | 273-281 | 266 | - | - | - |
| canvas 50x50 redrawn each frame, 4000 cards, small shadow | 15,670-15,840 | 15,790-15,810 | 7,580-7,590 (2.08x) | 656 -> 659 | 241 on all |
| same, 4000 cards, no shadow | 11,995-12,033 | - | 3,775-3,787 (3.17x) | 654 -> 660 | 241 on all |
| same, 1000 cards, no shadow | 5,976-6,002 | - | 3,894 (1.53x) | 660 -> 660 | 241 on all |

Reading:

- FIX 1 removes the frames that show the same picture: 48 times fewer instructions on the no-change page, 19 times on the clock and about 200 times
  with a heavy shadow. The rAF rate stays at 241 in 4 s. A second measurement (2 runs, base and fix2 at the same time) gives the same: raf_noop
  5,157-5,186 and 107, clock 5,337-5,338 and 274-275, canvas with 4000 plain cards 11,979-12,013 and 3,759-3,776, heavy shadow (1 run) 101,042 and 489.
- A moving box still paints each frame (660 -> 657): the picture changes, so the key changes.
- FIX 2 removes layout. What stays on the canvas pages is real paint work (`Canvas::fill`, `fill_shadow`, the shadow kernels), about
  11.6 M per frame for 4000 cards with shadows and 5.8 M for 4000 plain cards. The win is 2.08x with shadows and 3.17x without. The
  hunter's 3x estimate holds only when the cards are cheap to paint. A later change can make the paint of a frame that changed only
  inside one canvas cheaper (damage); this PR does not.
- Ordinary page load, `bare --run`, instructions:u, 3 runs: load1000 base 11.406-11.417 M, after 11.413-11.418 M; load200 base
  10.585-10.594 M, after 10.578-10.596 M. The change is below 0.1%, which is noise.
- Not done: the CPUQuota=25% wall-time check and a huge-input row.

## Tests

- `page_still_tests.rs` (Page level): a task that changes nothing asks for no frame; a page never drawn asks for one; 26 cases that
  each change one input (text, style, structure, page scroll, inner scroll, field text, caret, selection, textarea, focus, blur,
  checkbox, radio, select, details, dialog, canvas, canvas size, display, class, sheet): the page asks for a frame and the frame equals a
  frame made from nothing; hover, resize and scale; an animation and a transition; a generated run (4 seeds, 120 steps: random changes,
  pointer moves and ticks) that checks the picture on screen against a frame made from nothing after each step.
- `browser_pixels_mark_tests.rs`: a canvas redrawn at its size runs no layout (`renders` and `kept` stay) and shows the new pixels, with
  `object-fit` and a box of another size; a canvas of a new size lays out; the first picture shows.
- `html/src/dom/pixels_mark_tests.rs`: the marks that `set_image` logs for first, same size, new width, new height, lost.
- Also run: `page_tests`, `shell_modes_tests`, `shell_chrome_tests`, `shell_pages_tests`, `browser_canvas_images_tests`, `browser_canvas_tests`,
  `browser_click_layout_tests`, `bare-css` `cascade::` and `has_names_tests`.

- `page_still_font_tests.rs`: a web font that arrives while a loop runs shows in the window, and the loop asks for no frames.
- After the merge with main (36c58101): 14 tests of this change pass, 428 of `page_`, `shell_`, canvas, click, fonts, media and computed styles, 206 of `bare-html`
  and 104 of `bare-css`. One fails: `browser_canvas_raster_tests::paint_shows_the_bitmap`. It fails the same way on main without this change
  (a scaled canvas now has soft edges).

## Not tested

- A real display, a real compositor with two buffers, dpr 2 on a real screen, a real video or a GIF, contenteditable typing, `<select>` popups, the chrome find bar with a running loop.
- An iframe page (we argue that the parent picture does not read a child document).
- Tests of the old code: the behavior tests were not run against the old binary (`changed` does not exist there). The cases compare the
  new frame with a frame made from nothing, which does not depend on this change.

## Noticed, not changed

- A CSS animation with no task (no `ran`) asks for no frame in the window, on the base and after: `Page::tick` returns `ran = false` for
  `motion_step`. The hunter saw 13 frames in 5 s. It looks like an old gap; the key would let it ask for a frame when the step shows.
- `Waker::wake` (a finished job) asks for a frame without the key. A page with a poller that wakes the loop paints once for each wake.
- `Page::paint` for a window page draws a white page for no frame; not touched.
