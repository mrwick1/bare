# Starting many CSS animations is linear

## Problem
A page of N `div.a{animation:k 10s infinite}` costs 217 k instructions for each element up to about 2,000. From 2,500 the cost grows with N squared:
N=3,000 took 3.8 to 12.7 G, N=4,000 took 2 to 354 G (wall time 33 to 60 s). At more than 4,096 animations the page ended with `Fatal(Limit("motion-live"))`.

## Cause
`motion_task` ran `cascade_now` for every start, iteration and end task. A cascade with no change of the page still samples the animations
(`motion_before` -> `motion_sample(false)`). A sample is due each 16 ms of the clock. It writes the new value of each animated element, and each
write restyles that element. With the real clock, when one sample of N elements takes more than 16 ms (N about 2,500), the next task finds a sample due
again: N tasks x N restyles. The time of the samples changes with the load of the machine, which is why the cost changed from run to run.
The cascade is needed in a task only to find a cancelled element, and that needs a change of the page (`motion_key`).

## Design
- `motion_task` runs the cascade only when `motion_key_changed`. A read of a style, a rendering step and a layout take the sample as before.
- The events keep their order and their time: they come from the scheduler tasks. A cancel is still found by the first task or frame after the change.
- Over the bound (`MAX_LIVE`, 8,192 = 4,096 animations, each counts twice): the animation or the transition is ignored. It shows nothing and fires no event.
  The page goes on. An ignored animation is marked as finished for its element, so the next cascade does not make its tracks again.
- Rejected: share the parsed `@keyframes` for all elements. After the fix, the parse (`declarations_in`, `parse_declaration`, tokenizer) is
  about 8% of the start (perf, N=2,000), not the 35% of the first profile (that profile held the time of the restyles of the bug).
  The rest is the style of each element for each step, which depends on the element. A cache by name needs a key for the rule set. Not worth about 8%.

## Cost of one live animation
About 214 k instructions to start (about 70 us) and about 1.7 KB of peak memory (RSS 18.1 MB at 1 element, 24.9 MB at 4,000, 25.9 MB at 6,000 with
4,096 live). It costs no more after it starts, until a read or a frame samples it (about 2 k instructions for each sample). At the bound
(4,096 animations): 0.86 G instructions and 7 MB. If the owner wants Chrome's behaviour for more, `MAX_LIVE` = 32,768 (16 k animations) costs about 3.5 G instructions and 28 MB. I did not raise it.

## Measurements
Machine: archMachine (Ryzen 9 5900HX), shared with other builds. `perf stat -e instructions:u`, 3 runs. Page of N `div.a`, one `offsetHeight` read, a 300 ms timer. Script `m.sh`, pages `pages/ap_N.html`.

| N | old instr (3 runs) | new instr (3 runs) | old wall | new wall |
|---|---|---|---|---|
| 1 | 8.4 M x3 | 8.4 M x3 | 0.33 s | 0.32 s |
| 100 | 28.8 M x3 | 28.7 M x3 | 0.33 s | 0.33 s |
| 1,000 | 219.6 M x3 | 218.6 to 218.9 M | 0.38 s | 0.38 s |
| 2,000 | 1,607 / 1,760 / 2,311 M | 428.6 to 429.3 M | 0.41 to 0.52 s | 0.35 to 0.40 s |
| 3,000 | 3,816 / 12,185 / 12,657 M | 638.6 M x3 | 0.71 to 2.43 s | 0.37 s |
| 4,000 | 1,956 / 210,025 / 354,077 M | 855.0 to 855.2 M | 0.39 / 33 / 60 s | 0.39 s |
| 4,200 | 403 M, page ended (Fatal) | 858 M, page lives | n/a | 0.44 to 0.51 s |
| 6,000 | page ended | 1,055 to 1,057 M | n/a | 0.52 to 0.57 s |

Peak RSS: 4,000 elements 25 to 28 MB old, 25 MB new. With a CPU quota of 25% (old device), wall time: N=3,000 old 1.5 to 2.1 s, new 0.5 to 0.6 s; N=4,000 new 0.82 to 0.86 s.
Ordinary page (1,500 list items, 81.2 M): 81.3 M new (+0.1%). Below about 1,000 animated elements there is no change in cost (the win is for large lists).

Second measurement, 3 runs: 3,000 elements 12,644 / 20,188 / 25,393 M old and 636.8 to 637.2 M new; 6,000 elements 422 M old (the page ended) and
1,053 to 1,054 M new.

## Tests (`browser_motion_start_tests.rs`)
- The event log (type, target, name, `elapsedTime`, order) for 1, 50 and 500 elements: delays and iterations; negative delays and a pause; cancel by class change and
  removed elements; infinite animations with a listener that changes styles and reads a box. The log hashes (`GOLD`) come from the old code. The log of a cancel
  set is compared as a set, because the order of cancels at one time follows a hash map of the page and changes between runs (also in the old code).
- A count of the values that the page wrote into elements while N infinite animations start 20 ms apart: old 6,550 at N=100 and 86,200 at N=400 (13x for 4x),
  new at most 4 x N.
- More than the bound: the page lives, and the ignored animations do not start again.
- Existing: `browser_transition_tests`, `browser_animation*`, `browser_anim_event_tests`, `browser_style_tests`, `browser_motion_draw_tests`.

## Not tested
A window page with frames (the drive has none): the sample is taken by a frame there. An animation that itself changes the size of a container: the cancel of an animation inside it
is found at the next read or frame. Any other new container size moves the revision of the document (`set_containers`), so it is in the key. Real Chrome parity above 4,096 animations (we ignore them).
