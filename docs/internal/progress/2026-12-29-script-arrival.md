# An added script runs when it is in

Date: 2026-12-29. Code: `crates/bare/src/browser_loader.rs` (`Scripts::next_external`). Tests: `page_live_script_order_tests.rs`.

## Problem

The scripts that a page adds (`document.createElement('script')`) ran in the order of insertion. Every script waited for the download of
all scripts before it. One slow tag script held the application of the page. In Chrome such a script is `async`: it runs when it is in.

A module script that a page adds was downloaded twice. The early download had the key of a classic script, so nothing took it. The page
thread then made the second download, and the page stood still for it.

## Change

The loader runs the first script of the queue that is in. Scripts with `async = false` keep the order of insertion, as in Chrome.
A module script uses the key of a module. A turn no longer makes the key of each script that is on its way.

Not done: `async` on a new script element still reads false when no script set it. `setAttribute('async')` and then `removeAttribute`
gives an ordered script in Chrome and an async one here.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of main `885a9868c` and of this branch on it.

A local page adds a tag script and then its application (30 ms). Time from `open` until the text of the application shows. The driver looks
every 100 ms. 5 runs, median (lowest to highest).

| Case                                   | before                 | after                  |
| -------------------------------------- | ---------------------- | ---------------------- |
| tag of 1 s, ms                         | 1,005 (1,004 to 1,005) | 104 (103 to 125)       |
| tag of 1 s, M instructions             | 13.6 (13.5 to 13.6)    | 10.9 (10.9 to 10.9)    |
| tag of 300 ms, ms                      | 404 (404 to 404)       | 104 (103 to 104)       |
| tag of 300 ms, app is a module, ms     | 335 (335 to 404)       | 103 (103 to 104)       |
| the same, requests                     | 4                      | 2                      |
| no tag, ms                             | 104 (103 to 104)       | 103 (103 to 104)       |
| no tag, M instructions                 | 9.00 (9.00 to 9.00)    | 8.95 (8.95 to 8.95)    |
| 100 quick scripts, all run, ms         | 608 (608 to 609)       | 608 (608 to 609)       |
| the same, M instructions               | 99.7 (95.6 to 103.2)   | 53.3 (51.0 to 57.2)    |
| the same, `async = false`, M instr.    | 99.7 (98.1 to 100.8)   | 41.4 (41.0 to 41.7)    |

A slow script of 2 s and then two quick ones: the quick ones ran at 2,001 ms before, and now at 32 ms (Chrome: 38 ms).

Public sites, open and screenshot, 3 runs by turns: bbc.com, theguardian.com, ikea.com, vercel.com, stripe.com, react.dev and Hacker
News take the same time as before and look the same, apart from moving parts. A screenshot waits for all the scripts, so it gains
nothing. An agent that waits for a text or a button gains.

The cost matrix was not run.
