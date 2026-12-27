# `DOMParser` reads XML as XML

2026-12-27. Branch `feat/xml-parser`.

## What changed

Before, `new DOMParser().parseFromString(text, 'application/xml')` used the HTML parser. The names of elements lost their upper case, `<link>` had no content, `CDATA` was a comment, and a self-closed element stayed open. The news list of crates.io reads an Atom feed this way, so it was empty.

- `crates/html/src/xml.rs` is a new parser for `text/xml`, `application/xml`, `application/xhtml+xml` and `image/svg+xml`. Its cost is linear in the length of the text.
- An element keeps its namespace, prefix and the case of its name. `namespaceURI`, `getElementsByTagNameNS` and `isEqualNode` read them.
- Text that is not correct XML gives a document with a `parsererror` element, as in Chrome.
- `:root` and `:scope` match in a document that a script made. Before, they matched only in the document of the page.

## Limits

`contentType`, the case of `nodeName` of an HTML element in an XML document, the contents of a `<template>`, and the namespace of an attribute other than `xml`, `xmlns` and `xlink` are not as in Chrome.

## Cost

Instructions, base `7cd6d57b`, 38 rows of `browser_load`, `cssom_load` and `style_load`, one machine, one run for each row. The mean change is +0.04% under glibc.

- The first version made `browser_load lookup` 7.8% to 8.6% slower. The compiler no longer put `simple_matches` in the loop of `compound_matches`. The attribute `inline(always)` and a cold function for `:root` and `:scope` removed this.
- Over the rule: `browser_load canvasidle 10`, +0.60% under glibc and +0.56% under jemalloc. Hypothesis: the place of the code in the binary, because the row uses no code of this change.
