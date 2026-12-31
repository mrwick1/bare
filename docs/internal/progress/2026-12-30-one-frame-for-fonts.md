# A page with many web fonts is laid out once for all of them

A driver waits for the fonts of a page before a picture. While it waited, `Page::images_pending` made a new frame after each font that arrived. Each frame lays the whole page out again, because a font changes the
width of text. The Rust docs load 6 fonts, so the page got 6 full layouts, and only the last one was drawn.

## Design

`images_pending` makes no new frame while a font is on its way, as it does for pictures. The first frame still asks for the fonts. When the last font ends, or after the limit of the wait, one frame follows. It can ask
for more fonts, and then the wait goes on.

Another design: lay out again only the text that uses the new font. It needs a list of the blocks for each face, and the page still pays for text in the main font, which is most of it.

## Numbers

Open the page and take a picture. Machine: archMachine (Ryzen 9 5900HX), shared with other builds. 3 runs of each. Before: main b998cc3c8. M is a million instructions.

| Page | Before (M) | After (M) |
| --- | --- | --- |
| Rust docs `Vec`, local copy | 4,811 to 4,816 | 3,527 to 3,527 (-27%) |
| Rust docs `Vec`, live | 5,431 to 5,633 | 3,545 to 3,673 (-35%) |
| theguardian.com | 6,869 to 7,652 | 7,007 to 7,111 |
| stripe.com | 14,781 to 14,869 | 14,863 to 15,010 |
| tailwindcss.com | 16,884 to 18,878 | 16,980 to 19,013 |
| vercel.com | 6,790 to 10,155 | 6,858 to 10,149 |

The last four did not change: their spread between runs is larger than the difference. The pictures are the same on five of the six pages. An animated part of stripe.com differs, as it does between other builds.

## Checks

- `fonts_frames_tests.rs`: five fonts that arrive one after the other. The base makes 6 frames, and now there are 1 or 2. The last frame has the last font.
- The `font`, `image` and `page_still` tests of `bare` pass.
- Not measured: a page where a font never answers. The wait for fonts has the same limit as before.
