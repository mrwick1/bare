# CSS `:has()` and `item()` on mutation records (2026-12-23)

## Problem

The Teams calendar stayed blank in Bare. Two causes:

1. The Outlook calendar frame threw `removedNodes.item is not a function`. Bare gave `addedNodes` and `removedNodes` as plain arrays.
2. Teams collapses an empty pane with `.x:has([data-tid="iframe-container"]:empty):not(:has(...)) { height: 0 !important }`. Bare had no `:has()`, so it dropped the rule. The empty pane kept its full height and pushed the calendar frame below the window (y = 800 in a window of 800).

## Change

- `MutationRecord.addedNodes` and `removedNodes` use `wrap_coll`: snapshot arrays with `item()`.
- `:has()` with relative selectors (a space, `>`, `+`, `~` first). Each argument ends with a `Simple::Scope` compound of an anchor cell. The matcher sets the cell to the element and walks the elements below it (and after it for `+` and `~`). Specificity: the most specific argument.
- Restyle: `Scopes::has`. With `:has()` only in the subject compound, a change restyles each ancestor of the change (the element only). With `:has()` left of a combinator, or with `+` or `~` in it, a change restyles the whole page.
- `querySelector` budgets count the walk of `:has()`.

## Tests

- `crates/css/src/matching_has_tests.rs`: relative selectors, the Teams rule, specificity.
- `crates/bare/src/browser_css_has_tests.rs`: a change below restyles the element, for both restyle modes. With the ancestor restyle turned off, both tests fail.
- `crates/bare/src/browser_mutation_nodelist_tests.rs`: `item()` on both lists. It failed before the change.
- On arjun-e16, the Teams calendar frame is now at 68,48 with size 1212x752. Before, it was at 68,800.

## Cost

- A page with no `:has()` rule pays nothing new.
- A page with a subject `:has()` (Teams) restyles the ancestors of each change: about 30 to 50 elements for each change, each one the element only. Not measured.
- `:has()` matching walks the subtree of each candidate element. The rule index limits the candidates to elements with the class of the rule.
- No cost rows run.

## Not done

- `:has(:hover)` and the other user states inside `:has()` do not restyle the ancestors when the state moves.
- `:has()` inside `:has()` is valid here. Chrome drops the rule.
- Bare does not paint the content of a child frame yet (step 4 of `design-gmail-frames.md`). The calendar frame is in place but not drawn.
