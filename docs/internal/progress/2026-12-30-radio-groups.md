# A radio button finds its group without a walk of the page

`radio.checked = true` unchecks the other radios of the group. To find them, the browser walked the whole tree for each write. A long form (a survey, a table with two
radios in each row) that sets its state from script cost radios x nodes.

Now the page keeps the `input` elements by `name`. The list is right for one `name_revision` of the document, which each change of the tree or of a `name` moves.
A radio that is unchecked already is also not written to the control state again.

Other designs: a live group set on each radio, as Chrome has. It needs a hook on insert, removal, `name`, `type` and `form` changes.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base f996d9430. Instructions of the whole load, 3 runs, the same to 1 M.

| Page | before | after | the page with no write |
|---|---|---|---|
| 2,000 groups of 2, check each radio | 13,145 M | 82 M | 57 M |
| 1 group of 500, check each radio | 357 M | 245 M | 16 M |
| 1 group of 4,000, check each radio (1 run, without the page) | 21,833 M | 14,637 M | |

One very large group is still radios x radios: each write looks at the form of each member.

Cost rows against f996d9430 (`form_load`, `focus_load`, `platform_load`, 20 rows, glibc): the largest change is +0.044%, the mean is -0.019%. No row is over the rule.

## Checks

- `browser_radio_group_tests.rs`: the group after a change of `name`, `type`, `form`, the place in the tree, a new radio, a removed radio; 2,000 groups.
- 113 tests `radio form` of `bare`.
- Not tested: a page that changes the tree between each write. It walks for each write, as before.
