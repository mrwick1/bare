# A click on a radio button does not restyle the page

A rule with a form pseudo-class (`:checked`, `:disabled`, `:default` and so on) can read other controls than the one that changed. When a radio button, an `option`, or the `type` of an `input` changed, `RuleSet::roots` gave up and the whole page was styled and laid out.
A page with `input:checked + label` paid this at each click on a radio button.

## Design

`RuleSet::form_roots` gives the other controls that can change:

- An `option` or `optgroup`: its `select` and what is in it.
- A radio button, or a control whose `type` changed: only `:default` and `:indeterminate` read the others (`Scopes::group`). With one of them in the rules, the roots are the radio buttons of the form (or of the tree when there is no form) and the buttons of the form.
  With none, which is the usual case, the control itself is enough.

`:indeterminate` of a radio button in a shadow tree with no form now looks for its group in its own tree, as the HTML Standard says. It looked in the document before.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Before: main 2061dcb7f. Both sides were built on the Mac. 3 runs, spread under 0.01%. M is a million instructions.

| | Before | After |
| --- | --- | --- |
| 4,000 rows, 8 radio buttons, a `select`: load, then 40 clicks with a read after each | 7,334 M | 598 M (12.3x) |
| Vercel, load and picture, the 3 and 3 of 5 runs in which the page took its short path | 6,111 to 6,150 M | 5,883 to 6,028 M (-3%) |

Tailwind, BBC, Wikipedia, docs.python and GitHub stay within their spread.

54 cost rows (`form_load`, `browser_load`, `style_load`, `sheets_load`, `query_load`): none is over the rule, mean +0.009%.

## Checks

- `restyle_form_tests.rs`: 40 random pages with forms, field sets, selects, shadow trees and all kinds of controls, 80 steps each. After each step the restyled page equals a full cascade, and no step needs one.
- `form_changes_restyle_like_a_full_cascade` passes, also with a form in a form.

## Not fixed

A radio button, a submit button or an `option` that joins or leaves the page can change `:indeterminate`, `:default` or `:checked` of others. The restyle does not follow that, before or after this change.
