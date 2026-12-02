# Emulation, PR a2: touch events and the tap (2026-12-02)

Design: `design-emulation.md` section 6, items 4 and 5. Builds on `2026-12-02-emulation-a1.md`.

## What changed

- `Touch` and `TouchEvent` (`shims/touch.js`, made at the first read of the name, only with touch emulation). One finger. `touches`, `targetTouches` and `changedTouches` are frozen arrays of `Touch` objects, not `TouchList`s.
- The tap (`browser_ui/touch.rs`, `Browser::ui_tap`, `Page::tap`): `pointerdown` (`pointerType: "touch"`), `touchstart`, `pointerup`, `touchend`, then `mousedown`, `mouseup` and `click` (a `PointerEvent` of type touch). The button takes focus. A checkbox toggles.
- A listener that cancels `touchstart` or `touchend` stops `mousedown`, `mouseup` and `click`. A canceled `pointerdown` stops the two mouse events and not the click. A disabled control gets the pointer and touch events only.
- `act click` is one tap. `act dblclick` is two taps (the second sends `dblclick` after its `click`, `detail` 2). `act hover` sends no event on a page with touch (`control.rs`).
- A page without touch is unchanged: no `Touch`, no `TouchEvent`, the mouse sequence.

## Tests

- `bare/src/emulation_touch_tests.rs` (8) and `mcp/tests/emulation_touch_tests.rs` (2, `act click`, `dblclick` and `hover` on a Pixel 7 page and a desktop page, through `bare-mcp`). All pass.
- The first engine run had one wrong expectation of mine (`touches[0] === targetTouches[0]` is true: one `Touch` object).

## Cost rows

Machine: archMachine. Base: `d203fe03` (origin/main). New: the merge of origin/main into `feat/emulation-a2`. Release builds of `-p bare --examples`. 20 rows (`focus_load`, `handler_load`, `browser_load event`, `web_apis_load`), 3 runs each, glibc. No emulation option set. No row is over +0.5%, so jemalloc did not run. Mean -0.005%. Highest: `handler_load 1` +0.138%, `browser_load event 1` +0.103%.

## Source size

Source: 197 added lines. Tests: 235 added lines.

## Not tested

Chrome: the order is from the Pointer Events spec and was not compared. `pointerover`, `pointerenter`, `pointerout`, `pointerleave` and the compatibility `mouseover` and `mousemove` are not sent. `:hover` does not follow a tap. `touchmove`, `touchcancel`, multi-touch, swipe and pinch. `Input::Click` steps of a run file (`drive_click`) still send the mouse sequence. A real window (a mouse click in a window with touch emulation stays a mouse click). A page that turns touch off live keeps `Touch` and `TouchEvent` once they exist. Windows.
