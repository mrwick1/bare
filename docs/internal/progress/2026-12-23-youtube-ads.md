# M6 for YouTube: cut the ads from the player data

Tracker: [daily-browser.md](../daily-browser.md), M6.

## Change

A YouTube ad is a video from the same servers as the content. The host list (`blocklist.rs`) cannot stop it. The player plays the ads that its player data lists: `adPlacements`, `playerAds`, `adSlots` and `adBreakHeartbeatParams`.

- New `bare_net::adprune`. For a 200 reply from a YouTube watch, shorts or embed page, or from the `player`, `next` or `reel` API, the client reads the body whole and cuts those members from the JSON text. The player then schedules no ad. uBlock Origin does the same in JavaScript (`json-prune`).
- `BARE_TRACKERS=allow` turns it off, with the host list.

## Check

`https://www.youtube.com/watch?v=dQw4w9WgXcQ`, headless, `bare-drive`:

| | Before | After |
|---|---|---|
| `ytInitialPlayerResponse.adPlacements` | 1 (`AD_PLACEMENT_KIND_START`, a preroll) | 0 |
| `#movie_player.ad-showing` after 15 s | false | false |
| `currentTime` after 15 s | 13.6 s | 13.6 s |

Before the change, the preroll did not play only because its ad hosts are on the host list. Hypothesis: YouTube can fall back to other ad paths. The cut removes the schedule itself.

## Tests

`crates/net/src/adprune_tests.rs` (5 tests). They failed before the change (no module). `t` passes.

## Cost rows

`loader_load|fetch_load|navigation_load|resources_load|xhr_load`, 38 rows: max +0.302% (`resources_load small 1`), mean -0.017%. No row is over the rule.

## Limits

- The watch page is read whole before the parser gets it.
- Server-stitched ads (ads inside the content stream) are not cut. Not seen on the tested videos.
