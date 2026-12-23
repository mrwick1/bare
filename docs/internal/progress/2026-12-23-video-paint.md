# M5 step 8: video frames in paint

Tracker: [daily-browser.md](../daily-browser.md), M5.

## Change

- `Browser::media_frames` gives each `<video>` with a player its newest frame as its document picture (`Document::set_image`). It runs at each page tick.
- While a video plays, the page ticks every 8 ms, so a new frame shows within 8 ms of its time.
- Paint draws the picture of a `<video>` as it draws an `<img>`. `object-fit: fill` (the initial value) acts as `contain`: the video keeps its aspect ratio.

## Real-window check (offstage screen, 2026-12-23)

`bare --window https://www.youtube.com/watch?v=jNQXAC9IVRw`, with the sandbox on. The video plays: the frames move (6 s watch, every frame changed). The sound server has one running stream from Bare. A headless run plays the 19 s video to `ended`. `https://www.youtube.com/watch?v=dQw4w9WgXcQ` plays too (13.6 s after 15 s).

## Tests

`crates/bare/src/browser_media_frame_tests.rs` (1 test). It failed before the change (no `media_frames`). `t` passes.

## Cost rows

`platform_load|browser_load`, 22 rows: mean +0.009%. `bare-stress`, 180 rows: max +0.023%. No row is over the rule.

## Limits

- Each frame is a new document picture. It is laid out and painted again. Hypothesis: the cost is small at YouTube's default sizes; not measured.
- The frame is decoded at the video size, not at the box size.
