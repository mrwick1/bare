# Design: partial restyle on pages with `:has()`

Status: the owner approved it on 2026-12-26. Option 1 is built (`crates/css/src/has_names.rs`). Option 2 is built too (`crates/css/src/has_answers.rs`): see `progress/2026-12-29-has-answers.md`.

## The problem

Package C1 of `plan-best-of-both.md` measured who forces style and layout on live sites (`BARE_FORCE_STATS=1`, 12 s after the start, one run each, this PC, 2026-12-26). The share is of all user instructions of the process. The totals come from a second run, so a share can be off by some points.

| Site | Total | Full style computes | Share of style computes | Layouts | Share of layout |
| --- | --- | --- | --- | --- | --- |
| Stripe | 34,155 M | 121 | 46% | 84 | 6% |
| GitHub (a repository) | 9,866 M | 21 | 31% | 22 | 9% |
| MDN | 2,803 M | 7 | 72% | 8 | 9% |
| YouTube (a video) | 32,691 M | 193 | 17% | 206 | 5% |
| Wikipedia (an article) | 2,291 M | 5 | 14% | 7 | 8% |
| Reddit | 13,648 M | 6 | 2% | 7 | 2% |
| BBC | 20,528 M | 6 | under 1% | 19 | 2% |

Bare has a restyle of only the changed part (`RuleSet::restyle`), but it runs almost never on these sites. Temporary logging gave the reason. `RuleSet::roots` returns `false` when any rule of the page uses `:has()` in a place other than the last compound (`cascade.rs`, `sc.has != Scope::Own`). Then the whole page is styled again.

| Site | Full computes | Only because of `:has()` |
| --- | --- | --- |
| Stripe | 127 | 124 |
| YouTube | 51 | 48 |
| GitHub | 21 | 17 |
| Reddit | 43 | 26 |

The counts are from another load, so they differ from the first table. On MDN the page gets new rules or a first compute instead (1 of 6 comes from `:has()`): this design does not help there.

This also explains GitHub and Stripe in the comparison with Blood.

Even an image that finished loading makes a full compute, though no selector can read it.

## Today

`Scopes::has` is one value for all rules. One rule such as `body:has(dialog[open]) main` turns off the partial restyle for each change of the page. A change costs O(elements x candidate rules).

## How engines do it

These points are from memory and not checked against the sources (to verify before the build).

- Chrome keeps the classes, ids, attributes and tags that occur inside `:has()`. A change that names none of them is ignored. It also marks elements that a `:has()` test passed over, and walks up from the change only through marked elements.
- WebKit tests the `:has()` argument before and after the change, and invalidates only when the answer moved.

## Options

### 1. Filter by name (proposed, step 1)

Keep the set of names that occur inside `:has()` arguments: classes, ids, attributes, tags and states, in the style of `Reach`. A change matters for `:has()` only when it touches one of them:

- An attribute, class or state change: when its name is in the set.
- A linked or unlinked node: when an element in the subtree has a class, id, attribute or tag of the set. An argument with a structural pseudo-class, `*` or `:not()` makes every link count.
- An image: never.

Time: O(1) for each attribute change, O(size of the linked subtree) for a link. Memory: one small set for each rule set, none for each element. Risk: a name that the set misses gives a stale style and no error.

### 2. Test the anchors (proposed, step 2)

When the change matters: walk from the change to the root. For each ancestor (and its earlier siblings, for `+` and `~`), find the `:has()` compounds whose other parts match the element. Restyle the subtree of that element only when the answer of `:has()` moved. For this, keep one bit for each pair of an anchor and an argument that a style pass tested.

Time: O(depth x arguments) for each change. Memory: the bits exist only for elements that the other parts match, so a few hundred bytes for a page (estimate).

### 3. Keep the full compute, and make it cheaper

It lowers the cost of each compute and keeps the needless ones. Rejected as a first step: it is the larger work and leaves the kind of work in place.

## Proposal

Build 1, measure again, then build 2 only when more than 10% of the instructions on Stripe or YouTube still go to full computes because of `:has()`.

Upper bound of the gain: 45% of the instructions on Stripe, 25% on GitHub, 16% on YouTube. The real gain is lower, because each partial restyle has a cost.

## Checks

- Random pages with random `:has()` rules and random edits: each partial restyle must equal a full compute. This is the guard against a missed name.
- `browser_computed` and cascade tests. The `:has()` invalidation tests of WPT are in the pinned set (`css/selectors/invalidation`).
- Cost rows of the style groups: no row over +0.5%.
- The table above again.

## Effect on C2 (kept layouts for script reads)

C2 needs the list of elements whose style changed. A full compute has no such list. So C2 can save nothing on these sites before this design is built. Layout takes 2% to 9%, and its reuse rate is not known. Proposal: build this first, then decide on C2.
