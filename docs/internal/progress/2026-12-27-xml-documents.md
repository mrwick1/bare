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
