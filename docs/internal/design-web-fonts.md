# Web fonts

Status: approved (2026-12-26), with full text shaping (S2). The method is chosen: `harfrust` and a table path for Latin ([progress/2026-12-26-font-shaping-method.md](progress/2026-12-26-font-shaping-method.md)). The owner asked for the method with the lowest memory and the best performance. Beta reports OFS-61, OFS-71 and OFS-140 asked for this.

Build status (2026-12-27): steps 1 to 4 are on main. Steps 5 and 6 are built on branch `feat/document-fonts`. Step 5 (`document.fonts` and `FontFace`) is in [progress/2026-12-27-document-fonts.md](progress/2026-12-27-document-fonts.md). Step 6 changed `decisions.md` (Malayalam is shaped with `harfrust`) and `rendering.md`. The offstage skill text is not in this repository and is not changed here.

This design changes the "Fonts" decision in [decisions.md](decisions.md#fonts). That decision says: there is no `@font-face`, and `getComputedStyle(x).fontFamily` gives a generic family only. On 2026-12-27 the owner also ended the rule "no system font is read": see [Installed fonts](#installed-fonts).

## Scope

In scope:

- `@font-face` in a style sheet: `font-family`, `src` (`url()` with `format()` and `tech()`, `local()`), `font-weight`, `font-style`, `font-stretch` (single values and ranges), `unicode-range`, `font-display`, `ascent-override`, `descent-override`, `line-gap-override`, `size-adjust`.
- Font files: TrueType and CFF OpenType (`.ttf`, `.otf`), WOFF 1 and WOFF 2. Variable fonts on the `wght`, `wdth`, `ital` and `slnt` axes.
- The family list in the computed style and in `getComputedStyle().fontFamily`.
- Layout and paint of text with a web font. Fallback to the next family, then to the built-in Noto faces, for each character.
- `document.fonts` and `FontFace` backed by the real face set: `status`, `loaded`, `ready`, `load()`, `check()`, `add()`, `delete()`, the `loading`, `loadingdone` and `loadingerror` events, and `new FontFace(family, ArrayBuffer)`.

Out of scope (each stays as it is today):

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

#### Shaping: S2, built as "table path plus harfrust" (owner, 2026-12-26)

The owner chose full shaping (S2): kerning, ligatures, widths and line breaks as in Chrome. He asked for the least memory and the best performance. The measurements are in [progress/2026-12-26-font-shaping-method.md](progress/2026-12-26-font-shaping-method.md). Numbers below are millions of instructions (`instructions:u`) for 12,879 words of English, one face, first layout (cold) and repeat layout (warm), on Inter. Other fonts: see the progress file.

| Option | Setup | Cold | Warm | Exact? |
| --- | --- | --- | --- | --- |
| S1. Advances only | 1.0 | 11.5 | 10.8 | No kerning. Not Chrome. |
| A. `rustybuzz`, a plan for each face, word cache | 0.5 | 254.5 | 3.0 | Wrong at non-default variable instances (Inter, Roboto at `wght=700`). Archived. |
| A'. `rustybuzz::shape` for each word (the call `shape.rs` makes today, for a cluster) | 0 | 531.4 | 2.7 | Same as A. |
| B. `harfrust`, a plan for each face, word cache | 1.0 | 53.8 | 2.7 | Equals `hb-shape` on all words. |
| C. Table path for Latin (cmap, advances, pair kerning), `harfrust` for the rest, cache of slow words only | 6.9 | 18.7 | 5.3 | Equals B. |
| C'. Same, with a matrix of all pairs compiled at setup | 63.2 | 14.8 | 2.7 | Equals B. Rejected: setup is 63 M, and a variable instance costs about 600 M. |
| D. `harfrust` on each whole paragraph, no cache | 1.0 | 138.3 | 137.5 | Exact. Rejected as the main path: a relayout costs 50 times option B. |

Choice: **C**, with `harfrust` as the shaper in place of `rustybuzz`.

- `harfrust` 0.16.2 is a port of HarfBuzz 15.2 with `#![forbid(unsafe_code)]`, and the project is active. `rustybuzz` is archived. `harfrust` is also 3 to 5 times cheaper on cold layout (Inter 54 M against 255 M). Replacing `rustybuzz` with `harfrust` adds 456 KB to the binary. Malayalam in `shape.rs` moves to `harfrust` in step 4, so one shaper stays. Then the net binary change is +456 KB and no second shaper. To verify: the Malayalam tests pass unchanged.
- The table path reads `cmap` and the advances, and takes pair kerning from `GPOS`. It does the same sum as the shaper for a word of plain Latin letters. A word with a character outside the set, or one that holds a ligature or a contextual `GSUB` sequence, goes to `harfrust`. 91 to 97 % of the distinct words of the test pages stay on the table path. The table path equals `harfrust` on every tested word (62 checks, difference 0). It adds about 35 KB of code.
- The table path costs 18.7 M against 53.8 M on a first page (Inter), and 5.3 M against 2.7 M on a repeat layout. Chrome and Firefox choose the opposite point: they cache every word. We cache only the slow words, because the table path is nearly as cheap as a cache hit and a cache entry costs memory.
- Layout keeps widths only. Glyphs come from a second shaping at paint, for the runs that are visible. A width-only cache entry is about 37 bytes plus the word. A cache of glyphs is about 3 times larger (373 KB against 130 KB for the 3,545 distinct words of one article).

##### Data structures

```
FaceTables {                       // one for each (font file), built once, shared in the process: Arc, read-only
    cmap: Box<[(u32, u16)]>,       // only the set below, sorted: 8 bytes for each character, about 2.6 KB
    adv: Box<[u16]>,               // advances of the set, default instance
    set: [u32; 11],                // bitmap of the 300 to 330 characters that the table path may do (44 bytes)
    forb: Box<[Box<[u16]>]>,       // forbidden glyph sequences (ligatures), for each first glyph
    space_kern: bool,              // the font kerns the space: use space units
    kern: Mutex<Vec<Option<Box<[i16]>>>>,   // lazy pair rows, one row of n i16 for each left glyph
    // harfrust font, shape plan: made on the first slow word
}
```

- A pair row has one `i16` for each glyph of the set (about 330, so 660 bytes) and is made when its left glyph first appears. 44 KB held all rows of one page of Inter. The cap is `n * n * 2` = 218 KB for 330 glyphs.
- A variable instance has its own advances and its own rows. The advances come from `HVAR`, the pairs from `GPOS` with the coordinates. One instance holds about 3 KB of advances and cmap, plus rows. Compiled tables are not shared between instances, only the parsed font bytes.
- Unit of measure for a face that kerns the space (`space_kern`): the word plus the single spaces next to it, minus the space advances. This gives 0 differences against whole-paragraph shaping in 170 of 170 paragraphs of English and German. Chrome (`ComputeCanShapeWordByWord`) and Firefox (`SpaceFeatures`) detect the same case.
- Gate: a face where the analysis drops more than 2 ASCII letters from the set uses `harfrust` and the word cache for every word. Fira Code (many ligatures and `calt` rules) drops 5 letters, and the table path costs it 37 % more on a first page (52 M against 38 M). The value 2 is a hypothesis from 7 fonts.
- Per-letter widths. `font::widths()` returns one width for each letter. The kern of a pair is added to the left letter, so sums stay exact. A ligature gives its width to the first letter and 0 to the others, as Malayalam clusters do.

##### Word cache: limit and eviction

- Key: (instance id, word text, up to 32 characters). Value: width in 1/1000 em (`u32`). Hash: `FxHasher` (40 % cheaper than SipHash for warm lookups). No glyphs.
- Words longer than 32 characters are not cached (Firefox uses 32, Chrome 30).
- Limit: 4,096 entries for each thread, cleared when full. It is the same limit and the same rule as `shape.rs` today. Chrome uses 2,048 and Firefox 10,000. A cache of 4,096 width entries is under 200 KB. Only slow words enter it: 308 of 12,879 words on the Inter test page (17.9 KB).
- The cache lives in a `thread_local`, as the Malayalam cache does. The compiled `FaceTables` live in the process and are shared.
- The limit is a guess. The first real page that clears the cache twice in a layout shows that it is too low. To verify on the 18 live sites of plan D.

##### When a font loads

- `FontSet::version` goes up. The version is part of the key in `keep.rs`, so no kept layout result survives it.
- The word cache has instance ids. A new instance has a new id. Old entries are never read again and leave at the next clear. A layout that finds the face missing measures with the fallback face, so its entries belong to the fallback instance.
- `FaceTables` are built when the face loads, off the layout path, on the loader worker: one pass over `cmap`, `GSUB` and `GPOS`. It costs 0.5 to 17 M instructions with lazy rows. The cost of a load that was never used is the same.
- Every layout after a load is a warm layout for the faces that did not change, and a cold layout for the new face. A cold first page of 12,879 words costs 19 M instructions (Inter). So the relayout after a load does not need a budget of its own.

##### Effect on step 4

- Add `harfrust` and remove `rustybuzz`: `shape.rs` moves to the `harfrust` API (`Font`, `ShaperFont`, `ShapePlan`). One plan for each face and script. Today `shape.rs` builds a plan on each call.
- Add `FaceTables` and the table path to `layout/src/font.rs`. The shaper is called only from there and from paint.
- Step 4 gets one more test: for each test font, the table path equals `harfrust` on the words of the test pages.
- `harfrust` brings `read-fonts` next to `ttf-parser` (through `ab_glyph`). Two parsers read the same bytes. A face is checked by `ttf-parser` in step 3 and read by `read-fonts` in the shaper. To decide in step 4: check with `read-fonts` and drop the check by `ttf-parser`.
- Not measured: Arabic, Indic and CJK text through `harfrust`. They never take the table path.

### 5. Paint

- `glyphs.rs` gets the face instances of the frame. `Glyphs::glyph` resolves a `Face::Web` first, then falls back as today.
- The cache key gets a 12-bit face field: built-in faces keep 0 to 9, and a web instance is 16 plus its index. The key stays a `u64`: the field uses the 4 bits of today and the free bits 24 to 31 (`glyphs.rs` key: `size << 32 | id << 8 | face << 4 | sub`). 4,080 web instances fit. The mask arena and its size limit do not change.
- A variable instance is an `ab_glyph::FontRef` with `set_variation` for each axis. `ab_glyph` 0.2.32 has `VariableFont`, and its default features turn on variable fonts in `owned_ttf_parser`. Each instance is about the size of a `FontRef` plus its coordinates. The font bytes are shared (`Arc`).
- A run is shaped again at paint, for visible runs only, and drawn from its glyph list, as Malayalam clusters are today (`crate::text`). Layout keeps widths only.

### 6. Script API

- `document.fonts` shows the CSS faces of the document (CSS-connected `FontFace` objects, in sheet order) and then the script faces, as the CSS Font Loading spec says.
- `FontFace.status`, `loaded` and `load()` read and drive the `WebFace` state through host calls. `load()` starts the fetch without layout.
- `document.fonts.ready` resolves when no face is loading after a layout. `check(font, text)` returns false when a matching face is not loaded. `load(font, text)` loads the matching faces.
- `new FontFace(family, buffer)` decodes the bytes at once. The face takes part in matching after `document.fonts.add()`.
- The JavaScript stays lazy: the source runs only after a font API name is read, as today.

## Installed fonts

Built on 2026-12-27. An installed font is one more kind of face on the chains of section 4, not a second font path.

- The host answers two questions (`bare_layout::web::System`, built by `bare::sysfonts`): the face for a family name, and a face that has a letter. `fontconfig` gives the answers, with the questions that Chrome asks. The answers and the tables stay for the life of the process, so all pages share them.
- A name in a list that no `@font-face` rule has becomes an `Installed` entry of the chain. The host is asked when a letter first gets to the entry. A file is mapped, not read, so only the pages of the file that are used take memory.
- A generic name stands for the name that Chrome takes: `serif` is Times New Roman, `sans-serif` is Arial, `monospace` is Monospace, `system-ui` is the default font of `fontconfig`. The other ones have no font, and the next name has its turn. Each chain ends with Times New Roman.
- `local()` takes the font with that full name or PostScript name.
- Speed: with installed fonts, every text goes through a chain. `Face::of` finds the chain of a style in a small table of the last answers. A chain knows the instance that draws all of printable ASCII, so an ASCII word needs no look at each letter.

Two other designs were not taken. A list of all installed fonts that we read and match ourselves needs no library, but it must repeat the configuration rules of `fontconfig`, and one wrong rule changes all text of a page. A helper process as in Chrome keeps the library out of the page process, but one more process costs more memory than the library.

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
| Word cache (S2)    | width of each slow word, about 37 bytes + the word, at most 4,096 entries for each thread |
| `FaceTables`       | about 3 KB for each instance, plus lazy pair rows (about 44 KB on a page of English); shared in the process |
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
4. Layout and paint with web faces, variable instances and relayout on load. Shaping is S2: `harfrust` and the table path, in place of `rustybuzz`. The font version goes into the `keep.rs` key.
5. `document.fonts` and `FontFace` on the real face set.
6. Update `decisions.md`, `docs/rendering.md` and the offstage skill text that says Bare has no web fonts. Record the numbers in `docs/internal/progress/`.

The check for the whole design: a set of local test pages with OFL fonts (static and variable, WOFF 2, with `unicode-range` subsets) served on 127.0.0.1. Chrome 155 on a hyprcage screen and Bare read the rectangles of each element. Word widths and line breaks must be within 0.5 px, the same bar as the table tests in resources.md.

## Build steps checked against main (2026-12-26)

- Step 1: still right. `Value` is 8 bytes (a test in `values.rs` asserts it). `css/src/urls.rs` has `intern` and `get`, the model for `families.rs`.
- Step 2: the cascade has no arm for `@font-face`. Add a `font-face` arm in `css/src/cascade.rs`, modelled on the `@property` arm (`Rule::At(at) if &*at.name == "property"`, about lines 1168 to 1185). `parser.rs` already parses the body as `AtBody::Declarations`.
- Step 3: `bare/src/images.rs` has `images_pending`. `drive/src/run.rs` waits on it in two places (about lines 1499 and 1758). The font loader hooks the same two waits. `wuff` 0.2.10 exists (updated 2026-11-05). `harfrust` forbids `unsafe`. `read-fonts` is not checked for `unsafe` (to verify).
- Step 4: `Face::of` and the `font::width*` functions have about 60 call sites in `layout` (`inline.rs` 16, `text.rs` 15, `block.rs`, `controls.rs`, `intrinsic.rs`), `paint/display.rs` and `bare/browser_rects.rs`. The size of the `cx.face(style)` change is larger than "one function". The glyph key does not need a `u128`. The font version joins the key of `keep.rs`. `harfrust` replaces `rustybuzz`.
- Step 5: `browser_fontface.rs` (42 lines) and `browser_fonts.rs` (105 lines) are as described.
- Step 6: `decisions.md`, section "Fonts" (about lines 358 to 362), says Malayalam is shaped with `rustybuzz`. Change it to `harfrust`.
