# Evacuation of sparse heap blocks: Teams (2026-11-30)

Track: Teams idle PSS (`design-read-set-memory.md` 3.1), design step 1, stage C. Stages A and B: `2026-11-30-evacuate.md` (PR #1194). Result: evacuation cuts the idle PSS by 69 MiB (mean of 3), under the bar of 100 MiB. The chat switches are slower. The default stays off.

## Method

- Machine: archMachine, AMD Ryzen 9 5900HX (16 threads), load average 1 to 6 during the runs.
- Binary: one release `bare-drive` of branch `trim/evacuate` (b1daab7d, base fb3c2620) with the probe `/data/bare-tmp/trim/gcx-probe.patch` (measurement only, not merged). The same binary ran all 6 runs, with `BARE_GCX=1` in all of them.
- Script: `/data/bare-tmp/gc-agent/measure-teams.sh` (load, open a chat, 5 min idle, 3 chat switches). The runs went in pairs, one with `BARE_EVAC=1 BARE_EVAC_LOG=1` and one without, at the same time.
- Switch time: the sum of the step times of lines 12+13, 16+17 and 19+20 of the step file.
- Heap resident − live: the sum over all heaps at the idle end, from the probe (`gcx.py`).
- Evacuation pause: the `us` field of the `evac:` lines.

## Results

| Run   | Idle-end PSS (MiB) | Peak PSS (MiB) | Heap resident − live (MiB) | Switch ms (3 switches) | Switch sum (ms) | Steps |
| ----- | -----------------: | -------------: | -------------------------: | ---------------------- | --------------: | ----: |
| off 1 |              1,075 |          1,228 |                        248 | 6,055 / 2,224 / 280    |           8,559 | 21/21 |
| on 1  |              1,024 |          1,222 |                        198 | 6,379 / 3,480 / 1,034  |          10,893 | 21/21 |
| off 2 |              1,092 |          1,227 |                        212 | 181 / 5,749 / 1,730    |           7,661 | 21/21 |
| on 2  |              1,015 |          1,213 |                        218 | 492 / 5,818 / 3,088    |           9,398 | 21/21 |
| off 3 |              1,075 |          1,222 |                        255 | 490 / 5,414 / 2,052    |           7,956 | 21/21 |
| on 3  |                997 |          1,139 |                        176 | 472 / 5,450 / 2,710    |           8,632 | 21/21 |

Means: idle 1,012 MiB on against 1,081 MiB off (−69 MiB). Peak 1,191 against 1,226 MiB. Resident − live 197 against 238 MiB. Switch sum 9,641 against 8,059 ms (+1,582 ms).

Evacuation, runs on 1 to 3:

| Run  | Host collections | With a move | Moved (MiB) | Freed (MiB) | Pause p50 (ms) | Pause max (ms) | Pinned / sparse at the moves |
| ---- | ---------------: | ----------: | ----------: | ----------: | -------------: | -------------: | ---------------------------: |
| on 1 |              774 |          27 |          98 |         428 |           37.3 |           79.1 |                          55% |
| on 2 |              705 |          25 |          86 |         388 |           41.4 |           83.6 |                          56% |
| on 3 |              750 |          24 |          92 |         416 |           34.2 |           80.8 |                          52% |

- "Freed" is the sum over all moves. The heaps grow again between the moves, so the idle cut is much smaller than the freed sum.
- Over all host collections with at least 4 MiB of sparse blocks, 90% to 91% of the sparse bytes are pinned. After the first moves, the sparse blocks that stay are mostly pinned.
- Each run made 2 moves during the switches, on a second large heap (not the main one), at 54 to 79 ms each.

## The bars

| Bar                                       | Result         | Pass |
| ----------------------------------------- | -------------- | ---- |
| Net idle cut ≥ 100 MiB (mean of 3)        | 69 MiB         | no   |
| No evacuation pause over 300 ms           | max 84 ms      | yes  |
| Chat switch not slower than 100 ms (mean) | +1,582 ms      | no   |
| 21/21 in all runs                         | 21/21 in all 6 | yes  |

The default stays off. The hot/cold split (brief item 6) was not built: it waits for items 1 to 5 to pass.

## What pins the blocks

A seventh run (on, same commit plus a probe that stores the source of the first pin in each block header) gave 1,029 MiB idle, 21/21. The pinned bytes of sparse blocks by source:

| Source                                                   | All collections | At the moves |
| -------------------------------------------------------- | --------------: | -----------: |
| Root (`Marker::value`: frames, realm roots, host traces) |             49% |          42% |
| Block holds an atom or a symbol string                   |             48% |          41% |
| Live weak-table key                                      |              1% |          11% |
| Weak holder (`Live::value`: host owners and others)      |              1% |           4% |
| Prototype of a live shape                                |              0% |           1% |

No single source pins more than half of the candidate bytes, so the STOP rule of the brief does not apply. The two large sources are atoms (the atom table and the shapes name them by address) and roots. Hypothesis: most roots are host traces of DOM wrappers. The probe did not split the roots further.

## Causes (hypotheses)

- Small cut: the sparse bytes that can move are few. At the idle end, 90% of the sparse bytes are pinned, and the gain rule (freed ≥ moved + 4 MiB) skips small heaps.
- Slower switches: each move clears all inline caches of the realm, so the next run of the chat code warms them again. The 2 moves during the switches also add 54 to 79 ms each. Not measured apart.

## Next options (not built)

- Atoms: move the atoms too, and rehash the atom table and fix the shape keys. This touches every shape and is a design change.
- Roots: split the root source (stack, realm, host) to find the main holder.
- Caches: fix the slot addresses in the inline caches instead of clearing them.
- Hypothesis: none of these reaches the bar on its own. The atom and root pins together hold about 83% of the pinned bytes at the moves, so both must go before the cut can grow much.

## Not tested

- Windows and macOS: no run.
- Only Teams was measured. No other journey ran with `BARE_EVAC=1`.
