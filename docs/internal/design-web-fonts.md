# Web fonts

Status: approved (2026-12-26), with full text shaping (S2). The owner asked for the method with the lowest memory and the best performance. Beta reports OFS-61, OFS-71 and OFS-140 asked for this.

This design changes the "Fonts" decision in [decisions.md](decisions.md#fonts). That decision says: there is no `@font-face`, and `getComputedStyle(x).fontFamily` gives a generic family only. The rule "no system font is read, and the pixels do not depend on the machine" stays. A web font comes from the page, not from the machine.

## Scope

In scope:

- `@font-face` in a style sheet: `font-family`, `src` (`url()` with `format()` and `tech()`, `local()`), `font-weight`, `font-style`, `font-stretch` (single values and ranges), `unicode-range`, `font-display`, `ascent-override`, `descent-override`, `line-gap-override`, `size-adjust`.
- Font files: TrueType and CFF OpenType (`.ttf`, `.otf`), WOFF 1 and WOFF 2. Variable fonts on the `wght`, `wdth`, `ital` and `slnt` axes.
- The family list in the computed style and in `getComputedStyle().fontFamily`.
- Layout and paint of text with a web font. Fallback to the next family, then to the built-in Noto faces, for each character.
- `document.fonts` and `FontFace` backed by the real face set: `status`, `loaded`, `ready`, `load()`, `check()`, `add()`, `delete()`, the `loading`, `loadingdone` and `loadingerror` events, and `new FontFace(family, ArrayBuffer)`.

Out of scope (each stays as it is today):

- `local()` sources. No system font is read, so a `local()` source always fails and the next source is tried.
- Color fonts (`COLR`, `CBDT`, `sbix`, `SVG `). The outline glyph is drawn, or the glyph is missing.
- `font-feature-settings`, `font-variation-settings` with axes other than the four above, `font-variant-*`, `font-palette`, `font-synthesis`. Synthetic bold and italic are not drawn.
- Canvas 2D `ctx.font` with a web font. Canvas keeps the built-in faces.
- Web fonts inside SVG text. SVG text keeps the built-in faces.
- Fonts in workers (`self.fonts`).

## Data path today

1. `css/src/parser.rs`: `@font-face` is parsed as `AtBody::Declarations`. The CSSOM (`bare/src/browser_cssom.rs`) shows it as a `CSSFontFaceRule`. The cascade ignores it.
2. `css/src/values.rs`, `family()`: `font-family` and the `font` shorthand keep only one keyword, `Monospace`, `Serif` or `SansSerif`. The first entry of the list decides, by a name rule (`mono`, `code`, `serif`, known names). A `Value` is 8 bytes and holds no list.
3. `layout/src/font.rs`: `Face` is an enum of six built-in faces (Sans, Serif, Mono; Regular and Bold). `Face::of(style)` reads the keyword and the weight. A letter width is a `Units` value (`u32`, 1/1000 em) from the static tables in `advances.rs`. The width of a word is the sum of its letters. There is no kerning and no ligature. `Metrics::new` uses the same ascent and descent (1069 and 293 for 1000 units) for every face.
4. `layout/src/shape.rs`: rustybuzz shapes Malayalam only, one cluster at a time, with a cache for each thread.
5. `paint/src/display.rs`: `Item::Text` holds one `Face` for a run. `paint/src/glyphs.rs` maps a `Face` and a character to a `FaceId` (`u8`, 0 to 9) and a glyph. The glyph cache key holds the face in 4 bits, so at most 16 faces fit.
6. `bare/src/browser_fontface.rs` and `browser_fonts.rs`: `FontFace` and `document.fonts` are JavaScript only. They keep the descriptors but never fetch or decode. `document.fonts` holds only faces that a script adds. `check()` returns true.
7. `bare/src/images.rs`: CSS images are the model for a resource that the styles name. After each new set of styles, the loader reads the image numbers of the unique styles, downloads new ones on worker threads, calls `Document::set_css_image`, and makes the display list again. `images_pending` lets a caller wait for them.

## How other engines do it

- Chrome. Each `@font-face` rule becomes a `CSSFontFace` with a list of sources. `FontFaceCache` groups the faces by family. `CSSSegmentedFontFace` joins the faces of one family and one style that have different `unicode-range` values. `RemoteFontFaceSource` downloads a face only when text needs a character in its range. The OpenType Sanitizer (OTS) checks the file and decodes WOFF and WOFF 2. `font-display: auto` acts as `block`: text is invisible for up to 3 s, then the fallback shows, and the web font replaces it when it arrives. A new face makes the font cache version change, and all text is styled and laid out again. HarfBuzz shapes all text, with a cache of shape results.
- Firefox. `gfxUserFontSet` holds the faces, and `gfxUserFontEntry` loads one face on first use. OTS checks the file. The block period is also 3 s. `gfxShapedWord` caches the shaping of each word.
- Both engines fetch a cross-origin font in CORS mode. A font without `Access-Control-Allow-Origin` fails.

## Decisions and options

### 1. The family list in the computed style

- **A. A process-wide family table (chosen).** A new module `css/src/families.rs` works like `urls.rs`. `intern(list)` gives a number for the normalised list. The entry holds the names (`Arc<str>`, in order) and the generic family that the name rule gives today. The `FontFamily` slot holds `Value::Number(id)`. A list with one generic name only (`sans-serif`, `monospace`) keeps today's `Value::Keyword`. `Value` stays 8 bytes. `ComputedStyle` does not grow. Two equal lists share one number in every document. Cost: one hash lookup when a declaration is parsed, none in the cascade.
- **B. A list index for each style set**, like `Value::Grid`. Lists are stored once for each `Styles`. Rejected: inheritance copies the number across style sets, and every reader needs the `Styles`.
- **C. A side table on each element.** Rejected: it grows memory for each element, and most elements inherit the family.

`getComputedStyle().fontFamily` serialises the list from the table. To verify: the quoting rules of Chrome 155 (record them before the build).

### 2. The face set

`@font-face` rules go into the built rule set, which documents with the same sheets already share. A `FontSet` in `Document` holds:

```
FontSet {
    faces: Vec<WebFace>,                       // CSS faces in sheet order, then script faces
    by_family: HashMap<Arc<str>, Vec<u16>>,    // lowercase family -> face indexes
    version: u32,                              // goes up when a face loads or fails
}
WebFace {
    family, weight: (f32, f32), style, stretch: (f32, f32),
    ranges: Box<[(u32, u32)]>, display, overrides,
    sources: Box<[Source]>, state: Unloaded | Loading | Loaded(Arc<FontData>) | Failed,
    origin: Css(rule) | Script(js object),
}
```

Matching follows CSS Fonts 4, section 5.2. For each family name of the list, take the faces of that family. Pick the best stretch, then style, then weight. The faces that tie on all three and differ in `unicode-range` form one segmented face. For each character, the first face whose range holds it is used. If no web face of the list has the character, the built-in face of the generic family draws it. This is the same per-character fallback that `glyphs.rs` does today.

A face that no rule names is never fetched. A face is fetched when layout needs a character in its range (decision 4). This matches Chrome. A page with Google Fonts names about seven range subsets for each family, and most pages use one.

### 3. Fetch and decode

- The loader (`bare/src/fonts.rs`, next to `images.rs`) takes the face requests of the last layout. It downloads with the session client on the shared workers. The request is in CORS mode with the document as origin. A cross-origin response without `Access-Control-Allow-Origin` fails, as in Chrome. To verify: the CORS check that `fetch()` uses can be shared.
- Sources are tried in order. A source with a `format()` or `tech()` that we do not support is skipped without a download. `local()` always fails.
- Decode: WOFF and WOFF 2 with the `wuff` crate (MIT, pure Rust). It uses `brotli-decompressor` and `flate2`, which `bare-net` already builds. To verify: its full dependency tree and its behavior on broken files (fuzz it with `bare-stress`). TrueType and OpenType files are used as they are.
- Check: `ttf-parser` (already built, through `ab_glyph` and `rustybuzz`) must open the face and find `cmap`, `hmtx` and the outlines. Else the face fails. To verify: `ttf-parser` has no `unsafe` on the parse path and does not panic on broken input. Chrome uses OTS for this step.
- Limits: 16 MiB for one file after decode, 64 faces fetched for one page, 64 MiB of font data for one page. A face over a limit fails. The numbers are first guesses. The progress file records the real sizes of target pages.
- `font-display` is not followed. Text shows at once with the fallback, and the web font replaces it (like `swap`). A screenshot or a snapshot waits for pending faces in the same way as for CSS images (`images_pending`), for at most 3 s, the block period of Chrome. So an agent sees the web font in the common case, and never sees invisible text.

### 4. Layout

`Face` becomes a small `Copy` value that can name a web face:

```
enum Face { Sans, SansBold, Mono, MonoBold, Serif, SerifBold, Web(u16) }
```

`Web(i)` is an index into the face instances of the layout: one instance for each (segmented face, weight, style, stretch) that the page uses. An instance holds the `FontData`, the variation coordinates, the metrics and the fallback built-in face.

- `Face::of(style)` cannot see the document. It is replaced by `cx.face(style)`, which reads the `FontSet` of the document through `Cx`. The built-in path stays the fast path: a style with a `Keyword` family does no lookup.
- Widths. A web face has its own units per em (1000, 1024, 2048 and others). The width of a word is the sum of the advances in font units, converted to 1/1000 em once, with rounding. So the error is at most 0.5 unit for each word, not for each letter, and `Units` stays a `u32`. A variable instance reads its advances through `HVAR` (`ttf-parser` with `set_variation`).
- Ascent, descent and line gap come from the face (`hhea`, or `OS/2` typo metrics when `USE_TYPO_METRICS` is set), with the `*-override` descriptors and `size-adjust`. They are rounded to whole pixels, as Chrome does. `Metrics` already compares only size, ascent and descent.
- A character that the instance lacks, or that is outside its ranges, goes to the next family, then to the built-in face. A word can then hold more than one face. Layout cuts the run where the face changes, so paint gets one face for each run.
- A face that is not loaded yet measures with the fallback face. Layout adds `(face, range)` to `Layout::font_requests`. Layout stays a pure function: it does not start downloads.
- When faces load, the loader raises `FontSet::version` once for each batch of the same tick. The next frame lays out all nodes again (`dirty: None`), as Chrome does. Most pages load one to four faces, so this is one to four extra full layouts. The progress file measures it.

#### Shaping: the owner chose S2 (2026-12-26)

- **S1. Advances only.** The same model as today: no kerning and no ligatures. Cheapest. Word widths differ from Chrome by the kerning of the font, often 0.5 to 2 % of a line (to verify on target pages). Line breaks can then differ from Chrome.
- **S2. Shape each word with rustybuzz, with a word cache (proposed).** `rustybuzz` is already built for Malayalam. The cache key is (instance, word text). The value is the glyphs and the width. This is the Firefox `gfxShapedWord` model. Widths and glyphs then match Chrome, with kerning and the default ligatures. Cost: one shaping for each distinct word for each instance. The cache is shared by the layouts of one thread and starts again past a limit, like `shape.rs`.
- **S3. Shape only faces that have a `kern` table or a `GPOS` kerning feature.** S2 with a filter. It saves time only for faces without kerning, which are rare on the web.

S2 is proposed because the goal of web fonts is to match what users see in Chrome. The progress file must show the layout time of a text-heavy journey with and without web fonts before S2 is merged. A comparison of ways to build S2 (memory and instructions) comes before step 4.

### 5. Paint

- `glyphs.rs` gets the face instances of the frame. `Glyphs::glyph` resolves a `Face::Web` first, then falls back as today.
- The cache key gets a 16-bit face field: built-in faces keep 0 to 9, and a web instance is 16 plus its index. The key becomes a `u128`, or the size goes to a 16-bit index. To decide in the build. The mask arena and its size limit do not change.
- A variable instance is an `ab_glyph::FontRef` with `set_variation` for each axis. `ab_glyph` 0.2.32 has `VariableFont`, and its default features turn on variable fonts in `owned_ttf_parser`. Each instance is about the size of a `FontRef` plus its coordinates. The font bytes are shared (`Arc`).
- A run that S2 shaped is drawn from its glyph list, as Malayalam clusters are today (`crate::text`).

### 6. Script API

- `document.fonts` shows the CSS faces of the document (CSS-connected `FontFace` objects, in sheet order) and then the script faces, as the CSS Font Loading spec says.
- `FontFace.status`, `loaded` and `load()` read and drive the `WebFace` state through host calls. `load()` starts the fetch without layout.
- `document.fonts.ready` resolves when no face is loading after a layout. `check(font, text)` returns false when a matching face is not loaded. `load(font, text)` loads the matching faces.
- `new FontFace(family, buffer)` decodes the bytes at once. The face takes part in matching after `document.fonts.add()`.
- The JavaScript stays lazy: the source runs only after a font API name is read, as today.

## Cost

Page with no `@font-face` (most pages Bare runs today):

- Parse: one table lookup for each `font-family` declaration that names a family.
- Cascade: no change. The slot holds a number instead of a keyword.
- Layout: one branch in `cx.face(style)`. The face set is empty.
- Paint: no change.
- Memory: one empty `FontSet` in each document.

Page with web fonts:

| Item               | Cost                                                                                     |
| ------------------ | ---------------------------------------------------------------------------------------- |
| Family table entry | about 48 bytes + the names, once for each distinct list in the process                   |
| `WebFace`          | about 120 bytes + the ranges and sources                                                 |
| Font data          | the decoded file (a Latin subset is 20 to 100 KB; a full variable font up to about 1 MB) |
| Face instance      | about 100 bytes; the font bytes are shared                                               |
| Word cache (S2)    | the glyphs of each distinct word, bounded                                                |
| Network            | one download for each face that the text needs                                           |
| Layout             | one full layout again for each batch of loaded faces                                     |

The byte counts are estimates from the field types. The build checks them with `size_of`.

## Risks

- Text widths of pages with web fonts change. Tests that compare rectangles with Chrome must use a recorded Chrome result with the same font, not the forced `Noto Sans Mono` method of [resources.md](resources.md).
- Font files are untrusted input. A broken file must fail one face, never the page or the process. The fuzz target and the limits above cover this.
- The extra layouts after a load can move elements while an agent works. The wait in decision 3 covers screenshots and snapshots. An action that starts while a face is loading can still see a shift.

## Build order

Each step is one pull request with its own tests. Each step is tested on Linux and on Windows.

1. Family table and `getComputedStyle().fontFamily`. No change to the drawn text.
2. `@font-face` in the rule set, `FontSet` and matching, with unit tests. No fetch yet.
3. Loader: fetch, CORS, decode, check, limits, and the wait for screenshots. A `bare-stress` fuzz target for font files.
4. Layout and paint with web faces, variable instances and relayout on load. Shaping is S2.
5. `document.fonts` and `FontFace` on the real face set.
6. Update `decisions.md`, `docs/rendering.md` and the offstage skill text that says Bare has no web fonts. Record the numbers in `docs/internal/progress/`.

The check for the whole design: a set of local test pages with OFL fonts (static and variable, WOFF 2, with `unicode-range` subsets) served on 127.0.0.1. Chrome 155 on a hyprcage screen and Bare read the rectangles of each element. Word widths and line breaks must be within 0.5 px, the same bar as the table tests in resources.md.
