# A style with many variables is read without a walk for each one

Theme code writes its variables on the root element: `e.style.setProperty("--a1", v)` some hundred times. After each write the `style` attribute was read
again. For each declaration, the reader walked all earlier ones to drop an older value of the same property. So one write cost the square of the
number of variables, and the whole job cost the cube.

The reader now keeps a set of the names that it saw (for a block of more than 16 declarations). A new name needs no walk. The last long block is also kept
after a write, so the next write does not read its text again. One long block is kept per document.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 2b3f5bdb6 (the commits up to a79861573 change only `crates/drive`). 3 runs, spread below
0.1%. Instructions of the whole run, with the page load.

| New variables on one element | before | after |
|---|---|---|
| 500 | 1,740 M | 64 M |
| 4,000 | 37,713 M | 3,951 M |

Cost rows, base a79861573 (`cssom_load`, `style_load`, `attr_load`, 22 rows): none is over the rule. The mean is 0.13% lower.

## Checks

- New test: random blocks (shorthands, `!important`, doubles, variables) give the same block as the old walk.
- 143 `style` tests of `bare` pass (4 ignored).
- Not tested: a real site. The text of the attribute is still written whole at each write.
