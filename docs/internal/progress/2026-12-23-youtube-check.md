# YouTube real-window check (2026-12-23)

Build: origin/main after #1380, release, sandbox on.
Screen: offstage, 1280x800. Video: dQw4w9WgXcQ (3:33).

## Results

- Sound: the audio stream runs on the screen's sink 4.4 s after the launch.
- Play: video frames change in each of 60 samples at 1 per second, except for 5 samples in a row (a stall of about 5 s).
- Ads: no ad shows. The player data has no ad members (#1380).
- Pause: a click on the video pauses at 1:56.
- Seek: a click on the progress bar moves play to 0:52. Play and sound resume, and frames change in each of 15 samples.

## Not tested

- The cause of the 5 s stall (hypothesis: the data was not appended in time).
- Seek with the keyboard.
- Ads stitched into the stream by the server.
