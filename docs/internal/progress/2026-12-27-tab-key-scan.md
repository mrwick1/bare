# A press of Tab scans up to the next stop, not the whole page

## The problem

Each press of Tab (and Shift+Tab) built the list of all focusable elements of the page (`Dom::tab_order`) and used one entry of it. The cost grew with the page: 1.4 M instructions on a small page, 47 M at 8,000 rows (48,000 nodes). An agent or a user who tabs through a form on a big page paid this for each key.

## The cause

`tab` called `tab_order`. It walked every node, tested six tag names and two attributes for each, and ran `focusable` (a walk up the ancestors) for each candidate. It then took the neighbour of the current element in that list. Profile of the report: `find_atom` 34%, `is_html` 15%, `tab_order` 12%, `focusable` 10%.

## Design

Data: `Document::tab_positive`, a flag. It is set at each write of a `tabindex` attribute whose value parses (`trim().parse::<i64>()`, as `tab_order` does) as a positive number. The write goes through `note_name`, which every writer of an attribute calls (parser, `insert_element_ns`, `import_node`, `set_attr_atom`). A clone copies existing attributes, so it cannot make a new positive value. The flag never goes back to false: `false` is final, `true` means maybe. The name `tabindex` is atom 3 of the name table (`Atom::TABINDEX`), so the check at each write is one integer compare.

Algorithm (`Dom::tab_next`):

- With a positive `tabindex` somewhere, or with a shadow root, the old list code runs (`tab_order`, unchanged). The order there is not the tree order, or it follows the flat tree.
- Otherwise the order is the tree order of the stops. A stop is a node that `tab_order` keeps: a candidate (`tab_candidate`), with no negative `tabindex`, that is `focusable`. `tab_stop` is that test for one node.
- Tab: if the current element is a stop, scan forward from it to the first stop; if there is none, scan from the top of the tree (the wrap). If the current element is not a stop (none, removed, hidden, disabled, `tabindex=-1`, not a candidate), the result is the first stop, as in the list code.
- Shift+Tab is the same scan backward (`tab_step` walks to the previous node in tree order), and the wrap gives the last stop.

Complexity: from O(nodes) for each press to O(nodes between the current element and the next stop). The wrap and the first press from no focus scan up to the first (last) stop. The cost for each node is lower than before: a node that is not an element is skipped at once, and the tag is read once.

Rejected: a cached list of stops, kept until the next change of the tree. It needs a revision for each way that a stop can change (attribute, `hidden`, `inert`, `disabled`, ancestors, `details`), and the first press after any edit still walks the page. The scan needs no cache and cannot be stale.

## Result

Machine: archMachine, release build with symbols, `perf stat -e instructions:u` on `bare-mcp`, 3 fresh processes for each cell, 15 presses in each run. Spread is below 0.1% for each cell (the table gives the minimum). Base binary: commit `2b0c4784` (the build of the other hunters). The branch is on `36c58101`, which has no change in this path. Pages and scripts: `~/.cache/10wh/fix/tab-key/` (`kit_*.html` is the page of the report: 30 fields, then N rows of a link and a paragraph; `far_*.html` is N rows of text and one button at the end).

Instructions for one press of Tab, in thousands:

| Page | Before | After | Gain |
|---|---|---|---|
| small (`kit_small`) | 1,447 | 1,290 | 1.1x |
| 1,000 rows (6k nodes), first stop near | 6,295 | 326 | 19x |
| 4,000 rows (24k nodes), near | 23,764 | 416 | 57x |
| 8,000 rows (48k nodes), near | 47,034 | 537 | 88x |
| small, one button (`far_small`) | 261 | 263 | same |
| 1,000 rows, the only stop at the end | 3,086 | 1,608 | 1.9x |
| 4,000 rows, far | 11,599 | 5,693 | 2.0x |
| 8,000 rows, far | 22,954 | 11,142 | 2.1x |

Shift+Tab: 8,000 rows near 47,135 to 591; far 23,018 to 11,112; small 326 to 328.

The realistic row is the page of the report with a stop near the current element: 47 M to 0.54 M at 8,000 rows. A press that must go far (the wrap, or a first stop at the end of a long page) is 2x cheaper than before, because the scan skips text nodes and reads the tag once, but it is still linear in the nodes it passes.

An older build of this change gave 34 M for the far row (the check of `tabindex` ran for each node). The fix is `tab_stop`: candidate first, `tabindex` only for a candidate.

Wall time for one press, median of 3, `act press` round trip included (about 0.5 ms), archMachine, other builds ran at the same time (upper bound):

| Page | Before | After |
|---|---|---|
| small | 0.61 ms | 0.53 ms |
| 8,000 rows, near | 4.90 ms | 0.61 ms |
| 8,000 rows, far | 2.16 ms | 1.40 ms |

Old device (`CPUQuota=25%`): 8,000 rows near 19.1 ms to 0.66 ms; far 7.2 ms to 6.4 ms.

Peak RSS (`VmHWM` of `bare-mcp`): 23 to 38 MB on both sides, within 1 MB.

Not on this path: slow network, dropped connection, storage.

## Tests

`browser_tab_scan_tests.rs`, 7 tests. All of them but the last pass on the old code too, except the one that counts work (`a_press_does_not_walk_the_page` failed on the old code: 6,000 buttons run over the step budget of the page).

- `random_documents_without_a_positive_tabindex` (60 documents) and `random_documents_with_a_positive_tabindex` (20): random trees of 8 to 21 elements from 41 kinds (links with and without `href`, buttons, inputs of each type, radio groups, disabled and `hidden` and `inert` elements, `details` with and without `open` and its `summary`, `fieldset disabled` with a `legend`, dialogs, iframes, `contenteditable` in four forms, `tabindex` of -1, 0, 2, +3, text and spaces). For each element as the start, and for no focus, both directions: the key must give the neighbour in `Dom::tab_order` (the old list code, kept as the reference), or its end.
- `edits_between_presses`: the focused element is removed, hidden, disabled, gets `tabindex=-1` or `inert`; a link loses its `href`; a positive `tabindex` is set and taken away; an element is inserted.
- `shadow_roots_slots_and_frames`: a host with a shadow tree, a slot and an iframe. It uses the list code, and the sequence is the one of the old code.
- `walks_and_wraps`: both directions, the wrap, no focus.
- `the_flag_follows_a_positive_tabindex`: 0, -5, `x`, `0x1` and `' 0 '` do not set it; `' +3 '` does; removing the attribute does not clear it; the parser, `setAttribute` on a detached element and a clone set it.
- `a_press_does_not_walk_the_page`: 6,000 buttons with text around them, a step budget of 20,000: each press must pass the budget.

Run of `t`: `browser_tab_scan_tests` 7, `browser_ui_tests` 24, `browser_ui_host_lines_tests` 3, `dom::` of `bare-html` 67, `browser_namespace_tests` 16. All pass. The random tests found no difference. A first version of the test failed because the parser copies a misnested `a` with its `id`; the test makes the ids unique now.

## Risk: low

- The fast path runs only with no positive `tabindex` ever written and no shadow root. Any other page runs the old code.
- The rule for a stop is the old rule (`tab_candidate` is the old closure; `tab_stop` is its test in the loop of `tab_order`).
- Every writer of an attribute goes through `note_name`. A new writer that skips it would hide a positive `tabindex`. The flag is checked by the test for the parser, `setAttribute` and `cloneNode`.

## Not tested

- The cost gate rows of the html crate. The change adds one integer compare for each attribute written (`note_name`). Hypothesis: below the noise.
- `tabIndex` set through the IDL setter and `importNode` from another document by a test (they use `set_attr_atom` and `import_node`, which call `note_name`).
- A page with 100,000 siblings of one parent.
- Chrome as the oracle: the order is the one of the old code, which has known gaps (a radio group is not one stop; Tab does not enter an iframe; a focused `tabindex=-1` element goes to the first stop, as Chrome would not).

## Noticed, not changed

- A focused element with `tabindex=-1` gives the first (last) stop on Tab, not the next one in the tree. Chrome gives the next one. This is the old behavior and the new code keeps it.
- Radio groups are not collapsed to one stop.
