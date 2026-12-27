# Pictures with a color profile

2026-12-27. Branch `fix/color-profiles`.

## What changed

Bare ignored the color profile of a picture. A photo in Display P3 (all photos of an iPhone, the photo of tailwindcss.com) had pale colors. Now `crates/image/src/profile.rs` changes the colors to sRGB when the picture is decoded.

- **Which profiles.** An ICC profile with a curve for each channel and a matrix, in PNG, JPEG and WebP. A gray profile. The `gAMA` and `cHRM` of a PNG with no `sRGB` chunk.
- **How.** A table of 256 values for each channel, the matrix, then a table of 4,096 parts of the light and one comparison with the exact limit. The numbers are those of Skia, with its approximate `pow`.
- **No work for sRGB.** Most profiles are sRGB with other digits. Bare compares the curves and the matrix, and leaves the pixels as they are.

No new dependency.

## Pixels

A lab page has 16 pictures of 32,768 pixels with different profiles. Chrome 159 and Bare differ by at most 1 level, in 7 to 33 pixels for each usual profile. Exceptions: see Gaps.

| Page | Before | After |
| --- | ---: | ---: |
| tailwindcss.com | 20,424 | 6,197 |

## Cost

Instructions of `decode`, old against new (main `69ff1eee4`), 20 decodes.

| Picture | Change |
| --- | ---: |
| No profile: PNG, progressive JPEG, WebP, baseline JPEG | +0.01% to +0.15% |
| Display P3, PNG, 256 by 128 | +126% |
| Display P3, JPEG, 256 by 128 | +140% |
| The photo of tailwindcss.com, PNG, 384 by 384 | +56% |

A picture with a profile costs about 70 to 90 instructions for each pixel, which is more than the decode of a JPEG. A search in the 255 limits cost 190. This cost is only for pictures that need other colors. No row of `cost_matrix.sh` decodes a picture.

## Gaps

- A curve given as a table (not sRGB): up to 4 levels off. Chrome fits a formula to the table.
- A see-through picture with a profile: 1 level off in some pixels. Chrome changes the colors after it multiplies them by the alpha.
- A profile with a color table (`A2B0`) and CMYK pictures: no change of colors.

Not tested: wall time, Windows.
