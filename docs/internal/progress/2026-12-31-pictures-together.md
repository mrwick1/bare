# A page asks for 32 pictures at once, not 4

Bare loaded at most 4 pictures of a page at a time. The limit is from the time when a client had 6 worker threads. It has 128 now, and an HTTP/2 server sends many files on one connection. On go.dev, 55 small pictures waited in line: the last one started 3.5 s after the first.

- `images.rs` asks for up to 32 pictures at once. The decodes have a limit of their own (`DECODING`), and it did not change.
- `Client::low` marks the jobs of pictures. On HTTP/1.1, Bare opens at most 6 connections to a server. Jobs that are `low` take at most 4 of them, so a script or a `fetch` still gets one.
- `fonts.rs` asks for up to 16 fonts at once, not 4. The first picture of the page waits for them.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base: main 1af661508. 4 visits each. Time until the picture is written, over the real network. The runs of the table have the new limit for pictures only.

| Page | Before | After |
| --- | --- | --- |
| go.dev | 4.02-4.99 s | 1.74-3.06 s |
| astro.build | 0.58-0.71 s | 0.50-0.66 s |
| bbc.com | 4.96-6.80 s | 4.97-5.60 s |
| github.com/rust-lang/rust | 2.07-2.91 s | 2.09-2.26 s |
| theguardian.com | 1.75-2.39 s | 1.75-3.44 s |
| kubernetes.io | 1.62-3.96 s | 1.61-2.87 s |

Only go.dev has more than 4 pictures that wait for a slow answer. The other pages show no clear change. The peak memory of go.dev went from 47 MB to 50 MB. A limit of 100 gave the same times as 32.

## Checks

The tests of pictures, lazy pictures, fonts and first frames in `bare` pass, and the 318 tests of `bare-net`. 2 tests are new (`images_together_tests.rs`): 20 pictures of 5 servers load together, and 20 slow pictures of one HTTP/1.1 server do not hold a `fetch` to it.
