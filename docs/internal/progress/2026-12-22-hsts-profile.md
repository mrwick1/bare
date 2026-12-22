# Safety step 2b: the HSTS hosts in the profile

Design: [design-safety.md](../design-safety.md), part 1. Tracker: [daily-browser.md](../daily-browser.md), M4.

## Change

- `hsts.bin` in the profile: host, end of the mark in Unix seconds, and `includeSubDomains`, with the magic and the CRC of the other profile files. A missing or damaged file gives no hosts.
- `Hsts` has a revision that moves at each change, and `export` (only the marks that have not ended) and `import`.
- The window reads the file into its client at start. It writes the file at a tick after a change, and at close.

## Tests

`crates/bare/src/shell_hsts_tests.rs`: the file round trip, and a host that a window learned is upgraded in the next window of the profile. They did not build before the change. `t` passes.

## Cost

One mutex lock and a compare per tick. The file is written only after a change. `cost_rows.txt` has no row of the shell or the profile.

## Not tested

- A crash loses the hosts learned since the last tick. The tick runs often, so the loss is small.
