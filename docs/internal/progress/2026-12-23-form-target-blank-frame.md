# Form target names a blank iframe (2026-12-23)

## Problem

PR #1401 loads a form reply in the iframe that the form `target` names. It found only iframes that have a child page. A blank iframe (no http(s) `src`) has no child page. Teams uses a blank iframe for its file preview, so the tab still went to SharePoint `embed.aspx`.

## Change

`Kids::submit_to` looks for a connected iframe with the name when no slot has it. It makes a slot for that iframe, with the form body. The usual bounds of child pages apply.

## Tests

- `browser_child_form_target_tests.rs`: a new case posts to a blank named iframe. It failed before the change (the sink loaded as the top page) and passes now.
- On arjun-e16, Teams (headless, `BARE_WEBRTC=1`) stays on `https://teams.cloud.microsoft/` 60 s after load. Before, it went to `embed.aspx`.

## Not done

- The tree walk does not enter shadow trees.
- No cost rows run. The walk runs only for a form submit with a frame target.
