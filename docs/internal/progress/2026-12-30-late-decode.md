# A picture is decoded when something draws or reads it

Each picture of a page was decoded in full when it arrived. An agent that reads a text or clicks a link never looks at the pictures. On a small shop page the decodes were 90% of all
instructions. The load only needed them to choose between `load` and `error`, and to have pixels ready for a frame.

Chrome (159, checked with cut and damaged PNG, JPEG, GIF and WebP files) reads the header and sends `load`. It decodes a picture when it draws it. A file that is damaged after its header is a
loaded picture. So the old `error` was wrong too.

## Design

- The load reads the size (`bare_image::size`) and keeps the file. A GIF must have a frame and a PNG must have pixel data, as in Chrome.
- `Pixels::file` decodes at the first read, as it did for a picture with no room in the list of kept pixels. A JPEG that is drawn small is now decoded at the small size only.
- A page in a window decodes at the load, as before: the next frame shows the picture, and the workers decode beside each other.
- A file that does not decode gives no pixels and is not tried again. A decoder that panics gives no pixels too: before, the panic ended a worker, and now it would end the page.
- `bare_image::verify` and `Pixels::offer` have no use now and are gone.

Another design: decode in the workers when they have nothing else to do. The work and the memory stay, and only the wait goes.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Release builds of `bare-drive`, base 2cb2fc7a1, 3 runs each. The shop page is a public demo page of Lightpanda, served from this
machine.

| Page | Before | After |
|---|---:|---:|
| Shop page, 5 times, `wait js` | 1,043 M, 50 to 54 MB | 59 to 60 M, 23 MB (17x) |
| Shop page, 5 times, each with a capture | 1,744 M, 64 to 66 MB | 793 to 794 M, 38 to 39 MB |
| 24 photos of 1600 by 1067, one capture | 7,832 to 8,037 M, 153 to 159 MB, capture 373 to 456 ms | 4,689 M, 83 MB, capture 372 to 398 ms |
| www.theguardian.com, one capture | 7,571 to 7,837 M, 99 to 101 MB | 6,557 to 6,991 M, 94 MB |
| commons.wikimedia.org, one capture | 1,901 to 2,061 M | 1,838 to 1,891 M |
| github.com/rust-lang/rust, one capture | 6,236 to 6,484 M | 5,967 to 6,253 M |

`wait js` changed while we measured (#1667): a step can now leave a page before its pictures are decoded, so the base got cheaper too. The same runs on the main with that change (18b5daf5f):

| Pages | Before | After |
|---|---:|---:|
| Shop page, 5 times | 301 to 394 M, 37 to 46 MB | 54 to 55 M, 21 to 22 MB (about 6x) |
| Shop page, 5 times, each with a capture | 1,751 M, 63 to 65 MB | 800 to 801 M, 38 to 39 MB |
| Shop page, 100 times | 7,682 to 8,077 M, 48 to 56 MB, 0.58 to 0.59 s | 937 to 942 M, 24 MB, 0.46 to 0.48 s (8x) |
| Crawl of 932 pages with one picture each (1 run) | 38,846 M, 44 MB | 5,534 M, 32 MB (7x) |

No cost row loads a picture, so we ran none.

## Checks

- The captures of all five pages have the same pixels on both builds, with no scroll before them. So every picture in the window did load.
- `images_lazy_tests.rs`: 11 files, cut at each third byte and damaged at each fifth one. The load says what `size` says, decodes nothing, and the pixels are all there or none. No file ends the page.
- `damaged_tests.rs`: what Chrome calls a picture and what not, and a GIF with a frame outside its screen (the decoder panicked).
- Tests that expected an `error` for a cut PNG now expect a `load`, as Chrome gives.

Different from Chrome: a PNG, GIF or WebP that is cut in its pixels draws nothing. Chrome draws the rows that it has.

Not tested: a real window (the early decode has a test, the frame does not).
