# The width of an ASCII word takes one look at the face

Text in a web font or an installed font got its width through the general path: which face draws each letter, a new unit of text, then the tables of the face. A page that changes its width measures
all words again, so this path was most of a relayout.

## Design

- `web::ascii_width` asks once which face draws all of printable ASCII (`Registry::ascii`, which the chain already keeps). Then `FaceTables::ascii_width` adds the advances and the pairs of the
  bytes, with one lock. A word with another letter, a sequence that the tables cannot answer, or a face with `size-adjust` takes the old path.
- `web::after_space` uses the same answer for the letter after a space.

Another design: keep the tables of the face in `Pieces`. It was cheaper for this page (1,903 M), but the larger struct made 13 rows with built-in fonts 0.6 to 0.8% slower. A third: keep the widths
of the words of a text between two layouts. It takes memory for each text, and it is still open.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 05fe7f05c, 3 runs each, spread under 0.1%.

| Page | Before | After | Blood Browser v0.1.12 |
|---|---:|---:|---:|
| 300 paragraphs, 20 widths | 2,705 M | 2,215 M (-18%) | 859 M |
| 300 paragraphs, once | 318 M | 273 M (-14%) | 394 M |

On live pages the change is inside the spread between runs (4 runs each): the Rust `Vec` page 4,905 to 5,715 M before and 5,011 to 5,649 M after, a Wikipedia article 1,883 to 1,936 M and 1,852 to
1,956 M, www.theguardian.com 6,846 to 8,012 M and 6,465 to 7,212 M.

Cost rows: 96 rows of layout and text, mean -0.001% and +0.000%, none over the rule.

## Checks

- `word_width_tests.rs`: 4,000 random words for each of 4 fonts, with and without kerning. The short way gives the width of the long way.
- The captures of the three live pages have the same pixels on both builds.
