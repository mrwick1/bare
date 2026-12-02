# `drag` step and act op (2026-12-02)

An agent could not drag in Bare. `act` had no drag op, and `Page` had no drag. Kanban boards, sortable lists, sliders and file drop zones could not be tested. This PR adds `drag LOC to LOC` to the step lines and `op: "drag"` (with `to_ref` or `to_loc`) to `act`.

## What changed

- `Page::drag(from, to)` (`control.rs`): the pointer moves to the center of the source, the left button goes down, the pointer moves in 8 steps to the center of the target, and the button goes up there. Both elements must pass the `actionable` checks.
- A source that is not draggable gets pointer and mouse events only (`pointerdown`, `mousedown`, `pointermove` and `mousemove` on the way, `pointerup`, `mouseup`, `click`). A slider or a sortable list that uses pointer events works.
- A source that is draggable (`draggable="true"`, an `<a href>`, an `<img>`) gets the HTML drag as in Chrome (`browser_ui/drag.rs`). After 4px of move: `dragstart`, then `pointercancel`. Then `drag` at the source, `dragenter`, `dragleave` and `dragover` at the targets on each step. `drop` fires when a target canceled `dragover` with a `dropEffect` that `effectAllowed` permits. Then `dragend` at the source. No `pointerup`, `mouseup` or `click` fire for this drag (Chrome does the same).
- `DataTransfer` (`shims/clipboard.js`) gets a drag store: read/write at `dragstart`, protected at `drag`, `dragenter`, `dragover`, `dragleave` and `dragend`, read-only at `drop`. A link or an image puts its URL in `text/uri-list` and `text/plain`. `DragEvent` is new (it extends `MouseEvent`).
- A canceled `dragstart` stops the HTML drag. The press goes on as a pointer drag.
- Tool texts: the `act` description and schema, and the step list of `step` and `run_steps`.

## Tests

- `bare/src/control_drag_tests.rs` (7): the full HTML drop with `getData`, `types` and `dragend` on the source; `drag` and `dragover` on each step; no drop when `dragover` is not canceled; no drop when `effectAllowed` forbids the effect; the URL of a link in the data; a canceled `dragstart`; a pointer slider.
- `drive/src/steps.rs`: the parser test has `drag LOC to LOC` and a missing target.
- End to end, headless: `bare-mcp` release over stdio on a local page. `act drag` of a draggable card to a drop zone changed the DOM (`got card-a`). `act drag` of a pointer slider knob to a target gave `slider 300`. The `step` line `drag css="#card" to css="#col"` ran. `op: "drag"` with no `to_loc` gave the error `op drag needs to_ref (or to_loc)`.

## Cost rows

Machine: archMachine. Base: `d203fe03` (main). New: base plus this PR. 46 rows, 3 runs each (minimum), glibc: `browser_load`, `focus_load`, `handler_load`, `platform_load`, `scroll_load`, `selection_load`, `web_apis_load`. No row is over +0.5%, so jemalloc did not run. Highest: `platform_load class 1` +0.121%, `platform_load class 10` +0.109%, `selection_load short 10` +0.078%. Lowest: `focus_load focus 1` -0.179%. The new code runs only when a driver drags, so no row has a cause to move. Raw rows: `cost.tsv` in the session scratchpad.

## Not tested

Windows. A visible window (`--window`) and the `Remote` transport. A native mouse drag on a visible window (this PR does not change that path). A drag between frames, a drag of a text selection, a file drag from the system, `relatedTarget` on `dragenter` and `dragleave`. A source and a target less than 4px apart (no HTML drag starts).
