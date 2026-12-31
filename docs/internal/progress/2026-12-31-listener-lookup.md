# Look a listener up by its place in the order of ids (2026-12-31)

A dispatch looks each listener up again before its turn, because an earlier listener can remove or replace it. The lookup walked the whole list, so one event
cost O(listeners x listeners). The Teams data worker has more than 1,000 listeners on its global. In a profile of view switches, 1,340 of the 1,896 samples of
its event dispatch were in this walk. The list is always in the order of the ids, so the lookup is now a binary search.

## Result

MacBook (M1 Pro), Teams, 5 switches in each direction for each run, 6 alternating pairs. Both sides are `feat/jit-j2` (`5e019b131`) with `BARE_JIT=on`.

- CPU time of the process in the switches: 19.5 s to 17.8 s, mean difference -1.6 s (standard error 0.3).
- Calendar to chat: 589 ms to 572 ms, mean difference -23 ms (14). Not proven.
- Longest stall and sum of stalls: no gain. One run with the fix had a stall of 1.8 s. Its cause is not known.

## Tests

`browser_listener_order_tests.rs` checks removed, replaced and added listeners in one dispatch. It also passes without the change: it guards the order. The event, handler,
abort and worker tests: 105 passed, 0 failed, 5 ignored.

Not tested: the same measurement on main without the JIT, the cost rows, the full suite.
