# 2026-12-23: WebRTC step 1, crate `bare-rtc`

Step 1 of `docs/internal/design-webrtc.md` (draft 6).

## What is built

- Crate `crates/rtc` (`bare-rtc`) on `rtc` 0.21.5 from crates.io with `crypto-ring`, no patch.
- One call thread (`bare-call`) owns all peer connections and their sockets. It sleeps in one `rustix::event::poll` on a wake socket and all connection sockets. The timeout is the earliest `poll_timeout` of any connection. With no connection, it waits with no timeout.
- The wake socket is a UDP socket connected to itself on 127.0.0.1. It works on every OS that has `poll`.
- Messages: `Cmd` (open, add audio, offer, answer, set local, set remote, add candidate, send RTP, permit, close) and `Event` (description, candidate, state, RTP, error), over `std::sync::mpsc`.
- Address filter (`filter.rs`): refused (loopback, link-local, unspecified, multicast, broadcast, IPv4-mapped forms), private (RFC 1918, `100.64.0.0/10`, `fc00::/7`, passes only after permission), public. It runs on every inbound datagram before `handle_read`, so `rtc-ice` cannot learn a peer-reflexive candidate from a refused address. It also runs on `AddCandidate`; a candidate with a name (mDNS) is dropped.
- A loopback host candidate for tests only (`Open { loopback: true }`).

The crate is not linked into the `bare` binary yet. Step 2 links it behind `BARE_WEBRTC=1`.

## Tests

`cargo test -p bare-rtc` on archMachine: 6 passed.

- `rtc_loopback_tests.rs`: two connections on one call thread negotiate, connect, and send 50 Opus-sized RTP packets each way. All 100 arrive.
- `rtc_loopback_tests.rs`: with the default filter, loopback datagrams never reach ICE, and the connections do not connect in 2 s.
- `rtc_filter_tests.rs`: the address classes and the permission rule.

## Cost

No change to the `bare` binary or to any cost row: the crate is not linked yet. `Cargo.lock` gains the `rtc` dependency tree (140 packages). The binary growth is measured in step 2 against the +5.0 MB limit.

## Not done in this step

- The 30 s idle exit of the call thread. Step 2 adds it with the page side.
- Packets that `rtc-turn` takes out of TURN messages. Step 3 adds the filter there.
- No test on Windows.
