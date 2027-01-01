# The layout shift step does not hash every box

A page with a `PerformanceObserver` for `layout-shift` or `largest-contentful-paint` runs one step for each frame that changed something. Most
analytics scripts do this. Each step put every box of the page in hash maps, collected all the nodes that paint, and walked up to the root twice
for each text. Most steps move nothing: on redis.io 215 of 250 steps had the same boxes as the step before.

Now:

- The rectangles are in a list, with the place of each node in an array. Two sets of buffers are used in turn.
- What paints is looked for only when a box moved 3px or more.
- A text whose block was reported is skipped: an element is a candidate once.
- The next text of the same parent uses the same scroll offset.
- The maps of the scroll containers and of the sticky boxes use the fast hash.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Instructions of user code.

| Case | Before | After | Change |
|---|---|---|---|
| 500 rows, 200 frames with one moving box, `bare-drive`, 3 runs (spread 0.03%) | 1,355.6 M | 548.8 M | -59.5% |
| redis.io: CPU of open, screenshot, scroll and 4 s idle, 3 runs | 1,804 to 1,846 ms | 1,646 to 1,684 ms | about -9% |

airbnb.com: the runs differ by 30% from each other, so no claim.

Share of the step in all the work of open, snapshot, screenshot and scroll before: redis.io 12.7%, airbnb.com 12.6%, supabase.com 7.8%,
figma.com 4.5%. 11 cost rows (scroll, overflow, sticky): mean -0.009%, none over the rule.

## Check

A build with both versions ran them side by side on 69 live sites with tracking always on: 5,431 steps, 544 with a shift, no difference.
Not checked: pages in Chrome again (the old answers were compared with Chrome before).
