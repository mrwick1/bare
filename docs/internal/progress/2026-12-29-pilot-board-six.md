# Six reports from the pilot board

2026-12-29

## Changes

- `document.write` (OFS-178): a script in the written text runs. A blocking or `defer` script goes to its place among the scripts of the document. Before, such a
  script never ran. Clarity loads its app this way, so its pages were blank. `Run::take_written` in `browser_loader.rs` does it. The order of one page with
  all kinds of written scripts is the same as in Chrome.
- `wait js` (OFS-167): a check that the 100 ms rule skipped was lost when the page had a later timer. The step then waited for that timer.
- A fixed box inside a fixed box (OFS-179) paints and is hit in the stacking context of the outer one (`display::nested`). Before, its `z-index` was compared
  with the one of the outer box.
- `dialog.showModal()` (OFS-181): the dialog matches `:modal`, is centered in the window and is above the page.
- `Intl.ListFormat` (OFS-156) has `format` and `formatToParts`.
- `Array.fromAsync`, `CSSLayerBlockRule` and `CSSLayerStatementRule` (OFS-180). claude.ai reads them to find an old browser.

## Checks

Linux, base 7587957ac.

- `clarity.microsoft.com/projects/view/abc123/impressions`: an empty body before, the sign-in dialog after. The home page has its Sign in button.
- `claude.ai/login`: "your browser is out of date" before, the sign-in page after.
- 13 live sites, before and after: no new error and no lost text that the change explains.
- Page with a 9 s timer: `wait js` took 9.0 s before and 0.1 s after.

## Cost

`cost_matrix.sh`, 226 rows of `bare-stress`, `loader_load`, `cssom_load`, `style_load`, `browser_load` and `fragment_load`, 3 runs each: no row over +0.5%, mean +0.016%.
The 5 cases of `interp_load`: no change over 0.01%. The counts are instructions, so they do not depend on the load of the machine.

## Not done

- A script that an async script, a `defer` script or a later `document.write` writes does not run.
- A written inline script runs after the script that wrote it, not inside the call.
- A modal dialog has no backdrop, no focus move and no Escape. It has the largest `z-index`, not a real top layer.
- A fixed box in a fixed box with `opacity`, a turn, a filter or a clip keeps the old order.
- `Intl.ListFormat` has English patterns only, as the rest of `Intl`.
- `using` declarations are not there.
- Windows was not tested.
