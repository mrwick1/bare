# Teams on arjun-e16: census and WebRTC design (2026-12-23)

## Run

- Machine: arjun-e16 (openSUSE Tumbleweed, Hyprland). Bare at `86e110cf`.
- Window run: an offstage screen, 1280x800, with its mirror on workspace 6. Profile: a copy of `default`.
- Headless probe: `bare-drive --profile teams-drive` with a copy of the same profile.
- Typing was only in the "Arjun P (You)" chat. No message was sent.

## Results

| Area | Result |
| --- | --- |
| Start | Teams loads the chat list, a group chat and the self chat. |
| Call dialog | "You can't receive or make calls right now." shows at start. Cause: Bare has no WebRTC, `mediaDevices` or `AudioContext`. |
| Dialog place | The dialog was on the left at full height. Fixed by #1388. |
| Focus | The call dialog takes the focus from the message box. The probe found `document.activeElement` on the dialog close button (`windowing-dialog-renderer-close-btn`). Bare then leaves insert mode, and typed letters run as shortcut keys. In one run they followed a hint link out of Teams. |
| Typing | One letter was lost at the start of a typed text ("bare" became "bre"). Cause not known. Hypothesis: the editor swaps its element on the first key. |
| Audio card | A shared audio file shows "Loading..." and does not load. Not checked further. |
| Icons | The icons of the "Quick views" list do not show. Not checked further. |

## Decision needed

The call dialog and the focus loss go away only when the calling check passes. The design for that is `docs/internal/design-webrtc.md`. It waits for the owner's review.

## Not tested

- A real call.
- Teams in a meeting.
