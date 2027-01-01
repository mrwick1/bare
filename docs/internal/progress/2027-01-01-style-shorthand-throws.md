# A style shorthand with no text for each longhand no longer throws

`el.style.setProperty` refused a shorthand when it could not write a text for each of its longhands: a `background` or a `mask` with two layers,
an `animation` list, a `border-radius` with `/`, `background-position: right 1px top 2px`. The page got a NotSupportedError. clerk.com set such
a value, and its React tree fell back to the error page ("Clerk | Error"). The same value in the `style` attribute was accepted.

Now the script gets the same declaration as the attribute. When a later write takes one longhand, the block keeps its source and the mask of the rest,
as it does for `var()`. A read of one longhand of such a value gives `""`.

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 1a5cfe4a0.

- clerk.com, `bare-mcp`, 5 visits before: the error page each time (1 link). 2 visits after: the page (67 links, 19 buttons). Chrome shows the page.
- `style_load shorthand 10`: 998.5 M -> 927.4 M instructions (-7.1%): a write no longer makes the texts of all longhands.
  13 style rows, glibc: mean -1.02%, none over the rule.
- Tests: 162 tests of style and computed style pass. The new tests fail without the change.

Not done: Chrome gives a text for each longhand of these values.
