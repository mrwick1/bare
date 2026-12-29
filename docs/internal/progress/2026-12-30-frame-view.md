# The layout of an iframe is kept between two looks of a driver

A driver reads and acts on an iframe through a `Page` that wraps the child for one call (`Page::in_frame`). The wrapper kept nothing. So each click, each key, each `find` and each try of a wait in
an iframe computed the styles and the layout of the whole child page again: 100 M instructions for a child page of 2,000 rows.

## Design

`in_frame` now keeps the frame of the child (`View`: the styles, the layout and their render key) in the page around it. The next wrapper starts with it. `frame_now` compares the render key, and
updates the frame for the changes that the document logged, as it does for the top page.

- A view is for one document in one frame slot. A new document in the iframe drops it, and a new document in the top page drops all.
- A page keeps at most 4 views, because a view is as big as the layout of its page. The oldest one goes.
- The views of nested iframes are in the view of the page around them.

Another design that we looked at: keep the whole wrapper. It has the state of a window (pointer, text fields, pictures, the display list), and all of it would have to follow the child between the calls.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base d5abcf483, 3 runs each, instructions of the whole process. The child page has 2,000 rows with a link,
a button and a field.

| Work in the iframe | Before | After |
|---|---:|---:|
| 10 clicks and 10 typed keys | 4,379 M | 421 M |
| A wait of 3 s on a text, page idle | 18,869 to 23,836 M in 187 to 236 tries | 599 M in 1,001 tries |
| The same, one text of the page changes every 2 ms | 19,006 to 32,599 M in 169 to 289 tries | 4,039 M in 1,001 tries |

The runs after are the same within 1 M. The numbers contain the load of the page. A try costs 100 M before, and at most 0.6 M after on an idle page.

A page with no iframe does no other work: `in_frame` is the only code that changed.

## Checks

- `page_frame_view_tests.rs`: 600 random changes in 6 iframes (texts, classes, sheets, shadow trees, new nodes, other sizes of the iframe). After each one, the fragments must equal the ones of a new layout.
- A look at an iframe that did not change makes no layout. A new document in the iframe gets a new one.
- 543 page, frame, font and picture tests of `bare` and 280 tests of `bare-drive` pass. 374 tests of `bare-mcp` pass. `all_tools_fit_the_total_text_budget` fails, as it does on main.
- After these runs, one commit was added: a frame in a frame keeps its layout too. The four frame view tests ran again after it.
