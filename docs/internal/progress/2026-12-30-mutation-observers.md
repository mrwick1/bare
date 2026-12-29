# A change visits only the mutation observers that it concerns

A page can have thousands of `MutationObserver`s, one for each component. Three steps walked all of them:

- `disconnect` walked the registrations of all nodes to find its own. A list of N components that goes away cost N x N.
- After each removal of a node, an observer with `subtree` also watches the removed node until the next delivery. To end that, the delivery walked all registrations again for each observer:
  observers x registrations, for one removed node.
- Each delivery visited all observers to find those with a record.

Now each observer keeps the list of its nodes, and the document keeps the list of the observers with something to deliver. A change costs what it concerns.

This also changes one order. A record that a callback makes for an observer with nothing to deliver now waits for the next delivery, after the promises of that callback. Chrome does the same.
Before, it came in the same delivery.

Other designs: a mark on each registration for a later sweep (the walk stays, but once), or one table for each document subtree (a change walks its ancestors already).

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base 2b3f5bdb6 (the commits up to a79861573 change only `crates/drive`). Instructions of the whole load, 3 runs, the same to 1 M.

| Page | before | after | the page with no such step |
|---|---|---|---|
| 2,000 observers + 1 on the document, 20 frames that each replace one node | 4,787 M | 64 M | 61 M |
| 500 observers, the same | 325 M | 27 M | |
| 100 observers, the same | 30 M | 17 M | |
| 2,000 observers that disconnect | 247 M | 64 M | 61 M |
| 8,000 observers that disconnect | 3,163 M | 225 M | 212 M |

Cost rows against a79861573 (`browser_load`, `observer_load`, 20 rows, glibc): the largest change is +0.388% (`observer_load mo 10`), the mean is +0.014%. No row is over the rule.

## Checks

- `browser_mutation_delivery_tests.rs`: the orders are those of headless Chrome on the same script; an observer that a callback disconnects; the watch of a removed subtree and its end; 16,000 observers.
- The 52 Chrome cases of `mutation-cases.txt`.
- Not tested: a real site with thousands of observers.
