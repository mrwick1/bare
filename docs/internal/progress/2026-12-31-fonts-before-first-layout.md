# A page with web fonts is laid out once, not twice

Bare learned which web fonts a page needs from its first layout. The fonts then loaded, and the change of the letter widths threw that layout away. So each page with web fonts paid for two full layouts before its first picture.

The first cascade knows the fonts already. Bare now walks the text of the page with its styles, asks for the font files, and does not lay the page out while they load. The wait is at most 500 ms. After that the page is laid out with the fonts that it has, as before.

- `bare_layout::web::text_requests` walks the text. It asks for each new letter of a font list one time. A font list with no file to load costs one lookup.
- `Registry::ask` finds the file for a letter. It does not load a fallback font for the time until the file is here.
- `Page::fonts_first` and `Page::fonts_hold` ask and wait. They apply only to the first frame, and only when a driver waits for the page. A window still draws at once with the fallback font.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base: main 1af661508. 3 visits each, until the picture.

| Page | Before | After |
| --- | --- | --- |
| Rust `Vec` | 1,654-1,664 M | 1,144-1,145 M |
| blog.rust-lang.org | 309-313 M | 231 M |
| getbootstrap.com | 1,540-1,541 M | 1,404 M |
| docs.rs/serde | 787-880 M | 725-784 M |
| npmjs.com | 1,919-2,008 M | 1,828-2,006 M |
| react.dev | 1,976-2,054 M | 1,986-2,024 M |
| docs.python.org `os` | 959-963 M | 974-978 M |

The Python page declares a web font that its text does not use. It pays 1.5% for the walk. The pictures are the same on all 7 pages. npmjs.com and react.dev change between visits, and their ranges overlap.

Cost rows (`browser_load`, `style_load`, `resources_load`, `loader_load`, `session_load`, `geometry_load`): 46 rows, none over the rule, mean +0.00%.

## Checks

173 tests of `bare` for fonts, pictures, first frames and generated text pass. 6 of them are new (`page_ask_fonts_tests.rs`): one layout for a page with two fonts, a font that comes late, a font that fails.
