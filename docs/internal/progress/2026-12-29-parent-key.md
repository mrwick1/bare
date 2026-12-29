# A rule for a child is found by its parent

Two kinds of rules were tested on far too many elements:

- `.box > *`. The rule has no id, class or tag for the element itself, so it was in the list that every element reads. The filter of the ancestors
  did not help below the box: all elements in the box have it above them. cnn.com has about 100 such rules, and each one was tested on each element
  of its zone.
- `:lang(de) .x`. The first part is true for an element when the nearest `lang` above it matches. The matcher asked this at each ancestor, and each
  answer walked up again. The work was the square of the depth. notion.com has such rules for most of its text.

Now:

- A large list of rules keeps the ones with `parent > element` under an id, a class or the tag of the parent. An element reads the rules of its own
  parent only.
- When the first part of a selector is only `:lang()` or `:dir()` and a descendant follows, the rule tests the attribute of each ancestor itself. This is one
  walk up.

The matched rules are the same.

## Numbers

One load and one screenshot, 2 runs each. Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Instructions of a whole cascade for each
element:

| Site | before | after |
|---|---|---|
| notion.com | 184.2, 185.1 k | 110.3, 112.8 k |
| cnn.com | 114.9, 115.1 k | 109.6, 109.7 k |
| stripe.com | 60.1, 60.1 k | 58.0, 57.8 k |
| theverge.com | 54.5, 54.5 k | 54.1, 52.9 k |
| nytimes.com | 77.7, 76.9 k | 78.1, 76.8 k |
| github.com | 146.3, 146.3 k | 147.1, 149.4 k |

The load of notion.com took 37.6 and 39.8 G instructions before, and 29.9 and 32.8 G after.

Pictures of 10 sites with both builds: 7 are equal in every pixel (notion.com, cnn.com, theverge.com, github.com, bbc.com, Wikipedia in English and in
Arabic). nytimes.com shows one of three pictures, and both builds gave all three in 7 shots. stripe.com and booking.com differ as two runs of the old
build do.

Cost rows (`geometry_load`, `shadow_load`, `cssom_load` and `bare-stress`, 200 rows): all within 0.24% of main 888880c15. The largest growth is 0.06%.
No row is over the rule.

## Tests

`parent_key_tests.rs`: only the children of a grid test its rules, and they get the right style; `:lang()` above an element gives the same elements as
the slow form for 8 selectors; a new `lang` restyles what is below. `index_tests.rs` compares random sheets with `>` for each way to split a list.
