# Events across shadow roots

Branch `feat/shadow-events`, from main `05984666`. A composed event now crosses shadow roots with the path of the DOM Standard. Before, `dispatch_inner` refused it.

## What changed

- `browser_event_path.rs` (new): the event path through slots and from shadow root to host. Each entry has its own `target`, `relatedTarget` and phase. `composedPath()` hides closed trees. `target` and `relatedTarget` are cleared after dispatch when the standard says so.
- `dispatch_inner` keeps the plain path when the document has no shadow roots. A page without shadow trees does not run the new code.
- User input starts at the innermost element. UA events are composed as in Chrome (`mouseenter`, `mouseleave`, `pointerenter`, `pointerleave` and `change` are not). Link, button, label, form control and focus default actions work inside shadow trees. Tab order follows the flat tree.
- `document.activeElement` and `ShadowRoot.activeElement` retarget.
- Agent tools: `Page::query_all` and the locators find elements in open and closed shadow trees (`query_all_deep`).
- Tests: `browser_shadow_event_tests.rs` (8 cases with values from headless Chrome 155, one real-input fixture with 10 scenarios against a Chrome log), `crates/drive/tests/shadow_locate.rs` (3 step tests).

## Results

- `t` on the changed files: 58 passed, 0 failed, 9 ignored.
- WPT (`shadow-dom/*`, `shadow-dom/*/*`, `dom/events/*`, `dom/events/*/*`; 426 tests, 2 runs, 3 workers, memory profile):

| | PASS | FAIL | ERROR | UNKNOWN | CRASHTEST_OK | SKIP |
|---|---|---|---|---|---|---|
| base `05984666` | 83 | 134 | 5 | 1 | 50 | 153 |
| new | 97 | 120 | 5 | 1 | 50 | 153 |

  Lost 0, gained 14 (`shadow-dom/event-composed-path*.html`, `event-dispatch-order.tentative.html`, `event-inside-shadow-tree.html`, `event-inside-slotted-node.html`, `event-with-related-target.html`, `capturing-and-bubbling-event-listeners-across-shadow-trees.html`, `Extensions-to-Event-Interface.html`, `event-post-dispatch-*.html`, `dom/events/shadow-relatedTarget.html`, `dom/events/Event-dispatch-listener-order.window.js`). test262: not run, no JS engine change.
- Cost rows. `perf` is not allowed on this machine (`perf_event_paranoid=4`), so `cost_matrix.sh` could not run. I counted user instructions with `valgrind --tool=callgrind` (glibc only, `tcache_count=65535`, one run each; callgrind is deterministic). Jemalloc was not measured.

| Row | base | new | change |
|---|---|---|---|
| browser_load event 1 | 38,274,867 | 38,307,080 | +0.084% |
| browser_load event 10 | 333,017,997 | 333,370,886 | +0.106% |
| focus_load focus 1 | 51,121,314 | 51,414,486 | +0.573% |
| focus_load focus 10 | 450,639,339 | 452,800,778 | +0.480% |
| focus_load dispatch 1 | 39,852,197 | 39,859,703 | +0.019% |
| focus_load dispatch 10 | 349,635,916 | 349,616,029 | -0.006% |
| focus_load gc 1 | 47,443,649 | 47,823,780 | +0.801% |
| focus_load gc 10 | 425,680,044 | 429,580,920 | +0.916% |

  Over the +0.5% rule: `focus 1`, `gc 1`, `gc 10`. Cause not found (hypothesis: the new `EventState.shadow` field, and `parent_or_host` in `focusable()`, add work to the GC trace and the focus walk). A fix PR follows. `cost-debt.md` is not edited here.

## Live check, https://www.reddit.com/r/mcp/ (`--profile-mode memory`, no login)

- The error "dispatch of a composed event across a shadow root" is gone. The base build prints it three times. The new build prints none.
- With the shared shadow rules (#1441) merged, the page renders and the `computed-rules` limit is gone. The goals "more than 3 `shreddit-post`" and "the sort menu opens" are **not met**: after a scroll of 3000 px the page keeps 3 posts for 60 s, and `shreddit-sort-dropdown` has no `button` that a CSS locator finds. The cause is not known.
- The new build also logs `Failed to execute 'measure' on 'Performance': The mark 'fetchStart' does not exist` (base too).
- Screenshots: `~/.cache/h-live/new/1-loaded.png`, `2-scrolled.png`, `fail-L9.png`. Base: `~/.cache/h-live/base/`.

## Not done / not tested

- Reddit feed and sort menu.
- `delegatesFocus`.
- Jemalloc cost counts.
- `browser_focus_tests::driver_focus_uses_the_event_engine_and_checkpoints` fails when run alone, on base too (`events > 0`). It is not caused by this change.

## Noticed, not fixed

- `Element.slot` and `HTMLSlotElement.name` do not reflect to the attribute.
- `el.click()` on a label, link or summary is unsupported. On a checkbox it fires no `input` or `change`.
- `radio_group` and `form_owner(form=)` scan from the document root only.
- `aria-labelledby` and `by_id` in `locate.rs` look in the document tree only.
- Chrome reports `composed` true on `submit` while its path stops at the root. Bare keeps `submit` not composed.
