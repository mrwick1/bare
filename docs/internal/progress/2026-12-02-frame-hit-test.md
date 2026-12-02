# A pointer action in a frame goes through the parent page (2026-12-02)

Follows `2026-12-02-iframe-frames.md`. Before this change, `act` sent a click in the child page without asking whether the parent covers the iframe.

## What is built

- `Page::through_frame(iframe, point)`: scroll the iframe into view in its page, map the point of the child page to this page, and hit-test there. The iframe must be the topmost element. Else `Refusal::Covered`. A point outside the window or the iframe box is `Refusal::Hidden`. `actionable` shares its scroll and cover code with it (`reveal`, `cover_check`).
- `drive::run::reach`: for `click`, `dblclick`, `hover`, `check` and `type` (the first key) on a target in a frame, find the point of the target in its own page, then go up one iframe at a time. The error is the one that a covered or hidden target of the top page gets (`covered`, `hidden`), so `covered` waits `COVER_WAIT` as before. The page of the frame gets no event when the check fails.
- A locator or ref that is not in a frame takes the old path.

## Choices

- The point of the child page is added to the border-box origin of the iframe. The child viewport is the border box (`browser_child.rs`, `child_browser`), so border and padding are not modelled.
- Each level hit-tests in its own page, so a cover inside a frame over a nested iframe also counts.

## Iframe size hint

The layout gave an iframe that had only `width` and `height` attributes a 0 by 0 box, so a pointer action in it failed as `hidden`. `crates/css/src/hints.rs` now maps `<iframe width height>` to CSS `width` and `height` (a number is px, `%` is kept) and defaults to 300 by 150 with no attribute (HTML, "Rendering"). Any rule of the page beats the hint.

- Tests: `hints::tests::an_iframe_gives_its_size_and_defaults_to_300_by_150` (css). `a_frame_with_size_attributes_lays_out_at_that_size_and_takes_a_click` (mcp): `<iframe width=300 height=200>` lays out at 300x200, one with no attribute at 300x150, and a click in the first works. Both failed before the hint. The other test frames use attributes again.
- Cost: the same base `885e095f`, 56 rows of `browser_load`, `navigation_load`, `cssom_load`, `style_load`, `sheets_load` and `geometry_load`. Mean +0.031%. Largest rise `navigation_load iterate 10` +0.363%, largest fall `navigation_load subclass 10` -0.414%. None over +0.5%.

## Tests

`crates/mcp/tests/frames_tests.rs`: 11 tests, all pass. The 3 new ones failed before the change (the two covered cases) or passed (below the fold):

- a frame covered by a parent `position:fixed` overlay: `covered`, the child marker stays `idle`; after the overlay goes, the click works.
- a frame below the fold: the click scrolls and works.
- a frame in a frame under a top overlay: `covered`.

The test frames use `width` and `height` attributes again (see "Iframe size hint").

## End-to-end check (release build)

Local page with a covered frame button, over stdio: `act click` gives `FAILED covered: iframe#fr is covered by div#veil at (35, 106)`, `read frame=f1` shows `idle`. `eval` removes the overlay. `act click` gives `ok`, and `read frame=f1` shows `paid`.

## Cost rows

- Machine: archMachine. Tool: `tools/js/cost_matrix.sh -a -g 'browser_load|navigation_load|cssom_load'`, base and new built with `--release --examples -p bare-vex -p bare`.
- Base: `885e095f` (the head of the PR before this change). New: this branch. 3 runs each, minimum of `instructions:u`, glibc. No row went over +0.5%, so no jemalloc run.
- Result: 38 rows. Mean change glibc +0.044%. Over under one allocator: 0. Over under both: 0. Failed: 0.
- Largest rises: `navigation_load frames 10` +0.334%, `navigation_load frames 1` +0.261%, `navigation_load iterate 10` +0.207%. Largest fall: `navigation_load subclass 10` -0.394%.
- These rows run no `act`. The touched code in the engine is one new `Kids::node_of`, so the movement is layout noise (hypothesis).

Nothing goes to `cost-debt.md`.

## Not tested

- Windows.
- A real site (Stripe, Turnstile).
- `drag` and `tap`: `act` has no such action, so nothing to hit-test.
- An iframe that is clipped by an `overflow` box of its parent (only the window clip and the cover were run).
- A frame taller than the window.

## Noticed, not fixed

- The child viewport is the iframe border box; border and padding of the iframe are not modelled.
- Out of scope, as asked: `display:none` frames, the nested-frame load bugs, the iframe `title` reflection, keyboard-only actions.
