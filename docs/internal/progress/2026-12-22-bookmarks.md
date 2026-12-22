# Profile step 5: bookmarks

Design: [design-profile-daily.md](../design-profile-daily.md), part 3. Tracker: [daily-browser.md](../daily-browser.md), M3.

## Change

- `bookmarks.bin` in the profile: the URL and the title of each bookmark, with a magic and a CRC like the other profile files. A missing or damaged file gives no bookmarks. The shell writes the file at each change.
- Ctrl+D, or a click on the star at the right end of the address field, adds the current page or removes it. Only `http` and `https` pages can be bookmarks.
- The star is filled in blue when the page is a bookmark, and an outline otherwise.
- The suggestions of the address bar show the matching bookmarks first, then the history without them, 8 rows at most.

## Tests

`crates/bare/src/shell_bookmark_tests.rs`: the file round trip and a damaged file, Ctrl+D on and off across two windows of one profile, a click on the star, and a bookmark that was never visited above a page with 4 visits. They did not build before the change. `t` passes.

## Check

Real window (nested Hyprland, scale 1, release build): Ctrl+D on page c filled the star. Page a was then opened twice, and the window was closed. A new `bare --window` of the same profile, Ctrl+L, then `page`, listed Page c (the bookmark, 1 visit) above Page a (2 visits).

## Cost

The bookmarks stay in memory as a list. The search of the bookmarks is a scan, once per changed bar text. The star costs two polygon fills per band draw. `cost_rows.txt` has no row of the shell or the profile.

## Not tested

- A list of thousands of bookmarks: the scan and the full rewrite of the file at each change are estimates.
