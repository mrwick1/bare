# Pictures that a script adds

Branch `fix/added-pictures`.

## What changed

- An `<img>` that a script makes or adds loads its picture. Before, Bare loaded only the pictures of the parsed page and of an `<img>` whose `src` a script changed. A picture that is not in the document loads too, as in Chrome.
- One URL is one download and one bitmap in a document. The queue in `images.rs` is keyed by the URL. A second element with the same URL gets the same bitmap.
- A bitmap counts against the picture limit only while an element or the page holds it (`Pixels::counted`).
- `Intl.NumberFormat` with `notation: "compact"` groups by the steps of the locale: `en-IN` and `en-GB` have other steps and units than `en-US`.

## Why

stripe.com adds the pictures of its hero area by script. Its page was 28% different from Chrome (30-page run `e11`).

## Not done

- A removed `<img>` that a script still holds keeps its bitmap.
- `loading=lazy` loads by the old rule.
- A script that sets only `srcset` starts no load.

## Cost

Instructions, base `7cd6d57b`, 22 rows of `browser_load` and `fragment_load`, one machine, one run for each row. The `loader_load` and `web_apis_load clone` rows did not run: the base has no such cases.

- Rows over the rule under both allocators:

| Row | glibc | jemalloc |
| --- | --- | --- |
| `fragment_load parse 1` | +3.30% | +2.90% |
| `fragment_load parse 10` | +3.01% | +2.91% |
| `fragment_load replace 1` | +0.71% | +0.58% |
| `fragment_load replace 10` | +0.99% | +0.95% |

- Each paragraph of the `parse` fragment has an `<img>`. Before, these pictures did not load. Now each one puts a request in the queue. This is the cost of the feature.
- The first version was 9.5% to 13.9% slower on `parse`. It searched the list of waiting pictures for each new picture. A new picture cannot be in that list, so the search is gone.
- `browser_load lookup` was 7.8% to 8.6% slower in this run. That comes from main (`simple_matches` out of line). PR #1504 fixes it.
