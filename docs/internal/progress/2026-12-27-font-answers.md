# The font answers of the machine are kept between processes

2026-12-27. Branch `feat/font-answers`. Follows [the installed fonts](2026-12-27-system-fonts.md).

## What changed

- The start of `fontconfig` reads all of its settings. That was about 31 M instructions in each process.
- `crates/bare/src/font_answers.rs` keeps the answers in `fonts.txt` in the cache folder (`bare_os::cache_dir`). A process whose questions are all in the file does not load the library.
- The file has the environment of the library, the folders of the fonts and the files of the settings with the times of their last change. When one of them is not the same, a new file takes its place.
- The file takes no more lines at 64 KiB. The next process then starts a new one, because pages choose the questions.

## Measurements

`archMachine`, `bare-drive` release, one page opened and one picture, `perf stat -e instructions:u`, 3 to 4 runs, spread below 0.1%. "First run" has no file.

| Page | Before | First run | Later runs |
| --- | --- | --- | --- |
| One line of text | 77.5 M | 77.5 M | 42.4 M |
| Bootstrap album (copy) | 207.3 M | 207.9 M | 172.7 M |
| danluu.com (copy) | 160.8 M | 160.9 M | 122.0 M |

The rows of `cost_matrix.sh` use the built-in fonts, so they do not run this code. They were not run.

## Tests

`font_answers_tests.rs`: 5 tests.

## Limits

- The file has the names of the fonts that pages asked for, as plain text.
- A font file that is changed in place, in a folder whose time stays the same, is not seen.
- danluu.com cost 87.8 M with the built-in fonts. The other 34 M are not profiled yet.
- Not tested: macOS and Windows. The code asks `fontconfig` only where the library is there.
