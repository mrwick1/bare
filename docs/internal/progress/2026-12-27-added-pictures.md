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
