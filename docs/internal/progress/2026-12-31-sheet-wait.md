# A page that waits for a stylesheet does not read its sheets again

A live page takes many turns while it waits for a stylesheet. At each turn, the style pass read the text of every `<style>` and `<link>` again to find what is missing. On web.dev, which has many shadow trees with their own sheets, this was 17% of the instructions of a load.

A pass that ends with downloads on their way now keeps what it saw: the state of the style sources and the list of the downloads. The next turn compares the two. It starts no pass when the sources are the same and no download has ended.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base: main 1af661508. 4 visits each, until the picture.

| Page | Before | After |
| --- | --- | --- |
| web.dev, with the heavy frame | 22,874-24,006 M (3 of 4 visits) | 22,219-22,616 M (4 of 4) |
| github.com/rust-lang/rust | 5,404-5,515 M | 5,360-5,434 M |
| MDN `display` | 5,171-5,765 M | 5,494-6,138 M |

web.dev loads one frame that sometimes runs 13,000 M more of script. The table compares only the visits with it. MDN changes between visits, and the ranges overlap. hypothesis: the high MDN visit is a late advertisement.

Cost rows (`loader_load`, `session_load`, `browser_load`, `resources_load`, `shadow_load`): 42 rows, none over the rule, mean -0.00%.

## Checks

374 tests of `bare` for sheets, loads, preloads and live pages pass. 3 of them are new (`browser_loader_feed_wait_tests.rs`): turns that wait start no pass, a sheet that comes in during the wait is supplied, and a link that is removed does not hold the page.
