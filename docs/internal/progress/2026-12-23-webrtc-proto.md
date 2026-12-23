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

## Draft 3: RTCP interceptors

`rtc-loop` now reads `RTCP=1` to add `register_default_interceptors`. archMachine, load average under 1.7, 3 runs of 30 s, `perf stat -e instructions:u`.

| Build | 30 s call | `SECS=0` | Per second | Peak |
| --- | --- | --- | --- | --- |
| `rtc` + `ring`, no RTCP | 95.4M, 95.5M, 96.0M | 6.8M | 3.0M | 6.6 MiB |
| `rtc` + `ring`, `RTCP=1` | 115.3M, 115.4M, 115.8M | 7.2M | 3.6M | 6.6 MiB |

`str0m` sends RTCP by default and costs 4.7M per second. `rtc` with RTCP stays cheaper.

## Draft 4: binary size with LTO

Stripped sizes, archMachine. `RTCP=1`, 3 runs of 30 s.

| Profile | `base-loop` | `rtc-loop` | Growth | Instructions | Peak |
| --- | --- | --- | --- | --- | --- |
| release (no LTO) | 391,800 | 5,397,232 | +5.0 MB | 115.3M, 115.4M, 115.8M | 6.6 MiB |
| fat LTO, cgu 1, opt 3 | 351,512 | 4,288,616 | +3.9 MB | 97.7M, 97.8M, 97.7M | 6.2 MiB |
| fat LTO, cgu 1, opt s | 333,272 | 3,332,984 | +3.0 MB | 108.0M, 108.1M, 107.9M | 5.4 MiB |

## Council scores

| Round | Draft | Opus 5.6 | GPT-6.3 | Gemini 4 | Result |
| --- | --- | --- | --- | --- | --- |
| 1 | 1 | 6 | 5 | 6 | echo plan blocked by the sandbox; `rtc` not compared |
| 2 | 2 | 7 | 7 | 7.5 | edited SDP, one-socket wait, audio delay, remote audio path |
| 3 | 3 | 7.5 | 7 | 8 | CN edit, old renderer, echo source fact, `turns:` TLS |
| 4 | 4 | 8 | 8 | 8.5 | all three: approve step 1 |

Draft 5 has the round 4 fixes. No browser code is built.
