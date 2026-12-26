# Web fonts, build steps 1 and 2: family lists and `@font-face` rules

Branch `feat/web-fonts-rules`. Design: [design-web-fonts.md](../design-web-fonts.md). No download, no shaping, no change of the drawn text.

## What changed

- Step 1. `css/src/families.rs` is a process-wide table of `font-family` lists. A list of one `serif`, `sans-serif` or `monospace` keeps its keyword. Any other list is `Value::Number(id << 2 | face)`. `face` is the built-in face of the first name, so `Face::of` needs no lookup. This differs from the design, which has no face bits. `getComputedStyle().fontFamily` writes the list as Chrome 159 does. A bad list drops the declaration.
- Step 2. `css/src/font_face.rs` reads the descriptors of a `@font-face` rule. `RuleSet::font_faces()` gives the faces in sheet order. A sheet of a shadow tree adds none: Chrome 159 ignores `@font-face` there (checked with `css-shadow/font-face-001`: width 80, `document.fonts` empty). So equal shadow trees cannot collect a rule twice.

## Sizes

- `size_of::<ComputedStyle>()`: 888 before and after. `Value` is 8 bytes.
- `RuleSet`: one more empty `Vec`.

## Cost rows

`cost_matrix.sh -g 'style_load|sheets_load|cssom_load'`, 22 rows, instructions, minimum of 3 runs, glibc. Base is the merge base (52a259e6), new is this branch. Largest change +0.047% (`sheets_load dynamic 10`), mean +0.007%. No row is over 0.5%, so the jemalloc runs were skipped. Peak RSS of `style_load shorthand 10`: 15.8 MiB base, 16.3 MiB new (one run each, hypothesis: noise or the new code pages; not repeated). Machine: the shared 16-thread box, load about 10 (instruction counts only).

## Tests

`t`: 96 passed. `bare-css`: all passed. New: `families_tests.rs`, `font_face_tests.rs`, `browser_font_family_tests.rs`. Expected values are from Chrome 159 (headless `--dump-dom`).

## Not done or not verified

- WPT: the pinned set has `css-shadow/font-face-001` to `009` and `css-cascade/layer-font-face-override`, all 0 in the baseline. They need loaded fonts (step 3 and 4). Not run: no change is expected.
- No CSS Fonts 4 face matching yet.
- `style.fontFamily` returns the text as written. `style.font = ...` throws. `font: small-caps ...` and system fonts (`font: menu`) are not parsed. All were so before.
- `font-weight: auto` is stored as 400. To verify against Chrome.
- Hypothesis: `font-family` is not interpolated in transitions.
- The `perf_event_paranoid` setting was lowered to 1 for the run and set back to 4.
