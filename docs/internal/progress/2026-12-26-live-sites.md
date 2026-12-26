# The sites that stopped in the weekly live check

The first run of `tools/live/check.mjs` had 8 sites that showed less than Chrome or nothing. This change fixes the causes for five of them.

| Site | Cause | Words before | Words after |
| --- | --- | --- | --- |
| Amazon | `ResizeObserver` stopped the page on a percent padding | fail | 96% |
| Notion | the same | fail | 96% |
| AWS docs | `documentElement.innerHTML` was not supported | 2% | 100% |
| Figma | `textTracks` had no `addEventListener` | a panic in one run | 100% |
| Wikipedia | no `HTMLDocument` (an error in the console) | 100% | 100% |
| IMDb | `Intl.NumberFormat` gave `1E4 bit`, so the site loaded a polyfill that fails | 1% | 51% |
| Airbnb | a captured `var` was read before its value was set | 6% | 4% to 19%: the page shows, with other content than Chrome |

"Before" and "after" are one run each, on live pages. A site can differ between two loads.

## The bug in Vex

`(function () { z(); var G = 1; function z() { return 1 > G } })()` threw `cannot convert a value to a number`.
The compiler does not write `undefined` to a `var` when its first mention in the text is its initializer. But a function declaration
runs before that text when an earlier statement calls it. For a variable in a context slot the slot was still the hole.
Now the compiler skips the write for a context slot only when the function has no function declarations. A variable in a register
has no closure, so its rule stays.

## Known gaps

- A percent padding of a grid item is of the content box of the grid container, because the grid area is not kept. Chrome uses the area.
- `HTMLDocument` is the same interface as `Document`. In Chrome it is a subclass.
- A `TextTrackList` fires no event yet.
- `FocusEvent.view` threw after a page read `UIEvent`. Now it gives a value. For `el.focus()` from a script it is null, and in Chrome it is the window.
- Figma panicked in the first weekly run. The report did not keep the message, and 6 more runs did not repeat it. The report now keeps it.
- Airbnb and IMDb still show less than Chrome. The cause is not known.

## Cost

`valgrind --tool=callgrind` of `bare-drive` (release, archMachine) on a small page with a `ResizeObserver` and 200 calls of a function with a
captured `var`, 3 runs each: main 7.36 M to 7.38 M instructions, this change 7.28 M to 7.38 M. The `interp_load` rows are bytecode by hand, and the
interpreter did not change, so they were not run.
