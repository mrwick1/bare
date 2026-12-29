# A restyle compares each pair of styles once

After a restyle the browser asks for each changed element what the change needs: a new layout, a new paint or nothing. It compared the old and the new
style of each element. When a script sets a custom property on `<html>`, all elements change, but they share a few styles. So the same few pairs were
compared thousands of times.

Now `Styles::changes_of` keeps the answers of the last pairs in a table of 64 places. An element with a pair that is in the table takes the answer.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs each. A local page with 2,000 rows, 3 seconds, about 180 frames.

| What a frame does | before | after |
|---|---|---|
| sets `--p` on `<html>` and reads a size | 5,985, 5,985, 5,985 M | 1,750, 1,631, 1,631 M |
| toggles a class on `<body>` | 1,552 M | 1,552 M |
| toggles a class on one row | 305 M | 305 M |

A frame with the custom property costs 7.8 M instructions and not 32 M.

Cost rows (`style_load`, `browser_load`, `geometry_load`, `observer_load`, `scheduler_load`, `scroll_load`, 39 rows): no row is over the rule.

## Checks

- `style_pairs_tests.rs` compares the answers with those of `change_of` for each element.
- One load and one screenshot of theguardian.com, react.dev, notion.com, tailwindcss.com, vercel.com and bbc.com: no pixel differs. linear.app differs in 16
  pixels and github.com in 135. Two runs of the old build differ by the same numbers.
