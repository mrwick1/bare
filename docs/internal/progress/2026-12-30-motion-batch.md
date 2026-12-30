# The transition and animation events of one time are one step

Follow-up of `2026-12-30-kind-last.md`. When a listener of `transitionend` changed the page (a framework that sets a state, a class that is removed), the task of the next
transition styled the whole page again to see if its element still exists. N ends with such a listener cost N times the page.

Chrome updates its animations once for a frame, and then sends all the events. A listener of the first event does not take back the second one, also when it removes the second
element. Bare sent `transitioncancel` there.

Now the first task of a time looks at the page and notes the time (`State::step`). A task that was due by then sends its event and does not look again. A transition that ended by
then cannot be cancelled. The cancel events of one change come in the order of the starts. They had the order of a hash map.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 4efc4799c. Instructions of the whole load, 3 runs, spread below 8% (the clock is real, so the frames differ).

| Page | before | after |
|---|---|---|
| 2,000 opacity transitions, 4 times, the listener sets an attribute | 35,309 M | 851 M |
| 500, the same | 2,402 M | 242 M |
| 2,000 with no listener | 702 M | 704 M |
| 600 keyframe animations | 694 M | 697 M |

The last two pages took 32,662 M and 13,278 M before `2026-12-30-kind-last.md` (1 run).

No cost row runs a transition or an animation.

## Checks

- `browser_motion_batch_tests.rs`: a listener removes and hides the next elements, with and without a read of the layout; an animation loses its name in the step of its end and starts again; 300 ends with a listener
  that changes the page need fewer than 40 styles. Chrome 159 gives the same order of events and the same values.
- 276 tests of `bare` (transitions, animations, observers, computed styles, settle rules), with the 600 random changes of `browser_motion_walk_tests.rs`.
