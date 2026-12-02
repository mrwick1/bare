# Ranked find: query normal form and match status

Ranked find now says how sure it is. `find` also takes `query` alone.

## What changed

- `find` with only `query` ranks the controls of the page (`a[href]`, buttons, fields, `[role]`, `[tabindex]` and the like). The header says `controls`.
- Before scoring, the query and the candidate texts go to one normal form (`crates/drive/src/ranktext.rs`): lower case, no punctuation, a small table of UI synonyms (log in, login, sign in, signin; sign up, register, create account; next, next page, more; search, find; close, dismiss, x; and for a button only submit, send, save), and a simple stem (trailing s, es, ing, ed). Character trigrams break a tie between equal best scores. They do not change the score.
- The weights stay 1, 2 and 3 for role, name and context overlap. `BARE_RANK_MODEL` and the `BARE_RANK_FEEDBACK` format are unchanged.
- Every ranked find has `match_status` in the header line and in `structuredContent`, with `top_score`:
  - `supported`: the first match shares a word with the query by name or label, and leads the second by at least `EPSILON` (0.5, weighted score).
  - `ambiguous`: a tie, a margin under `EPSILON`, or a first match with no name overlap while another has one. The text adds `ambiguous between: e5 "Save" in form "Billing"; ...` and `structuredContent.candidates` lists ref, name and the row, form, dialog, landmark or group around each.
  - `insufficient_evidence`: no candidate shares a word with the query by name or label, or there are no candidates.
- The feature vector of the planned model is computed for each ranked find: top-1 role, name and context overlap, margin to the second, tied-best count, candidate count, query-word coverage, exact-name bit. It shows only when `BARE_FIND_DEBUG` is set, in `structuredContent.features` and as a second text block (so a client that reads only the content sees it).

## Benchmark: held-out.jsonl, 24 cases (18 present, 6 absent)

`tools/bench/ranking/find_cases.py`, release `bare-mcp` built from the base commit (`19a038fe`) and from this branch. One run each: the fixtures are deterministic, and the run was repeated once with the same numbers. Linux x86-64, host under load.

| Build | Ranked top-1 right | Absent cases with a pick | Present `supported` | Absent `supported` |
|---|---:|---:|---:|---:|
| before | 18 of 24 (18 of 18 present) | 6 of 6 | no status | no status |
| after | 18 of 24 (18 of 18 present) | 6 of 6 (a pick is still shown) | 18 of 18 | 0 of 6 |

All six absent cases return `ambiguous` (a tie at margin 0, two or three tied). Plain find is unchanged at 6 of 24.

Epsilon sweep from the debug features (name overlap above 0 and margin at least epsilon):

| epsilon | absent `supported` | present `supported` |
|---:|---:|---:|
| 0.1 to 0.75 | 0 | 18 |
| 1.0 | 0 | 12 |
| 1.25 | 0 | 0 |

The present margins are 0.75 (6 cases) and 1.0 (12 cases). The absent margins are all 0. Any epsilon in (0, 0.75] separates the set, so the set cannot pick one value. I chose 0.5: it is above float noise and below the smallest present margin. The set is small and synthetic. Treat 0.5 as a starting value.

## Cost

- `tools/js/cost_rows.txt` holds engine and layout rows. No row runs `crates/drive` or `crates/mcp`, so the gate has no row for this change and none ran.
- Ranked find on a page with 300 buttons and 300 links, `perf stat -e instructions:u`, whole process, 100 finds minus the same process with 0 finds, divided by 100, two runs each:
  - before 13.9M and 13.8M instructions per find
  - after 15.4M and 15.4M instructions per find (+11%, about 0.4 ms)
  The extra work is the synonym and stem pass over the name and context text of each candidate. A plain find (no `query`) does not run it.
- No change to the browser engine, to page load or to memory use of a page.

## Tests

- New `crates/mcp/tests/find_match_status_tests.rs` (7 tests): "log in" finds "Login"; "sign in" and "Sign-in" find "Log in"; register, dismiss, next page and save (button) fold; two "Save" buttons in forms "Billing" and "Shipping" are `ambiguous` and name both forms; no overlap is `insufficient_evidence`; plain find has no status; features show only with `BARE_FIND_DEBUG`.
- `ranked_find_context_tests` still passes.
- `find_cases.py` counts `supported` cases and, with `--features-out`, writes the feature vector of each case.

## Windows

No platform code. The data: URL in the tests and the Python benchmark run the same on Windows. Not run on Windows here.

## Not tested

- Real pages: the benchmark and the tests use small synthetic fixtures. Accuracy of the synonym table and of `EPSILON` on live sites is unmeasured.
- Non-English queries, and non-ASCII stems.
- `BARE_RANK_MODEL` with other weights: `EPSILON` is in the units of the default weights.
- Token use of the longer header and of the ambiguity line in agent runs.
