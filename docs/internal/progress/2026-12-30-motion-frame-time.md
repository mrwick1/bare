# The time of the animations stands still in a task

On the live clock, two reads in one script could give two moments of one animation. A slow script could also give two animations that it starts together two start
times. A test that measured a panel and the board next to it saw gaps of up to 16 px, and Chrome shows none.

The cause: the time moved when 16 ms had passed since the last read, also in the middle of a script. The CSS animations and the script animations also had two
clocks.

Now a task, a frame or a script of the driver asks for the time once (`motion_time`), and it holds until that task ends. Transitions, CSS animations and
`element.animate()` start and show at that one time. The virtual clock does not change: it moves with each task, and a sample still holds for 16 ms.

## Numbers

Machine: archmachine (16 threads). Base `94a180ca3`.

- Three new tests on the live clock (`browser_motion_still_tests.rs`) fail on the base. Before: two things that one script starts are 59 px apart, at 1000 px a second.
- 30 cost rows (`animate_load`, `style_load`, `handler_load`, `web_apis_load`, `platform_load`), user instructions, minimum of 3 runs, glibc: from -0.084% to +0.115%,
  mean +0.004%. No row is over the rule.

Not tested: the full test suite, WPT, and the whole-browser load journeys.
