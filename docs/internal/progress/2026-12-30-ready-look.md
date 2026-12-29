# The look at a loading page reads the tree, not a script

An `open` and a `shot` wait until the page shows something. They look at the page after each task and at least each 5 ms. Each look ran a script in the page to collect the text of the body,
and one more for the title. A page that shows only empty boxes until its data comes (a placeholder, a spinner) made the script walk all its nodes each time.

The wait only asks if the text is empty. The text and the title are for the report of an error status.

Now a native walk reads the tree and stops at the first word, control or picture. For an error status it reads about 200 characters, as before.

Other designs: keep the answer until the document changes (an animation changes it at each frame, so the walk would stay), or make the script faster (it still compiles and runs in the page).

Two small differences: the text in a closed shadow tree counts as content, and a page that changed `String.prototype.trim` or `RegExp.prototype.test` cannot change the answer.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 6bfdbf4ba. Instructions of a whole run (`open`, `shot`). The local page has empty boxes and a timer that runs 1,000 times
before the text comes. 3 runs each, spread below 1%.

| Local page | before | after |
|---|---|---|
| 1,000 empty boxes | 71,515 M | 614 M |
| 100 empty boxes | 8,160 M | 192 M |
| No boxes | 1,071 M | 140 M |
| Text at once, no timer | 52.6 M | 51.1 M |

| Real site, G instructions, median (lowest to highest) | runs each | before | after |
|---|---|---|---|
| www.notion.com | 4 | 18.7 (15.0 to 19.0) | 13.3 (13.1 to 13.7) |
| www.theguardian.com | 4 | 8.8 (8.4 to 8.8) | 8.0 (7.9 to 8.1) |
| github.com repository | 4 | 7.3 (7.2 to 7.8) | 7.4 (7.3 to 7.4) |
| stripe.com | 4 | 19.1 (18.7 to 19.3) | 19.0 (18.5 to 19.7) |
| linear.app | 9 | 13.5 (12.9 to 15.0) | 14.1 (12.4 to 14.4) |

www.reddit.com gives two kinds of load on both builds (15 to 18 G, and 30 to 33 G), so 4 runs show nothing. linear.app does more or less work from run to run on both builds.

The cost rows run no `open` of the driver, and only `crates/drive` changed. So we did not run them.

## Checks

- `run_body_text_tests.rs`: on 200 pages made of random parts, the answer is the one of the old script. A long text is cut.
- All tests of `bare-drive`, and the tests of the `bare-mcp` server about `open` and a page that is not ready.
