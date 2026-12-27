# JPEG pictures have the pixels of Chrome

2026-12-27. Branch `feat/jpeg-exact`.

## What changed

`zune-jpeg` rounds the inverse DCT and the growth of the color planes in another way than libjpeg-turbo, which Chrome uses. Up to 9% of the pixels of a photo were different, by at most 4 levels.

`crates/image/src/jpeg.rs` is a new decoder with the numbers of libjpeg-turbo. The dependency is gone.

- It reads baseline and progressive files, all whole sampling ratios, restart markers, gray, RGB, YCC, CMYK and YCCK.
- A baseline file with one scan streams: it holds one row of MCUs. The other files hold their coefficients.
- A file that ends early gives the rows that are whole. The rest is clear, as in Chrome.

## Check

- 214 files from Pillow and `cjpeg` (sampling, progressive, restart, separate scans, gray, RGB, sizes from 1x1 to 1400x459) give the bytes of libjpeg-turbo. 9 small ones are in the tests.
- Two photos in Chrome 159 have the bytes of libjpeg-turbo. A CMYK file has the same bytes in Chrome and in Bare.

## Cost

Instructions of a process that decodes one file and writes its bytes (cachegrind, one run each, `main` at `7cd6d57b` against this branch). The peak memory of three files is 1% to 7% lower.

| File | Before | After |
| --- | --- | --- |
| Progressive, 1024x751 | 164.9 M | 126.9 M |
| Gray, 1400x459 | 34.3 M | 20.9 M |
| 4:2:0, 640x470 | 26.0 M | 18.8 M |
| 4:4:4, 640x470 | 31.4 M | 25.4 M |
| Progressive 4:2:2, 333x251 | 5.1 M | 4.0 M |

No row of the cost matrix decodes a JPEG.

## Limits

- A progressive file that ends early has no block smoothing, so its missing detail looks different from Chrome.
- Arithmetic coding, lossless files and 12-bit samples fail, as before.
- The fast path is for AVX2. Other processors run the same code without it.
