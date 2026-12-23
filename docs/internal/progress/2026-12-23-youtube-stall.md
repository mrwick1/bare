# YouTube stall check (2026-12-23)

The first real-window check (2026-12-23-youtube-check.md) showed one stall of about 5 s. This file records the search for its cause.

## Method

- Headless run of dQw4w9WgXcQ for 75 s with a log of each append, the buffered end, and each 500 ms with no clock change.
- Three real-window runs with temporary logs: main-thread ticks over 100 ms, paints over 100 ms, gaps between frames over 300 ms, gaps between shown video frames over 300 ms, an empty frame queue, and audio clock steps back over 50 ms or a latency over 400 ms.
- One window run with 32 busy loops on 16 cores for 40 s. One window run with the mirror window on, as in the first check.

## Results

- Headless: the buffer stays 5 s to 90 s ahead of the clock. The clock never stops.
- Window: about 6.5 min of play in total. No stall. The only logged gaps are in the first second of play (up to 840 ms). After that: no main-thread tick over 503 ms, no frame gap, no video gap, no audio clock step.
- The CPU load test: no stall. Ticks grow to about 135 ms.

## Cause

Not found in Bare. Hypothesis: load on the machine. During the first check the 15 min load average was about 40 on 16 cores and 26 GiB of swap was in use.

## Not tested

- Play under memory pressure.
