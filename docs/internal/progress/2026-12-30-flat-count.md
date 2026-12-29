# The count before a layout does not walk the rows of a long list

Before each layout, `browser_geometry::walk` counts the visible nodes, the text and the fragments for the limits of a page. It kept the counts of subtrees of 64 nodes or more. The rows of a long list
are smaller, so a change of one text walked all of them: a third of the work of a frame on a page of 10,000 rows, and more than half of the work of a layout on 2,000 rows with 3 elements each.

## Design

The children past the first 32 of one parent have counts of their own too, also when they are small. The next walk takes the count of each row that did not change. The counts are found by the number
of the node in an array, not in a hash table.

Another design that we looked at: change the totals by the difference of the changed rows. The depth is a maximum and not a sum, so a row that goes away would need a new walk.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base d5abcf483, 3 runs each, instructions of the whole process with the load, spread below 1 M.
A text above the list changes in each of 200 frames, and the script reads a size.

| Page | Before | After |
|---|---:|---:|
| 2,000 rows with a link, a button and a field | 1,950 M | 1,289 M |
| 10,000 rows with a text and a `<b>` | 5,683 M | 4,056 M |
| 2,000 rows in 100 groups | 526 M | 523 M |
| 20 rows | 90 M | 89 M |

One frame costs 7.4 M before and 4.1 M after on the first page, and 22 M and 14 M on the second. The rest is the layout, which still looks at each row.

Cost rows of load, layout and style: 224 rows, mean -0.004%, none over the rule.

## Checks

- The random test of the kept counts (720 changes) passes: they equal a full walk after each change.
- A new test counts that all rows but the first 32 and the changed one are not walked.
