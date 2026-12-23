# Teams call: video in both directions

Follows `2026-12-23-rtc-video-receive.md` and `2026-12-23-rtc-camera-send.md`.

## Result

A real Teams meeting on arjun-e16 with two Bare sessions (`BARE_WEBRTC=1`) has video in both directions.

- The organizer (signed in) uses `/dev/video0` with an ffmpeg `testsrc` feed with the label "ORG".
- The guest (anonymous) uses `/dev/video9` (v4l2loopback) with an ffmpeg `smptebars` feed with the label "GUEST".
- The guest stage shows "ORG". The guest self view shows "GUEST".
- The organizer stage shows "GUEST". The organizer self view shows "ORG" (mirrored, as Teams mirrors a self view).
- A dump of one decoded remote picture on each side gives the far side's feed.

A screenshot after the organizer leaves shows the guest's own video, mirrored, on the full stage. This is the Teams layout for a participant who is alone. It is not a defect.

## Changes

### Call thread (`crates/rtc`)

- Server-reflexive candidate: the thread asks the STUN server for the public address and adds an `srflx` candidate (`reflexive()`).
- Answerer transceivers: `AddTransceiver` has a `remote` flag. A transceiver that the remote offer made is reused through `add_track`. The thread does not add a second one.
- `filter_sdp` removes `a=rid:` and `a=simulcast:`. The thread sends one layer only.
- Remote video: each video receiver has a `Remote` with `shown` and `pli`. The thread sends a PLI each second until the first picture comes out of the decoder.
- A video stream with no `OnTrack` event (Teams to the organizer) gets a `Remote` from its receiver track id.
- `Conn::keyed`: the camera makes a key frame when a connection first sends the camera.

### Page side (`crates/bare`)

- `shims/webrtc.js`: when a media section has no `a=msid:` line, the track event reads `a=ssrc:N msid:STREAM TRACK`, as Chrome does. Teams sends only that form. Before, `event.streams` was empty. Teams then failed with "Cannot read properties of undefined (reading 'getModality')" and did not subscribe the remote video.
- Earlier shim changes: the transceiver `remote` flag, `bind()` reuse, and the time of the remote video events.

### Selector matching (`crates/css`, `crates/bare`)

The guest page stopped at 00:04 in the call. Teams ran a selector with more than 5 descendant or later-sibling combinators. `Dom::selectors` returned `Limit(Host("dom-selector-complexity"))`. `Survive` treats a host limit as fatal, so the session ended, and no timer, frame or render ran after that.

- `matching.rs` now uses the result states of Servo and WebKit (`Walk`: `Matched`, `TryLaterSibling`, `TryAncestor`, `Failed`). A failed descendant step does not try a higher ancestor for a compound that cannot match there. The walk is linear in the depth of the tree for each combinator, not exponential.
- The cap `backtracking(s) > 5` is removed (CLAUDE.md: a limit that protects against a slow algorithm is a design problem).
- `chain_work` gives the cost from the new bound: `compounds * (2 * (depth + 1) + siblings)`.

## Tests

- `crates/css/src/matching_chain_tests.rs`: 5 tests (child-step retry, sibling-step retry, later-sibling chains, child under sibling, a long descendant chain at depth 40).
- `crates/bare/src/browser_selector_chain_tests.rs`: a 7-compound descendant selector in a tree of 200 nested `div`s. It failed before the fix with `Limit(Host("dom-selector-complexity"))`.
- `crates/bare/src/browser_webrtc_ssrc_msid_tests.rs`: the track event reads the ssrc msid. It failed before the fix (`"video "`).
- `browser_tests.rs` `selectors_lookups_and_errors`: three complex selectors now match as Selectors 4 says, and do not fail with the cap.
- `crates/rtc/src/reflexive_tests.rs`, `crates/rtc/tests/rtc_answer_direction_tests.rs`, `browser_webrtc_remote_video_tests.rs`.
- `t`: 11 test files, all pass. `cargo test -p bare-rtc`: all pass. `bare --lib browser_webrtc`: 7 pass. `bare-css --lib matching`: 29 pass.

## Not tested

- The cost rows of the selector matcher change (`cost_matrix.sh -g` for css). Not measured.
- test262 counts. The change touches no Vex code.
- Simulcast and more than two participants.
- Windows.
- The organizer process sometimes exits with SIGSEGV at the end of a call. This is the Vex GC defect filed before ("Bare segfaults in the Vex GC (collect reads a bad CellHeader) during a Teams video call").
