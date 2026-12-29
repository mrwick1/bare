# A lazy picture that moves into the window loads

Date: 2026-12-29. Code: `images.rs` (`lazy_due`), `page.rs` (`tick`). Tests: `images_lazy_look_tests.rs`.

## Problem

Since #1594 a lazy picture waits until it is near the window. The page looked again only after a scroll, for a new lazy element, and
when it was idle after `load`. So a visible picture did not load in three cases, until the page scrolled:

- A script changed the layout and moved the picture into the window.
- The `load` event was late, for example because of a slow advertisement.
- The page always had a task that was due.

## Change

The page also looks when its render key changed, before `load`, and when it is busy. These looks are at least 250 ms apart, because
each one can cost a layout. A new lazy element or a scroll on an idle page still gets a look at once.

## Live sites

Machine: archMachine. Pictures in the window, 7 s after the open, with no scroll. One run each, main `2d61ef8e1` and this branch.

| Site | loaded before | loaded after |
| --- | --- | --- |
| flipkart.com | 3 of 40 | 39 of 39 |
| reddit.com | 1 of 8 | 8 of 8 |
| cnn.com/world | 0 of 4 | 4 of 4 |
| bbc.com | 2 of 4 | 2 of 2 |

## Cost

14 public sites, 3 runs each, 14 at once. The `load` time has a median ratio of 1.00 and a geometric mean of 1.01. CPU time has a
median ratio of 1.04 and a geometric mean of 1.10. Two sites, Stripe and BBC, make most of that, and their times vary a lot between
runs. These numbers are from before the look on busy pages. The cost matrix was not run.
