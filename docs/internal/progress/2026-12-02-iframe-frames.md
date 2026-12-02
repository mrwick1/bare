# An agent reads and acts on the content of an iframe (2026-12-02)

Track: option C of `docs/internal/iframe-snapshot.md`. Decision: `decisions.md`, "An agent reads and acts on the content of an iframe". The trigger of section 7 was met by a same-origin frame probe (2026-12-02) and by beta ticket OFS-67 (Cloudflare Turnstile).

## What is built

- Part E: `Kids::lend` takes the `Browser` of a child page out of its slot. `Page::in_frame` wraps it in a temporary `Page` and runs the existing snapshot and act code on it. `Kids::repay` puts it back. Nothing is cached between calls.
- Each child document has a number (`Child::doc_no`). A ref of a frame goes stale when that frame navigates.
- Frames are named `f1`, `f2` by slot. A nested frame is `f1>f2`.
- The iframe line names its frame: `[e2] iframe "..." (frame=f1)`, with `loading` or `failed` when the frame is not loaded.
- `snapshot`, `find`, `read` and `links` take `frame=f1`. `act` takes `frame=f1` with `loc`, or a `ref` taken from a frame. Step lines take `frame=f1 label="..."`.
- Option C: `snapshot frames=f1|f1,f2|all` splices the outline of the named frames under their iframe lines.
- Ref numbers are unique across frames.

## Choices where the design was open

- The child outline is shown in full, with no diff.
- One temporary `Page` for each call. No layout cache.
- A click goes to the child in the viewport coordinates of the child. It does not check that the iframe is visible in the parent.
- The diff after an act with a ref in a frame is the diff of that frame.

## Not built

- A `display:none` frame has no iframe line, because the walk skips elements without a box.
- A state for a frame over the frame limit.
- The hit test through the parent, and the scroll of the iframe into view (test 7 of the design).
- A note on the top diff when a frame changed.
- The test of the layout counter of each frame.

## Tests

`crates/mcp/tests/frames_tests.rs` (new). It starts `bare-mcp` over stdio and uses two local servers as two origins. 7 tests, all pass: same-origin form, cross-origin form, `act` and `find` with `frame` and `run_steps`, `frames=` splice, nested frames with unique refs, a stale ref after the frame navigates (and a valid ref after the parent re-renders), a failed and an unknown frame.

## End-to-end check (release build)

Driver: stdio JSON-RPC against `target/release/bare-mcp`, a same-origin frame with an Email input and a Send button.

- Top snapshot: `[e3] iframe "Embedded form" (frame=f1)`.
- `snapshot frame=f1`: `[e4] textbox "Email"`, `[e5] button "Send"`.
- `act fill ref=e4 text=a@b.test` and `act click ref=e5`: both ok, with no frame argument.
- `read frame=f1`: `sent:a@b.test`. The click changed the DOM of the frame.
- `snapshot frame=f1` again: `*[e4] textbox "Email" = "a@b.test"`.
- `snapshot frames=f1`: the lines of the child under the iframe line.

## Cost rows

- Machine: archMachine. Tool: `tools/js/cost_matrix.sh -a -g 'browser_load|navigation_load|cssom_load'`.
- Base: origin/main `1ec9c25a`, built with `--release --examples -p bare-vex -p bare`. New: this branch before the merge of main, built the same way. Each row is the minimum of 3 `instructions:u` runs under glibc. The jemalloc runs happen only for a row over +0.5% under glibc. No row was.
- Rows chosen: the code touched in the engine is `browser_child.rs` (the `Kids` of the child pages) and `page.rs` (`doc_id`). The rows of those subsystems are the 38 rows of `browser_load`, `navigation_load` (it has the `frames` rows) and `cssom_load`. The drive and mcp crates have no rows.
- Result: 38 rows. Mean change glibc -0.018%. Over under one allocator: 0. Over under both: 0. Failed: 0.
- The largest rises: `navigation_load route 1` +0.073%, `navigation_load iterate 10` +0.044%, `navigation_load iterate 1` +0.042%, `navigation_load frames 10` +0.038%, `cssom_load computed 10` +0.036%. The largest fall: `navigation_load url 1` -0.297%.
- `navigation_load frames 1`: 122,925,353 to 122,903,591 (-0.018%). `navigation_load frames 10`: 1,183,771,301 to 1,184,225,937 (+0.038%).

No row is over the rule. Nothing goes to `cost-debt.md`.

## Not tested

- Windows (the code has no OS code, but no Windows run was made).
- Real sites: Stripe fields, Cloudflare Turnstile, the Gmail account menu.
- The test262 counts (no JS engine file changed).
- The full cost matrix (only the rows of the touched subsystems ran).

## Noticed, not fixed

- A child page whose markup has an iframe fails to load. `install_up` throws, probably because `top` or `parent` is already defined as non-configurable (`browser.rs:1303`, `browser_frames.rs:303`). The frame shows `failed`. Hypothesis, not verified.
- A page with a script-made frame inside a frame did not become ready within 30 s. Not checked on main.
- The `title` property of an iframe is not reflected to the attribute, so the iframe line takes the src as its name.
- The offstage README names no environment variable for a local Bare build.
