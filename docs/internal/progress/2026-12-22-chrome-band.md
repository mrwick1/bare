# Chrome step 2: the band above the page

Design: [design-chrome.md](../design-chrome.md). Tracker: [daily-browser.md](../daily-browser.md), M2.

## Change

- `shell_chrome.rs` draws a band of 66 CSS pixels above the page: the tab row (title or URL, `×`, `+`), the tool row (back, forward, reload, address field) and a 2 px loading bar. The buttons are polygons, so they need no icon font.
- The page draws into the buffer rows below the band and gets the window less the band as its viewport. Page code does not change.
- Pointer and wheel events over the band do not reach the page. The page gets the others with `y` less 66.
- The loading bar shows one third while the document is on its way, two thirds while requests wait, and nothing when the page is idle. It has no animation, so a loading page draws no extra frames.
- Each tab keeps its name. The shell names a tab again only when its document key moves (`Page::doc_key`), because the title walks the tree.
- The interactive window shows the band. `--no-chrome` hides it. `Shell::new` has no band, so the hosted window of `bare-mcp` does not change.

The buttons do nothing yet: step 3.

## Tests

`crates/bare/src/shell_chrome_tests.rs`: the page viewport is the window less the band, at scale 1 and 2. The page draws below the band. A click below the band reaches the page at its own place. A click on the band does not reach the page. A tab shows the title or else the URL. The tests failed before the change (5 of them on the band; the name test on the missing name). `t` passes: the `shell_chrome`, `shell_modes` and `shell_pages` tests.

## Real window

Nested Hyprland 0.57.2, headless output `HC` 1920x1080, release build, two pages. At scale 2 and 1.5 the band text and the buttons are sharp, by eye, and the page shows `dpr=2 2dppx=true` and `dpr=1.5 2dppx=false`.

## Cost rows

`cost_rows.txt` has no row of the shell. The paint and page code did not change: `shell_draw.rs` only made 5 items visible to the crate.

## Not tested

- The buttons and the tabs do not act yet (step 3).
- A pointer that moves from the page onto the band gives the page no `mouseleave`.
- Idle RSS with the band: measured at the end of M2.
