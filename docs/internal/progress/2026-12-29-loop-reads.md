# A loop that reads the tree does not build the same list again

Two reads in a loop cost work that grew with the page.

- `parent.children`, `childNodes`, `rows`, `cells` and `tBodies` built their list again after any change of an attribute. A loop such as
  `for (const c of list.children) c.classList.toggle("on")` built the whole list for each child. These lists read the tree and not the attributes, so now
  only a change of the tree makes a new one (`Document::tree_revision`). The lists of a form still read the attributes.
- `offsetTop` and `offsetLeft` looked through all the boxes of the page for the first box of the element. They now use the index of the layout.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs each. Local pages with 2,000 rows, 3 seconds.

| Page | before | after |
|---|---|---|
| one read of `offsetTop` of each row, in each frame | 4,068, 4,068, 4,064 M for 61 frames | 1,743, 1,630, 1,633 M for 63 frames |
| a class toggle on each of `list.children`, in each frame | 16,143, 16,148, 16,145 M for 91 frames | 7,672, 7,672, 7,672 M for 181 frames |
| one read of `offsetTop` after a change, in each frame | 1,417, 1,411, 1,411 M | 1,457, 1,457, 1,457 M |

The last row pays for the index: 0.2 M instructions a frame more, once for each layout. With the second read the index is the cheaper way.

Cost rows (`dom_load`, `cssom_load`, `geometry_load`, `browser_load`, `nodelist_load`, `select`, `query`, `bare-stress`, 226 rows): one row is over the rule,
`nodelist_load scan 10` with +0.51% (glibc) and +0.53% (jemalloc). It reads one `getElementsByName` list 10,000 times. Each read now asks first which kind of
list it is. Not measured at `codegen-units=1`.

## Checks

- `browser_nodelist_tree_tests.rs`: random changes of the tree and of attributes. Each list is the same as a walk of the tree.
- One load and one screenshot of 8 real sites. No new difference in pixels.
