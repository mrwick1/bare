# A new rule in a big sheet does not style the page again

Libraries that write CSS from a script (styled-components, Emotion) put their rules one by one in one `<style>` with `insertRule`. After each new rule the
browser took the whole sheet out of the rule set and put it in again. All rules of the sheet counted as changed. When they match more than half of the
elements, which is usual, the whole page was styled and laid out again.

Now a sheet that changed is a list of pieces, each some whole rules (`sheet_pieces.rs`). The pieces that stay the same keep their rules, and only the new
piece says which elements to style again.

- The first change of a sheet cuts it at the change and at about each 4 KB. This change still costs as much as before.
- A sheet with more than 512 pieces becomes one piece again.
- The cuts are only between two rules at the top of the sheet. An open block, string or comment at the end of the old text is not cut from what follows.
- The walk that looks for the elements of the changed rules keeps no filter of the ancestors when no changed rule reads an ancestor.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs each. Local pages with 2,000 rows, 3 seconds, about 180 frames, one size read in each frame.

| What a frame does | instructions before | after | whole cascades |
|---|---|---|---|
| a rule in the middle of a sheet with 300 rules, its class on one row (like styled-components) | 9,743, 9,743, 9,742 M | 1,061, 1,061, 1,061 M | 182 to 2 |
| a rule at the end of a small sheet | 5,489, 5,489, 5,489 M | 897, 964, 964 M | 62 to 1 |
| a new text for a small sheet | 1,656, 1,656, 1,656 M | 1,305, 1,305, 1,305 M | 3 to 3 |

Peak memory of the first page: 28.4 to 28.8 MiB before, 28.2 to 28.5 MiB after.

Cost rows (`cssom_load`, `style_load`, `shadow_load`, `geometry_load`, `preload_load`, `browser_load`, `bare-stress`, 230 rows): the largest growth is 0.28%
(`style_load churn 10`). No row is over the rule.

## Checks

- `sheet_pieces_tests.rs`: random edits of random good and broken texts. The rules of the pieces are always the rules of the sheet. One run of 20,000 rounds passed.
- `browser_sheet_growth_tests.rs`: random new rules, classes and elements give the same styles as a new page with the same document.
- One load and one screenshot of 12 real sites, among them styled-components.com, emotion.sh and mui.com. No new difference in pixels, but reddit.com and
  cdnjs.com change by themselves between two runs of the old build.
