# A page with `::part()` rules is not restyled whole after each change

One `::part()` rule in a page outside its shadow trees turned the small restyle off. Each change of a class or an attribute then computed the style of the whole page again. vercel.com, reddit.com and
github.com have such rules.

Now `::part()` rules take part in the small restyle. When a changed element can change which `::part()` rules match, the restyle also starts at the parts of the hosts below it. All other changes
cost the same as on a page without such rules. Removal of a sheet with `::part()` still computes the whole page.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base bb6899bb7, instructions, 3 runs each.

| Case | before | after |
|---|---|---|
| Local page: 2,000 rows, one `::part()` rule, one class change and one read in each of 60 frames, whole run | 607 M | 64 M |
| The same page without the rule | 64 M | 64 M |
| vercel.com load, style of changes (whole computations) | 4,214 to 5,118 M (30 to 37) | 1,173 to 1,273 M (7) |
| vercel.com load, all style and layout | 5,598 to 6,687 M | 2,255 to 2,803 M |
| www.reddit.com load, style of changes | 2,522 to 2,765 M (55 to 62) | 605 to 1,055 M (12 to 18) |
| www.reddit.com load, all style and layout | 7,918 to 8,788 M | 4,845 to 6,930 M |
| github.com load, style of changes | 1,325 to 1,492 M (4) | 1,324 to 2,195 M (4 to 8) |

github.com gives different pages from load to load: a build without this change also had 8 whole computations in one of its 3 runs. No gain is claimed there.

Cost rows: 224 rows (styles, sheets, shadow trees, browser load, bare-stress), base bb6899bb7, glibc. Mean change -0.002%, no row over the rule.

## Checks

- `restyle_part_tests.rs`: random changes give the same styles as a computation of the whole page. 300 more random rounds ran once by hand.
- 469 tests of `bare-css` passed. Two changes that break the fix on purpose each made a test fail.
- Screenshots of ten sites, 5 loads for each build: cnn.com, linear.app, a Wikipedia page and developer.mozilla.org are always the same. vercel.com, github.com, notion.com and theguardian.com have two
  or more versions of the page, and main shows them too. www.reddit.com and stripe.com are different at each load, also on main, so they prove nothing.
