# Plan: the best parts of Bare and Blood Browser

Status: approved by the owner on 2026-12-26, after a review in two rounds (section 8).
Bare was read at `ae67fe77`. Blood Browser was read at `4d93131` and measured as release v0.1.1.
A claim marked "hypothesis" or "to verify" is not checked.

## 1. Decision

Keep the engine of Bare. Take three ideas from Blood: web fonts, process isolation and public conformance numbers.
Do three things better than both: shared component styles, cheap small changes and quiet idle pages.

Bare exists for AI agents. The order of value is: a page works, the agent sees it right, it costs little, it survives a crash.

## 2. Evidence

### 2.1 Method and its limits

Machine: archMachine, Ryzen 9 5900HX, shared with other builds (load 5 to 19). Blood ran in `bwrap`.
Instructions are `instructions:u`. Memory is the peak PSS sampled every 4 ms. The micro pages have 3 instruction runs and 2 memory runs (minimum). The
first live pass has 2 instruction runs and **1** memory run for each site, so its memory counts are weak.
Bare was the installed v0.1.51 `bare-drive`. Each run is one new process, so it includes the startup of the process.
Limits: few runs, two stop conditions that are not identical, and live sites that change. The micro pages carry a 4,000-selector sheet.

### 2.2 Micro pages

| Case | Bare | Blood |
| --- | ---: | ---: |
| Base page | 13 M, 7 MB | 79 M, 20 MB |
| JS loop 5 M | 1,199 M, 10 MB | 2,678 M, 20 MB |
| JS calls 2 M | 985 M, 7 MB | 1,481 M, 16 MB |
| JS objects 300 k | 766 M, 23 MB | 1,090 M, 51 MB |
| JS strings and `Map` 200 k | 1,388 M, 40 MB | 2,680 M, 61 MB |
| JSON and regexp | 698 M, 26 MB | 1,355 M, 45 MB |
| 20,000 `createElement` and one layout | 623 M, 21 MB | 1,009 M, 97 MB |
| `insertAdjacentHTML`, 30,000 elements | 500 M, 26 MB | 908 M, 92 MB |
| Change one class and read `offsetHeight`, 300 times | 8,478 M, 13 MB | 7,789 M, 56 MB |
| Insert a `<style>` first in `head`, 40 times | 1,050 M, 12 MB | 574 M, 24 MB |
| 100 shadow trees, one `<style>` text | stops at `computed-rules` | 7,542 M, 780 MB |
| 100 shadow trees, one adopted sheet | stops at `computed-rules` | 4,397 M, 461 MB |

### 2.3 Live sites

- 20 sites, 3 runs each. Bare passed 18 and Blood passed 20. A pass is a complete page with more than 500 characters, no more. Bare failed on Reddit and on YouTube.
- Bare had the lower peak PSS on 15 of the 18 sites that both passed.
- Blood on Reddit: 94.6 G instructions, 960 MB, 14.5 s.
- Screenshots against Chrome: Blood was closer. Bare showed no web fonts (Stripe, BBC, Svelte) and drew the Svelte hero image too large.
- Instructions on GitHub and Stripe were 4 and 8 times higher in Bare. The GitHub figure comes from a second pass that checks only that the page is ready. Hypothesis: Blood stopped before some scripts ran (its Stripe page has no cookie banner).

### 2.4 Reddit, the cause (confirmed)

A counter in `cascade_inner` showed, at the stop: 289 sheet parts, 62 distinct sheets, 210 shadow trees, **37 distinct sheet lists**,
20,717,949 bytes of sheet text of which 473,529 are distinct, and 335,969 selectors against the cap of 262,144.
`RuleSet::add_scoped` parses and indexes the full text again for each shadow tree (`browser_computed.rs`, `cascade_inner`).
`Plan::parts` also holds a `String` copy of each text for each tree, and `RuleSet::sources` holds one more.
The page also logged `NotSupportedError: dispatch of a composed event across a shadow root`. It is not known if that blocks content.

### 2.5 The cost of one process for each session

8 sessions of one page in one `bare-mcp`, against 8 `bare-mcp` processes with one session each, 2 runs:

| Page | One process | Eight processes | Extra for each added process |
| --- | ---: | ---: | ---: |
| example.com | 19 MB | 45 MB | about 4 MB |
| Wikipedia article | 256 MB | 326 MB | about 10 MB |

An empty `bare-mcp` has 2.3 MB PSS and starts in 2 to 4 ms. The extra CPU from losing the shared rule and script caches is not measured.
GitHub was also tried. Only 4 to 5 of its 8 separate processes loaded cleanly, so its numbers are not used.

### 2.6 One Gmail login in two pages

One test account, one login, Bare at `ae67fe77`. One run of each case.

| Case | Result |
| --- | --- |
| One login, two sessions on one profile in one `bare-mcp` | Both show the inbox, also after 2 minutes and a reload |
| A second login of the same account, in another process with its own profile | All three pages stay signed in after 1 minute and a reload |
| Sign out in one page | The other page on that profile is signed out too. The separate login stays |
| Memory (PSS) | about 280 MB for one page, 520 to 590 MB for two |

Not tested: the same cookies copied to two browsers (Google can cancel that login), the shared host between two processes, and runs of hours.

## 3. Work in progress that this plan must respect

Another agent builds the approved `design-shared-profiles.md`. Its steps 1 to 4 are merged (#1428, #1432, #1433, #1435, #1436). The branch
`shared-profiles-6-death` is open now. Its approved choice is Option A: **one host process for all agents**, because cookies and
storage are shared as `Arc<Mutex<..>>`. The owner accepted that a host crash closes the pages of all agents.

One process for each session contradicts that if it is built now. So:

- This plan does not touch `crates/mcp`, `profile.rs`, `SharedStorage` or the host until step 7 of that design is merged.
- Isolation (work package E) starts after it, and uses the host as the owner of the state.

## 4. Work packages

### A. One rule set for equal shadow trees (first)

**Problem.** Rules, index and text grow with the number of component instances, not with the number of different components.

**Options.**

1. *One tree of rules for each distinct sheet list (proposed).* `shadows: HashMap<scope, tree>` points at `trees: Vec<Shadowed>`. Two scopes
   with the same ordered list of `(layer, text)` share one `Shadowed`. Build cost: O(distinct lists). Lookup: one more index.
   To verify: Firefox (Stylo) shares cascade data between shadow roots by sheet list in the same way.
2. *One compiled block for each distinct sheet, and an ordered list of blocks for each scope.* More sharing (62 sheets, not 37 lists that repeat
   some sheets), but each element looks in several indexes, and the order between sheets needs its own key.
3. *Raise the cap.* Rejected: it hides the growth. Blood pays 461 to 780 MB on the micro case.

**Design of option 1 (changed by the review).**

- Group first, then build. `cascade_inner` has the complete plan, so collect the full ordered list of each scope and build one tree for each distinct list.
  Do not grow a shared list sheet by sheet: that destroys the prefix that the next tree needs, and dead entries still count toward the cap.
- The build key becomes one key for each scope. Today it is one flat list for the page, and adopted sheets come after all element sheets, so one new component with a `<style>`
  builds all rules again. With a key for each scope, an edit in one tree leaves the compiled rules of the others. This takes the useful part of the old package B.
- Order comes from the tree context, not from the entry index. Keep each match with its context. Sort by context, then rule. The caches of `style_of` and of the custom
  properties use the matched ids as key, so they must hold the sorted list or the context. Else two contexts share a wrong style.
- A sheet that is two times in one list (A, B, A) stays two times.
- Layer order is kept for each tree. An anonymous layer is new for each occurrence. Today `layer_path` uses one table for the page.
- `@property` registrations stay outside the shared trees and run again in page order.
- A sheet with retained CSSOM inputs is private and never shared.
- Sheet text is shared when it is collected (`sources_capped`, `adopted`), not later. The caps count distinct bytes and distinct rules, and one more cap counts occurrences. A sheet
  that is dropped by a cap gives an error. Today it is silent.

**Steps (one PR each).** A1: tests with results recorded from Chrome first: `:host`, `::slotted()`, `::part()` in nested trees, `!important`, `revert-layer`, sibling trees with opposite layer order,
A-B-A, registrations. A2: shared text and the caps. A3: shared trees and the key for each scope. A4: Reddit as a recorded journey.

**Done when.** Both shadow micro cases and a new case with two sheets for each tree pass. Reddit shows its posts to `read` and `snapshot`. No cost row without shadow trees grows by more than
0.5%. Goals to check, not gates: under 40 MB PSS and under 600 M instructions for the micro cases.

### B. Stylesheet edits (cut)

The review cut this package. A takes the part for each scope. The prefix rollback saves nothing when a sheet is inserted first, and the micro case inserts rules that match nothing. Blood is not a model
here: its code builds the index again (`engine.blood`, `reindex`). Open it again only when real pages show a large cost.

### H. Clicks and events inside components (new)

**Problem.** Bare refuses a composed event that crosses a shadow root (`browser_events.rs:128`), and a click inside a shadow tree goes to the outermost host. So Reddit can show its posts
while its buttons fail (hypothesis).

**Work.** Event retargeting, the event path through slots and hosts, hit testing and focus. **Done when** the `shadow-dom` event tests of WPT pass at the agreed baseline and an agent opens a Reddit menu.

### I. Idle CPU (new, first)

**Problem.** One idle Gmail page keeps one core busy. One page used 27 s of CPU in 30 s, and two pages used 44 s in 30 s (84 s in 45 s in another run).
In a profile of 10 s about 60% of the instructions are full garbage collections (`Marker::drain`, `Marker::cell`, `Heap::sweep`), and 12% is a substring search (`is_contained_in`). The page
itself does little: about one `setTimeout` of 1 s each second and 8 `fetch` calls in 20 s. It has 11 child frames.
**Not known:** what starts the collections. Hypotheses: the loader collects each `collect_every` rounds (`browser_loader.rs:1982`) and an idle page still makes rounds, or `collect_due`
stays true after a collection. Storage events between pages are not the main cause, because one page alone does it.

**Steps.** I1: count the collections and their reason for each frame, on Gmail, Teams and Outlook. I2: a failing test with a local page, then the fix.

**Done when** an idle Gmail page uses under 5% of a core for 60 s, and mail still arrives.

### C. Cheap small changes

**Problem.** One class change and one `offsetHeight` read cost about 28 M instructions on a page of 6,000 elements. Bare already has a restyle by marks
(`restyle_marks`) and a layout that keeps results (`keep.rs`), so this is higher than expected.

**Cause (confirmed by a profile and the code).** A size read from a script lays out the whole page again. `Dom::layout_shared` calls
`layout_areas(.., None)`, so it never gives the kept results of `keep.rs` to layout. The window path and agent control (`frame_now`) can use them. The profile (996
samples, `instructions:u`) shows layout functions at the top (`sized_with` 22%, `inline::lines` 9%, `Tree::kind` 9%) and `walk::<false>`, the full
preflight walk. Restyle by marks is about 1%.

**Options.** (1) Let script reads use `layout_kept` with the nodes that the restyle marked, and share one kept result with the window path (proposed).
(2) Lay out only the subtree of the element that is read. Rejected as a first step: its width comes from its ancestors.

**Risks.** `Kept` holds a second copy of the fragments, so the peak memory can grow. A missed mark gives a wrong size and no error. The kept path also
does not cover flex, grid and tables, so the gain on real pages is smaller than on the micro page (hypothesis).

A style read takes the damage marks without a layout (`browser_computed.rs:809`), so a later layout would miss them. `design-wikipedia-journeys.md` measured no reuse in
all 10 kept layouts of each journey (older result).

**Steps.** C1: count script layouts, their share of the instructions and the reuse rate on real journeys. Also find why GitHub and Stripe use more instructions. **Go to C2 only when** script layouts are over 5% of the
instructions and over half of them can reuse. C2: option 1. It uses the marking of `Browser::refresh`, collects dirty nodes until a layout uses them, and drops the preflight counts together with the layout. Test it with random edits: each kept layout
must equal a full one. **Done when** the micro case is under 2,000 M instructions (estimate) and no memory row grows by more than 2%.

### D. Web fonts

The design exists: PR #1414, `design-web-fonts.md`, 6 steps. The owner chose S2: shape each word with
`rustybuzz` and a word cache, or a cheaper method with the same result. This plan adds two rules:

- There is one layout mode. Fonts are never skipped, because a click could then land elsewhere.
- The font version is part of the key of kept layouts (C2).
- Peak memory is checked on the 18 live sites, not only on the test pages.

D touches `css/values`, `layout/font` and `paint`. It overlaps A only in `cascade.rs`, so it can run beside A.

### E. Isolation, after the shared host is on by default

**Problem.** An abort (stack overflow, no memory, a bug in unsafe code) ends the pages of all agents. Page code shares a process with files, network and logins.

**Options.**

1. *One page process for each session (the target), with the host as the owner of storage and network.* The model of Chrome and Blood. Each cookie read, storage read and
   fetch becomes a message. IndexedDB runs on data in memory today, so it needs a new store design. This is Option C of `design-shared-profiles.md`.
2. *A child process only for sessions that share nothing.* `profile_mode=memory` and `state=` sessions have their own cookies and storage. The host starts one
   child for each and passes the MCP lines through. No storage messages are needed. Sessions on a named profile stay in the host.
3. *Limits inside the host.* A heap cap for each session and a stack guard. Cheap, but it does not stop a bug in unsafe code.

**Owner input (2026-12-26).** 10 to 20 MB more for each page is acceptable for crash safety. Two agents must be able to use one Gmail account at
the same time. So the target is option 1: page processes, with the host as the one live owner of cookies, storage and network. Pages that can reach each other (a popup and its opener) stay in one process.

**Steps (changed by the review).** All of them wait for step 7 of the shared host.

- E1: log how often and why the host dies. Step 6 of the host design restarts it. A page opens again only on the next call of its agent, the reply says so, and no action is repeated.
- E2: a prototype of a worker process, with cookies, storage and fetch owned by the host. Measure two groupings: one worker for each agent, and one for each page with its popups. Both need the same messages.
  Measure total PSS, CPU and the delay of each call. Kill a worker during a write. The other agent must stay signed in.
- E3: the design for the better grouping, reviewed before code. IndexedDB needs a new store. E4: a Landlock and seccomp limit in the worker.

**Kill test.** Stop before E3 when the total memory grows by more than 20 MB for each page, the CPU by more than 10% on the public journeys, or the median call by more than 1 ms.
Option 2 and the limits inside the host are cut: most sessions use the `default` profile, so option 2 does not protect them.

### F. Conformance numbers

`tools/wpt/run.py` already runs web-platform tests, one process for each test, and compares Bare with itself for reftests. What is missing is a fixed selection, a
pinned commit and a stored baseline.

- F1: pin WPT, choose the directories that agents need (`dom`, `html/semantics/forms`, `css/selectors`, `css/css-cascade`, `css/css-scoping`, `shadow-dom`,
  `fetch/api`), store a baseline, and report lost passes. It is not a merge gate. It runs by hand with the cost matrix.
  `run.py` counts a test that it does not know as a pass when the page loads. Report such tests apart first. Store the baseline before A3.
- F2: 30 live sites with a text check and a screenshot against Chrome, once a week.
- Vex passes 29,217 test262 tests, fails 1,619 and skips 8,537. Blood reports 99.39% of its variants. The two counts use different units, so they do not compare.

### G. YouTube

The page stays on placeholders and says that the browser cannot play the video. Cause unknown. G1 is a diagnosis of one hour, then a fix or a new package.

## 5. Order

| Order | Package | Why here |
| --- | --- | --- |
| 1 | I (idle CPU), with F1 and G1 | The cost is on every long session. F1 and G1 are short and give a baseline |
| 2 | A | Confirmed cause of a site that fails, and a better result than Blood |
| 3 | H | Components that show must also work |
| 4 | C1 | Says if C2 is worth it, and explains GitHub and Stripe |
| 5 | D | The largest visible gap; the design is ready |
| 6 | C2 | Only when C1 passes its test |
| 7 | E | Waits for the shared host. The crash log of E1 starts as soon as the host ships |
| 8 | F2 | Weekly check on live sites |

At most two packages change code at the same time. Each PR is about 300 lines, with a failing test first and the cost rows of its subsystem.

## 6. Not in this plan

- Playwright, Puppeteer, Selenium or CDP support. The agents use `bare-mcp`.
- A JIT, a new value layout or a new heap. Bare is ahead on every JS case above.
- A startup image of the JS heap, as Blood has. Built-ins on demand already give a base page of 13 M instructions.
- Changes to offstage. It stays as it is.

## 7. Owner decisions (2026-12-26)

1. The order of section 5 is approved.
2. A crash that closes the pages of all agents is acceptable until package E.
3. Web fonts get full text shaping (S2 of `design-web-fonts.md`). The method must have the lowest memory and the best performance. A comparison of methods comes before the code.

## 8. Review

Two rounds, two independent reviewers.

| Reviewer | Round 1 | Round 2, old plan | Round 2, with the changes |
| --- | --- | --- | --- |
| 1 | 6/10 | 5.5/10 | 8/10 |
| 2 | 7/10 | 6/10 | 9/10 |

The third column is a forecast by each reviewer. Nobody has reviewed this changed text.

- **Agreed by both:** idle CPU first; A with complete lists and a key for each scope; H as its own package; one layout mode for fonts; no prefix rollback; measure before C2 and E.
- **Different views:** Reviewer 2 wants one worker for each agent first. Reviewer 1 wants one process for each page. E2 measures both. Reviewer 2 keeps B behind measurements and Reviewer 1 cuts it. It is cut here, and numbers can open it again.
  Reviewer 2 rejects automatic reopening. Here a page opens again only on the next call of its agent.
