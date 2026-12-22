# Fix: a paste after Ctrl+L replaces the URL

Tracker: [daily-browser.md](../daily-browser.md). Bug filed: "Ctrl+L then Ctrl+V appends the paste to the old URL instead of replacing it".

## Cause

After Ctrl+L, the URL is selected (`Keys.fresh`). The first key cleared `fresh`, also Ctrl+V. The paste then went in after the old URL.

## Change

Ctrl+V keeps `fresh`. `insert_text` clears the line when `fresh` is set, so the paste replaces the URL. A paste after an edit still goes in at the caret.

## Tests

`shell_address_paste_tests.rs`: a paste after Ctrl+L replaces the URL (failed before the fix); a paste after End goes in at the caret. `t` passes.

## Cost

No cost row covers the address bar.
