# A query by tag, attribute or id asks an index of names

Base `75ed1d787`. Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Counts are `instructions:u`.

## Problem

`querySelectorAll('[data-x]')` read every node of the page at each call: 190 to 450 instructions for each element. Only a class had an index. Libraries such as Stimulus ask for an attribute again for each part of the page. The page of numpy on pypi.org has 53,000 nodes. It made 2,512 queries that read 26 million nodes.

## Design

The class index now also holds the tag names and the attribute names of each element. The rules are the same as before:

- It is made when the queries walked four times the nodes of the document.
- It is only a list of candidates. The matcher tests each one.
- New nodes at the end of the arena are read at the next look-up, so a new element costs nothing when it is made.
- A write tells the index only when the element gets an attribute that it did not have.

A query uses the rarest name of the last compound. When any compound needs a name or an id that no element has, the answer is empty with no walk. The id test uses the set of `may_have_name`, which exists on every page.

A list holds up to 4,096 elements (64 before). It is used when it has at most one element for 16 nodes. A list in the order of the slot numbers makes the test for a repeat a binary search. A list drops the elements that lost the name each time it doubles.

`pick` puts the hits in tree order. It now tests a small bit mask for each child before the hash look-ups.

## Numbers

A page of 5,000 rows (15,000 elements). M instructions for each query, 450 queries, with the build of the index in the number:

| Query | Before | After |
| --- | ---: | ---: |
| `[data-controller~="foo"]`, no hit | 3.236 | 0.060 |
| `[data-x]`, 10 hits | 3.241 | 0.206 |
| `input`, 10 hits | 2.850 | 0.201 |
| `.c7`, 100 hits | 4.452 | 0.392 |
| `input,select,textarea,button` | 6.692 | 0.249 |

- Five queries only: 3.240 before, 3.241 after. The index is not made.
- `a[href="#77"]` with 5,000 links: 3.40 before, 3.55 after (50 queries). The name is on too many elements, so the query still walks. The rest is the build.
- `*`: no change.

Real pages, single visits, M instructions:

| Page | Runs | Before | After |
| --- | ---: | --- | --- |
| pypi.org/project/numpy | 6 | 11,323 to 13,392 (median 12,486) | 8,578 to 9,988 (median 8,650) |
| hexdocs.pm Enum | 3 | 3,665 to 3,848 | 3,636 to 4,001 |

An earlier commit of this branch gave no change on cnn.com and on pypi.org/project/requests (3 runs each, inside the spread).

112 cost rows ran under glibc. None is over the rule. The mean is -0.65%.

## Checks

- 1,800 queries after random changes give the same elements as a `TreeWalker`.
- An element in the slot of a dead element is in the index with its own names only.

## Not measured

The jemalloc side of the rows, and test262 (no engine change).
