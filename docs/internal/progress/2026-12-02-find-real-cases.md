# Find confidence on real pages: case set and first measurement

Date: 2026-12-02. Platform: Linux x86-64 (release build of `bare-mcp` from main at `dbed8811`). Windows is not run (see "Stop"). Earlier steps:
`2026-12-02-find-rule-tight.md` (rule), `2026-12-02-find-feature-extra-words.md` (9 features), `2026-12-02-find-confidence-model.md` (shadow model).

## Result in short

- Gate verdict: **not enough rule errors**. The held-out sites have 26 rule errors in 1,313 scored cases after 4,000 Linux cases. The gate needs 100 in total and 40 per OS.
  The rule makes 26 wrong `supported` answers out of 293 `supported` answers (8.9%), and 2.0% of all cases. This is the STOP rate of the task.
- The shadow model, as shipped, would fail the gate anyway: on real pages it says `supported` on **0** of the 267 correct held-out `supported` cases
  (kept 0%, the gate needs 95%). It cuts the errors to 0 only because it says `supported` on nothing.
- The rule is not good enough to leave alone (8.9% of its `supported` answers are wrong on this set), and not bad enough to give the 100 errors for a gate on this
  corpus design. More errors need more held-out cases or harder cases, not more of the same.

## Terms

Same as `2026-12-02-find-rule-errors.md`. Present case: the page has the target. Rule error: the rule says `supported` and the first match is not the target,
or there is no target. Correct `supported`: `supported` and the first match is the target. Recall: correct `supported` over cases where the first match is the target.
The model verdict is `shadow.model` of the same reply (`BARE_FIND_DEBUG=1`). It never sets `match_status`.

## How the corpus is made

| step | script | what it does |
|---|---|---|
| site list | `tools/bench/ranking/real-sites.tsv` | 359 public sites in 12 kinds (news, shop, docs, gov, forum, saas, search, dashboard, reference, travel, edu, nonprofit), 2 or 3 pages each |
| split | `real_split.py` -> `real-split.json` | 30% of the sites are held out, by a seeded hash of the site name. It was frozen before any page was fetched or scored. |
| freeze | `real_freeze.py` | one GET per page, robots.txt honoured, at most 1 request per second per host. It inlines the stylesheets, removes scripts and every external reference, and puts `data-fr="N"` on every start tag. |
| cases | `real_cases.py` -> `real-cases.jsonl` | present and absent cases with the oracle fixed at build time |
| run | `real_run.py` | opens each frozen page from a loopback server and runs ranked find for each case |
| score | `real_score.py` | tables, gate verdict, model mistakes |

The frozen pages are in `/data/bare-tmp/find-real/pages/` (239 MB for 504 pages). They are not in git, because they hold third-party content. Git holds the site list,
the split, the corpus list (`real-corpus.jsonl`: site, kind, URL, SHA-256 of the frozen file) and the case list.

Freeze result: 649 URLs tried, 504 pages from 288 sites frozen. 145 URLs were skipped: 78 by robots.txt, 35 with HTTP 403, 10 too big, 3 not found, the rest
with network errors. No site was fetched a second way. 273 sites gave usable cases.

What the frozen page is: the HTML that the server sent, plus its stylesheets, with scripts removed. It is **not** the page after JavaScript. Bare did not load the live
sites, because its start-up burst of requests would break the limit of 1 request per second. A site that builds its controls with JavaScript shows few of them, or none.
Such a page gave few cases or none (15 of 288 sites gave no case).

Oracles (all `label_source: construction`; no judge, no ranked find):

- Present: the target is the control with `data-fr="N"`. The query is made from the name of that control: exact (18%), a synonym ("sign in" for "login", 25%),
  its first words (20%), without small words (20%), or a part of its words (17%). A verb or a noun may surround it ("click ... button", "go to ..."): 60% of the queries.
  The name is unique among the controls of the page. A case is dropped when another control is named like the phrase (see "Audit").
  The oracle ref comes from an unranked `find css=[data-fr="N"]`. A target with no match is `unreachable` and counted out (37 cases).
- Absent: a control that the page does not have. `absent_pool` is a plausible control for the kind of site ("add to cart" on a news page, "dark mode").
  `absent_near` is a real control with one word changed ("export to basket venusaur"). A full search of the page proves absence: no element holds the whole phrase in its
  text, `aria-label`, `title`, `alt`, `value` or `placeholder`, and no single control holds every content word of it.

Split by site: 187 development sites (2,672 cases), 86 held-out sites (1,328 cases). The share of absent cases is 41% in both.

## Harness check (step 1)

3 sites (a forum, a shop, a nonprofit site), 80 cases, two runs with 4 and 3 worker processes: the output files are byte for byte equal. The same holds for the final
4,000 cases (two runs, 6 and 12 workers). The output has no ref, because refs count per session.

## Corpus size (step 2)

| item | value |
|---|---:|
| sites with cases | 273 |
| pages | 474 |
| cases in the list | 4,000 (2,345 present, 857 `absent_near`, 798 `absent_pool`) |
| absent share | 41% |
| scored | 3,963 (37 unreachable, 0 run errors) |

Held-out rule errors at each 1,000 cases of the fixed order (the order is a seeded shuffle, so a prefix is a smaller corpus):

| first N cases of the order | scored | held-out cases | held-out rule errors | dev rule errors |
|---:|---:|---:|---:|---:|
| 1000 | 990 | 330 | 10 | 8 |
| 2000 | 1978 | 657 | 19 | 18 |
| 3000 | 2972 | 974 | 23 | 32 |
| 4000 | 3963 | 1313 | 26 | 46 |

The count stays under 40 at 4,000 cases. That is the STOP condition of the task. Beyond the cap, the same generator makes 7,121 cases; run on all of them (7,054 scored),
the held-out sites have 39 rule errors in 2,264 cases and the development sites 86. The rate does not rise with more cases.

## Rule against shadow model (step 3)

| split | variant | cases | present | top-1 right | correct `supported` | incorrect `supported` | `ambiguous` | `insufficient_evidence` | recall |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| all | rule | 3963 | 2308 | 1425 | 745 | 72 | 2454 | 692 | 52.3% |
| all | model | 3963 | 2308 | 1425 | 0 | 0 | 3271 | 692 | 0.0% |
| dev | rule | 2650 | 1545 | 941 | 478 | 46 | 1652 | 474 | 50.8% |
| dev | model | 2650 | 1545 | 941 | 0 | 0 | 2176 | 474 | 0.0% |
| held out | rule | 1313 | 763 | 484 | 267 | 26 | 802 | 218 | 55.2% |
| held out | model | 1313 | 763 | 484 | 0 | 0 | 1095 | 218 | 0.0% |

Per case kind, held-out sites:

| case kind | variant | cases | present | top-1 right | correct `supported` | incorrect `supported` | `ambiguous` | `insufficient_evidence` | recall |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| absent_near | rule | 297 | 0 | 0 | 0 | 8 | 259 | 30 | n/a |
| absent_near | model | 297 | 0 | 0 | 0 | 0 | 267 | 30 | n/a |
| absent_pool | rule | 253 | 0 | 0 | 0 | 0 | 124 | 129 | n/a |
| absent_pool | model | 253 | 0 | 0 | 0 | 0 | 124 | 129 | n/a |
| present | rule | 763 | 763 | 484 | 267 | 18 | 419 | 59 | 55.2% |
| present | model | 763 | 763 | 484 | 0 | 0 | 704 | 59 | 0.0% |

Per site kind: `python3 tools/bench/ranking/real_score.py ...` prints it. Held-out `shop` has the worst rule recall (2 correct `supported` of 12 right winners) and
`saas`, `edu` and `news` the next worst (43% to 47%).

The rule: unique winners go `supported` only with coverage 1, or coverage of 0.75 and a margin of 0.75 (`2026-12-02-find-rule-tight.md`). In 48% of the cases where the first
match is right, the rule says `ambiguous` or `insufficient_evidence`. Real queries carry loose words ("click", "link", "the") that lower coverage.

## Why the model says `supported` on nothing

A diagnostic on the development sites only (no held-out data), with the shipped weights and threshold 0.683. Rule-supported cases: 478 correct, 46 wrong.

| model score without | correct kept | wrong kept |
|---|---:|---:|
| nothing (as shipped) | 0 of 478 | 0 of 46 |
| the `candidates` term | 46 | 1 |
| the `extra_words` term | 3 | 5 |
| both terms | 232 | 26 |

- `candidates`: the fixtures have 1 to 40 controls. Real pages have a median of 109 controls; 88% of the cases are in bin 7, the top bin. The weight -0.437 per bin gives -3.1 at once.
- `extra_words`: the fixtures give 0 words to a correct winner. On real pages a correct winner is a link with a card or a row around it. 136 of the 478 correct winners are in
  the top bin (9 or more extra words); so are 37 of the 46 wrong ones. The weight -3.69 per bin puts them under the threshold.
- `extra_words` still carries signal. Among rule-`supported` development cases, a correct winner has a median of 1 extra word and a wrong one has 27.5. The chance that a correct
  winner has fewer extra words than a wrong one is 86%. The weight is too large for real pages, and the bin edges stop at 8 words.
- `exact_name` has weight 0 (it was 0 in every fixture). On real pages it is 1 for 39% of correct winners and 2% of wrong ones (AUC 0.68). It is the second best single feature.
- The other features are weak on their own (AUC 0.40 to 0.57).

This points to retraining on real cases, not to a change of the feature list alone. Two cheap changes that the data suggests, both to test on the development sites before any held-out run:
(1) take `extra_words` from the name of the control and its nearest label, not from the whole row, or divide it by the words of the match; (2) drop the page size
`candidates` from the model or cap its weight, since it is the same for all candidates of a page.

## Top 20 model mistakes (development sites)

All 20 are `lost_correct`: the rule says `supported` on a right first match and the model does not. The model has no `wrong_supported` mistake on the development sites except
1 case in the larger run. The held-out list is in the score output and was not used for any choice.

| # | kind | count | bins (role, name, context, margin, tied, candidates, coverage, exact, extra words) | example query | example pick |
|---:|---|---:|---|---|---|
| 1 | lost_correct | 68 | [0, 6, 0, 6, 0, 7, 6, 1, 0] | faq | FAQ |
| 2 | lost_correct | 40 | [0, 6, 0, 5, 0, 7, 6, 1, 0] | privacy policy | Privacy policy |
| 3 | lost_correct | 21 | [0, 6, 6, 6, 0, 7, 6, 1, 5] | code samples | Code Samples |
| 4 | lost_correct | 14 | [0, 6, 0, 5, 0, 7, 6, 0, 1] | rhania today | Rhania Kamel / TODAY |
| 5 | lost_correct | 14 | [0, 6, 6, 6, 0, 7, 6, 0, 5] | handling shopify store | Handling Shopify store termination |
| 6 | lost_correct | 12 | [3, 3, 0, 5, 0, 7, 6, 0, 0] | botid link | BotID |
| 7 | lost_correct | 11 | [0, 6, 0, 3, 0, 7, 6, 1, 0] | sci fi horror books | Sci-Fi Horror Books |
| 8 | lost_correct | 8 | [2, 4, 0, 3, 0, 7, 6, 0, 0] | using vite link | Using Vite |
| 9 | lost_correct | 7 | [0, 6, 6, 5, 0, 7, 6, 0, 5] | preprints are | Preprints are surging: how will science deal with the deluge? |
| 10 | lost_correct | 7 | [0, 4, 0, 5, 0, 7, 4, 0, 0] | click search query syntax | Search query syntax |
| 11 | lost_correct | 6 | [0, 5, 5, 5, 0, 7, 5, 0, 5] | navigate to open source ai is booming hugging face explains profits | Open source AI is booming. Hugging Face explains who profits. |
| 12 | lost_correct | 6 | [0, 6, 0, 5, 0, 7, 6, 0, 2] | participate in | Participate in customer research |
| 13 | lost_correct | 6 | [2, 4, 4, 5, 0, 7, 6, 0, 5] | alexander vershbow link | Alexander Vershbow |
| 14 | lost_correct | 6 | [0, 6, 0, 6, 0, 7, 6, 0, 1] | formerly twitter | X (formerly Twitter) |
| 15 | lost_correct | 5 | [3, 3, 0, 3, 0, 7, 6, 0, 0] | science link | Science |
| 16 | lost_correct | 5 | [0, 6, 0, 3, 0, 7, 6, 0, 1] | web scraper browser | Web Scraper browser extension |
| 17 | lost_correct | 5 | [0, 6, 0, 5, 0, 7, 6, 0, 3] | get in | Get in touch about enterprise solutions |
| 18 | lost_correct | 5 | [0, 6, 6, 7, 0, 7, 6, 0, 5] | documentation of pear the various packages | Documentation of PEAR and the various packages |
| 19 | lost_correct | 4 | [1, 4, 0, 3, 0, 7, 6, 0, 0] | scroll snap align link | scroll-snap-align |
| 20 | lost_correct | 4 | [0, 6, 6, 5, 0, 7, 6, 1, 5] | running commands with the cli runner | Running Commands with the CLI Runner |

Reading the table: groups 1, 2, 7 and 8 have 0 extra words and exact or near-exact names ("FAQ", "Privacy policy"). Only the `candidates` term stops them. Groups 3, 5, 9 and 11
have 5 (9 or more extra words) because the link is a title inside a card.

## Audit of the rule errors

The final run has 72 rule errors (26 held out, 46 development): 54 present cases, 15 `absent_near` and 3 `absent_pool`. I read the 64 errors of the first run and the 26 held-out errors of the final run.
Some `absent_near` errors are cases where the first match is the control the query was changed from ("export to basket venusaur" -> "Add to basket: Venusaur"). They are fair errors by the oracle,
but some people would call "skip to main brochure" -> "Skip to main content" a good match. A few present cases are doubtful: two Vue docs headings whose "Permalink" link is
the same target, and a rival that holds the same text. I did not remove them. They add errors, so the true count is not above the one reported.

One class was clearly wrong and is fixed in the generator: a query made with a synonym that equals the name of another control ("about us" made from "About", while
"About Us" exists). The generator now drops such a case. The first run (7,124 cases) found it; the case list was made again, and every number here comes from the new list.
No case was removed by hand.

## Stop (steps 4 to 6)

- Step 2 ended at 4,000 Linux cases with 26 held-out rule errors, under the 40 of the STOP condition. Windows is **not run**: the gate needs 40 errors per OS, and the Linux
  corpus cannot give them, so a Windows run on the same cases would show parity only. The VM was not started.
- The model is not changed and not retrained. It stays in shadow mode.

## Reproduce

```sh
cargo build --release --locked -p bare-mcp
python3 tools/bench/ranking/real_split.py tools/bench/ranking/real-sites.tsv tools/bench/ranking/real-split.json   # already frozen: do not run again
python3 tools/bench/ranking/real_freeze.py tools/bench/ranking/real-sites.tsv /data/bare-tmp/find-real/pages /data/bare-tmp/find-real/manifest.jsonl --jobs 32
python3 tools/bench/ranking/real_cases.py /data/bare-tmp/find-real/manifest.jsonl /data/bare-tmp/find-real/pages tools/bench/ranking/real-split.json /tmp/real-cases.jsonl --limit 0
python3 tools/bench/ranking/real_run.py target/release/bare-mcp /data/bare-tmp/find-real/pages tools/bench/ranking/real-cases.jsonl /tmp/real-run.jsonl --jobs 12
python3 tools/bench/ranking/real_score.py tools/bench/ranking/real-cases.jsonl /tmp/real-run.jsonl
```

A new freeze gives other pages (sites change), so its numbers differ. The case list pins each page by SHA-256; `real_run.py` finds a page by that name.

## Not tested

- Windows. No run, no VM start.
- Pages after JavaScript. The frozen pages have no script. A control that JavaScript adds is not in the corpus.
- Agent-written queries. The queries are made by rules (synonyms, cuts, verbs). A real agent may write others. The gate holdout in `FINAL-model.md` also names scripted journeys and
  agent-eval runs; this set does not replace them.
- Other languages and logged-in pages.
- The model was not retrained, so the suggestions above are not tried. The development-only diagnostic uses the shipped weights.
- 15 sites produced no case (JavaScript pages), and 37 cases had a target that Bare did not list. They are out of the scores.
