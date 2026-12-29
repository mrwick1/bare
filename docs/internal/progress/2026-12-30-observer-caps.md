# A page can have more than 1,024 observers

The page stopped for good at the 1,025th `matchMedia` list, `MutationObserver`, `ResizeObserver` or `IntersectionObserver`. Objects that the script no longer
held counted too until the next collection. A table with one observer or one media query in each row can reach this. Chrome has no such limit.

The four caps are 65,536 now, and so is the cap of the observations of one page (4,096 before).

## Checks

- `browser_observer_caps_tests.rs`: 5,000 of each in one script. On main it stops with `Limit(Host("media-lists"))`.
- 116 tests of `bare` about observers, mutations, resizes, intersections and media queries passed.

Not tested: a real site with this many observers, and the memory of 65,536 of them.
