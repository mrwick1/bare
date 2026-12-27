# FileReader: native bytes for `readAsDataURL` and `readAsBinaryString`

## Problem
`readAsDataURL` and `readAsBinaryString` of a 1 MB file took 4,570 M instructions, about 450 ms and 95 MB. Chrome needs 15 ms. A page that
previews a picked photo (`img.src = reader.result`) paid this for each photo.

## Cause
`shims/filereader.js` built the string with `s += String.fromCharCode(bytes[i])`, one rope cell for each byte, and then `btoa(s)` flattened
it. The loop also called the `String.fromCharCode` and `btoa` that the page may have replaced. Chrome does not see such a replacement.

## Design
`shims/filereader.js` now gives an install function, as `filereadersync.js` does. `browser_shims.rs` calls it with the native
`text(kind, buffer)`. Kind 0 gives one char per byte. Kind 1 gives base64 (`browser_encoding::base64`). Both are O(n) in Rust and charge
`n / 32` steps, as `btoa` does. The events, their order, `abort`, the errors and the type in the URL stay in the JS and did not change.

Rejected: converting 8 KB slices with `String.fromCharCode.apply` and `btoa`. It still costs 75 ms/MB in the engine (w3-bytes report) and still
reads the page's `btoa`.

## Measurements
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. `bare-drive` release with symbols, loopback server, page `fetch`es the file, reads it, logs. 3 runs per cell. Instruction counts
were equal between runs (spread 0). Wall time ran while other agents built: upper bound.

| input (random bytes) | before instr | after instr | before wall (median) | after wall (median) | before RSS | after RSS |
| --- | --- | --- | --- | --- | --- | --- |
| 1 KB data URL | 14 M | 10 M | 88 ms | 65 ms | 19 MB | 18 MB |
| 100 KB data URL | 445 M | 13 M | 104 ms | 60 ms | 26 MB | 19 MB |
| 1 MB data URL | 4,570 M | 43 M | 452 ms | 70 ms | 95 MB | 29 MB |
| 4 MB data URL | 18,202 M | 141 M | 1,629 ms | 102 ms | 321 MB | 56 MB |
| 10 MB data URL | 45,470 M | 333 M | 6,763 ms | 198 ms | 754 MB | 78 MB |
| 1 MB binary string | 4,529 M | 18 M | 630 ms | 97 ms | 88 MB | 25 MB |
| photo upload, 759 KB JPEG, preview in `<img>` | 3,513 M | 263 M | 425 ms | 119 ms | 85 MB | 39 MB |

The fixed part of each row (start of the page, `fetch`) is about 10 M instructions. The in-page read time of 1 MB went from 367 ms to 7 ms.
Old device (`CPUQuota=25%`, 1 MB data URL, 3 runs): before 1.6 / 2.9 / 3.0 s, after 0.10 / 0.15 / 0.16 s (noisy: other builds ran).
Huge input: 10 MB above. Network and storage: not on this path.

## Tests
`browser_filereader_bytes_tests.rs`: data URL and binary string for sizes 0, 1, 2, 3, 4, 8191, 8192, 8193, 16384, 65535, 65536, 65537,
100,000, 300,001 and 1 MiB against an independent base64; all 256 byte values; empty files and the type; `File.slice` types; event order
and `readyState`; `abort` and a read after it; the enumerable methods and the tag. All pass on the old code except the test with a page that
replaced `btoa` and `String.fromCharCode` (the old code gave `data:t/x;base64,Y`, Chrome gives the real data). The old `FileReader` and
`FileReaderSync` tests pass.

## Other per-byte loops in the shims (not changed)
- `shims/clipboard.js:193`: `bin.charCodeAt(i)` for each byte of a pasted image. Reverse direction (string to bytes), needs another native. Rare path.
- `shims/filereadersync.js:14`: 8 KB slices with `fromCharCode.apply`, then `btoa`. Not per byte, but it reads the page's `btoa`. The same native would fix it.
- `shims/eventsource.js:85` and `shims/streams.js:540`: one `charCodeAt`, not loops.

## Not tested
A real file chooser (`input type=file`), Chrome on the same machine, `readAsDataURL` of a Blob above 64 MB, the idle-machine wall time.
