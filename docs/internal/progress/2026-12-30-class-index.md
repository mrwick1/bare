# A query for a rare or an absent class does not walk the page

`querySelector('.item-7')`, `querySelectorAll('.selected')` and `getElementsByClassName('x')` walked the tree until the hit, or to the end when the class is
not there. A script that does this once for each row of a list costs rows x nodes.

Now the document keeps an index from the hash of a class name to the elements that may have it (`crates/html/src/dom/classes.rs`). A query walks 32 nodes first.
Then it takes the candidates of the index, checks each one with the normal matcher, and puts them in tree order.

- The document makes the index only after the queries for a class walked 4 times its nodes. A page that does not do this pays no memory.
- A write of `class` puts the element in a list. The next query reads that list. Nothing is hooked on insert, remove or move, because each candidate is checked.
- A name on more than 64 elements is not kept. A query for it walks, as before. The first hit of such a name is near in most pages.

Other designs: a live index with exact sets (each insert, removal and move of a subtree pays), or a filter that only answers "absent" (does not help the lookup of
one row).

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base f996d9430. Instructions of the whole load, 3 runs, the same to 1 M.

| Page | before | after |
|---|---|---|
| 4,000 rows, `querySelector('.item-i')` for each | 26,956 M | 257 M |
| 500 rows, the same | 936 M | 48 M |

The empty pages cost 55 M and 16 M.

Cost rows against f996d9430 (`browser_load`, `platform_load`, `nodelist_load`, `attr_load`, `fragment_load`, `dataset_load`, 52 rows): the mean change is -0.378% (glibc).
`browser_load lookup` is -10.3% and -12.2%. Two rows are over the rule: `platform_load query 1` +1.83% / +1.19% and `query 10` +1.33% / +1.13% (glibc / jemalloc). This row walks
past 32 nodes for classes on many elements, so it asks the index and then walks.

## Checks

- `browser_class_index_tests.rs`: 1,600 queries after random changes (class writes, clones, `innerHTML`, moves, detached trees) give what a plain walk gives.
- The tests `class_index query class select platform` of `bare` and all of `bare-html`.
- Not tested: a gain on a real site.
