# WebRTC core prototypes and design draft 2 (2026-12-23)

## What

- `tools/webrtc-proto/`: loopback 1:1 audio prototypes on `rtc` 0.21.5 and `str0m` 0.26.0, and a baseline with no WebRTC.
- `docs/internal/design-webrtc.md` draft 2, after council round 1.

## Results

Machine: archMachine, load average about 12 during the runs. 3 runs of 30 s each. `perf stat -e instructions:u`, peak memory from `VmHWM`, stripped release binaries.

| Build | Instructions (3 runs) | Setup only | Peak memory | Binary |
| --- | --- | --- | --- | --- |
| `base-loop` | 3.25M, 3.46M, 3.45M | - | 2.6 MiB | 0.39 MB |
| `rtc` + `ring` | 91.0M, 91.1M, 90.9M | 6.8M | 6.6 MiB | 5.28 MB |
| `rtc` + `aws-lc-rs` | 544.8M, 543.5M, 545.4M | 458M | 7.6 MiB | 7.43 MB |
| `str0m` + `rust-crypto` | 615.1M, 614.7M, 612.6M | 474M | 8.9 MiB | 7.22 MB |
| `str0m` + `openssl` | 187.1M, 187.1M, 189.1M | 45M | 14.3 MiB | 3.54 MB |

`str0m` with `rust-crypto` still builds `aws-lc-sys` (through `dimpl` and `rcgen`). `rtc` has no `tokio` in its tree.

## Decision proposed

`rtc` with `ring`. The owner reviews draft 2 before any browser code is built.

## Not tested

- Real Opus, audio devices and echo cancellation. The prototypes send fixed bytes.
- TURN and packet loss.
- Wall time on an idle machine.
