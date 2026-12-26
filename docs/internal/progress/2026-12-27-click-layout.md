# A click keeps the layout of the page

Follows [the five CSS features](2026-12-26-css-five-more.md), which left two rows over the cost rule.

## `scroll_load`: the cause

That file says "Hypothesis: other inlining choices". This was wrong. Callgrind shows one more full layout: 102 and not 101 for 100 clicks. The
`resize` grip asked for a layout at each press.

The larger problem is older. The key of the shared layout (`Dom::layout_shared`) held the revision of the hover, active and focus state. Each press
moves it, so each click laid out the whole page again, also when no rule reads `:active`.

## What other engines do

Read in the sources of 2026-12-26:

- Blink: `Element::SetActive` marks an element for a new style only if its style depends on `:active`. `IsAbsolutePointInResizeControl` returns
  at once for a box that cannot be resized.
- Blitz: `active_node` marks only the elements of the active chain for a new style.

## Design

- The user state is not in the key now. It changes a layout only through a style.
- A restyle in place keeps the address of the styles, so it drops the layout when `Styles::change_of` gives `Change::Layout` for an element. A
  rule that changes only a color keeps the layout.
- `grip_at` reads the styles of the chain first. It asks for a layout only if one of them has `resize`.

## A bug found on the way

A rule such as `a:hover::before { height: 30px }` changed nothing in the window. The style of the element was the same, so the frame saw no change.
Also the frame did not mark the `::before` node, so layout used its old result. Both are fixed: `RuleSet::restyle` gives a changed box as a new
style, and `Browser::refresh` marks the nodes of the boxes.

## `platform_load query 1`

No code change. The row is over the limit with glibc only, so it does not break the rule, which needs both allocators. 5 runs per side, `0f42ade8`
against `94de7e0c`, `codegen-units=1`:

| Allocator | Before | After | |
|---|---|---|---|
| glibc | 61.81 M | 62.25 M | +0.72% |
| jemalloc | 65.603 M | 65.606 M | +0.005% |

The count and the bytes of the allocations are the same. Callgrind puts most of the difference that it sees in the merge of free chunks in glibc.

## Cost

Ryzen 9 5900HX, instruction counts.

`scroll_load 10000 300`, `codegen-units=1`, 3 runs per side, spread below 0.02%:

| | Instructions | Layouts after 100 clicks | One click (p50) |
|---|---|---|---|
| `0f42ade8`, before the five features | 12,904 M | 101 | 7.7 ms |
| `94de7e0c`, with them | 13,015 M | 102 | 7.6 ms |
| This change | 3,138 M | 3 | 0.28 ms |

`cost_matrix.sh`, 50 rows of `browser_load`, `cssom_load`, `geometry_load`, `platform_load`, `scroll_load`, `select_load` and `style_load`,
`231c3397` against this change, minimum of 3 runs: no row is over the limit. The largest growth is +0.16% (`browser_load event 10`).
`scroll_load 10000 300` is -75.7% and `scroll_load 1000 300` is -28.8%.

## Tests

`browser_click_layout_tests.rs`: 5 tests. The two tests that count layouts failed before the change (1 and 6 layouts, now 0 and 1). The test of the
`::before` box failed too. 406 tests of `bare-css` and 517 tests of `bare` pass.

## Not tested

- test262, WPT and the public journeys were not run.
- The click time in a visible window was not measured.
