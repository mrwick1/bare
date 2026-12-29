# A lazy picture waits until it comes near the window

Date: 2026-12-29. Code: `crates/bare/src/images.rs` (`lazy_step`). Tests: `images_loading_tests.rs`, `crates/drive/tests/shot_lazy_tests.rs`.

## Problem

The page downloaded and decoded every `<img>` at once, also with `loading="lazy"`. A screenshot waited for all of them. On 30 public
sites, 292 lazy pictures were more than 1250 px below the window. They were 4.2 MiB of the 13 MiB of `<img>` pictures.

## Change

A lazy `<img>` waits in a list. The page looks at the boxes of a new frame, after a scroll, and when it is idle with a new lazy element.
A picture within 1250 px of the window loads, as in Chrome. `complete` is false until then. A picture in a `display: none` part or
outside the document waits. An element that stops being lazy loads at once. `data:` and `blob:` pictures do not wait.

A screenshot of the whole page, or of one element, first asks for the lazy pictures that it shows, and waits for them.

Same as before: pictures without `loading="lazy"`, CSS pictures and video posters.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of main `cf7803a8b` and of this branch on it.

A local page with 60 photos (1200 by 800, 215 KiB each), 50 ms for each reply. 5 runs, median (lowest to highest).

| Case                                | before                    | after                  |
| ----------------------------------- | ------------------------- | ---------------------- |
| lazy, open and screenshot, ms       | 875 (873 to 877)          | 193 (193 to 225)       |
| requests                            | 61                        | 6                      |
| KiB                                 | 12,916                    | 1,081                  |
| M instructions                      | 1,233 (1,218 to 1,245)    | 394 (393 to 395)       |
| peak memory, MiB                    | 118.7 (118.5 to 120.7)    | 55.4 (55.2 to 56.3)    |
| lazy, open only, M instructions     | 11 (11 to 11)             | 11 (11 to 11)          |
| not lazy, screenshot, ms            | 874 (873 to 880)          | 875 (873 to 877)       |
| not lazy, M instructions            | 1,219 (1,195 to 1,236)    | 1,219 (1,184 to 1,223) |

Public sites, open and screenshot, 3 runs by turns, median. The sites change between runs, so the times are a guide only.

| Site             | ms before to after | KiB before to after | requests       |
| ---------------- | ------------------ | ------------------- | -------------- |
| theguardian.com  | 3,777 to 2,059     | 1,695 to 857        | 193 to 92      |
| cloud.google.com | 3,567 to 2,414     | 9,893 to 2,522      | 109 to 69      |
| stripe.com       | 8,131 to 7,894     | 4,033 to 2,411      | 245 to 215     |
| bbc.com          | 6,150 to 6,594     | 3,743 to 2,536      | 227 to 158     |
| vercel.com       | 3,864 to 2,740     | 2,472 to 2,061      | 141 to 130     |
| wikipedia.org    | 1,521 to 1,254     | 506 to 472          | 36 to 29       |
| react.dev        | 1,230 to 988       | 1,089 to 835        | 71 to 61       |
| ikea.com         | 12,222 to 12,401   | 20,555 to 15,062    | 1,283 to 1,226 |
| Hacker News      | 1,315 to 1,319     | 9 to 9              | 6 to 6         |

The screenshots of these sites show the same, but for things that move and the length of the scroll bar on react.dev and
cloud.google.com: a far picture with no size takes no room until it loads.

Chrome compared on 11 small pages: 8 load the same pictures. In a carousel, a scroll box and a closed `<details>`, bare loads a few
more than Chrome.

The cost matrix was not run.
