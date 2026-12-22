# Safety step 3: the HSTS preload list

Design: [design-safety.md](../design-safety.md), part 1. Tracker: [daily-browser.md](../daily-browser.md), M4.

## Change

- `tools/hsts_preload.py` makes `crates/net/src/hsts_preload.bin` from Chromium's `transport_security_state_static.json` (BSD licence). The input was fetched on 2026-12-22 from the Chromium main branch: 98,069 `force-https` entries.
- The table: keys in reversed label order (`com.github`), sorted, in blocks of 32 with front coding, and a block index. 1,038,701 bytes in read-only data.
- `Hsts::wants_https` looks at the table first: the host itself, or a parent with "include subdomains". A lookup is a binary search on 3,065 blocks and a scan of one block, with no heap use but one key buffer. It runs only for `http://` URLs.

To update the list: download the JSON file again and run the script.

## Tests

`crates/net/src/hsts_tests.rs`: hosts on the list (`github.com` and a subdomain, the `dev` and `app` TLDs, `gmail.com` with no subdomains, `wikipedia.org`), hosts not on it, and the order of all 98,069 keys. They did not build before the change. `t` passes.

## Cost

- The release binary grew from 22,482,024 to 23,615,432 bytes (+1.08 MiB, the table).
- Idle RSS of `example.com` in the window (nested Hyprland, 2 rounds of 3 runs each, the two builds taken in turn): before 20,576 to 20,988 kB, after 20,164 to 21,140 kB. No change above the noise. The table is in read-only data, and an `https://` page does not read it.
- `cost_rows.txt` has no network row.

## Not tested

- The time of a lookup was not measured. Hypothesis: under 2 µs (12 compares and a scan of 32 short keys).
