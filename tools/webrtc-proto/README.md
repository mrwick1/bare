# WebRTC core prototypes

Loopback 1:1 audio calls, used to choose the WebRTC core (`docs/internal/design-webrtc.md`). Each crate is outside the Bare workspace.

- `base-loop`: the same UDP traffic with no WebRTC. The baseline.
- `str0m-loop`: `str0m` 0.26.0. Features: `rust-crypto` (default), `openssl`, `aws-lc`.
- `rtc-loop`: `rtc` 0.21.5. Features: `ring` (default), `aws-lc`.

Each peer sends one 120-byte packet every 20 ms for `SECS` seconds (default 30) after it connects. The binary prints the connect time, the packets sent and received, and the peak memory (`VmHWM`).

```sh
cd tools/webrtc-proto/rtc-loop
CARGO_TARGET_DIR=/data/bare-tmp/proto-rtc cargo build --release
SECS=30 perf stat -e instructions:u /data/bare-tmp/proto-rtc/release/rtc-loop
```

Use a separate `CARGO_TARGET_DIR` for each feature set.
