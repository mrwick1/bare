# A console call with many arguments does not stop the page

2026-12-29

A console call with more than 64 arguments was a fatal limit. airbnb.com makes such a call while it starts. Then the page stopped: its scripts and its requests ended, and the homes never came. `diag` said `the page stopped: Limit("Host(\"console-args\")")`.

The call comes at a point that depends on the time. The faster the page starts, the more often it stopped: 1 of 3 and then 4 of 4 loads with the faster cascade of the next change, and 0 of 7 without it.

Now Bare keeps the first 64 arguments of a call, drops the rest, and the page goes on. The memory bound is the same.

Tests: `browser_console_tests`, and two tests of `browser_loader_tests` that used this limit as their example now use another one.
