# Find: the learned ranker is on by default

Date: 2026-12-03. Earlier steps: `2026-12-03-find-ranker-port.md` (#1275), `2026-12-03-find-model-status.md` (#1276).

## What changed

- A ranked find now scores the candidates with the learned ranker (`findrank.rs`) and gives the status from `findrank::status`.
- `BARE_FIND_RANKER=off` turns the ranker off. Then the weights and `ranktext::status` give the result, as before.
- `find_match_status_tests.rs` checks the rule. It now sets `BARE_FIND_RANKER=off`.

## Fresh public set

The settings of the ranker were chosen on the earlier public set (296 queries, 37 sites). So that number is optimistic. This set is new.

- 49 public sites that no training or public set used. Pages frozen on 2026-12-03 (`/data/bare-tmp/find-fresh`).
- 377 queries from three query writers that saw only the candidate list of each page: 175 intent, 97 paraphrase, 105 literal.
- Replay: `tools/bench/ranking/real_run.py` on main `1b455ad7`, once with `BARE_FIND_RANKER=model` and once without.
- Score: a pick is right when it is the intended element or has the same role and name as an `also_ok` element. A judge model
  rated the other 234 picks (15 yes, 219 no). When unsure, the judge answered no.

| Style | Cases | Rule: right | Model: right |
| --- | ---: | ---: | ---: |
| All | 377 | 54.1% | 85.1% |
| Intent | 175 | 27.4% | 74.3% |
| Paraphrase | 97 | 70.1% | 90.7% |
| Literal | 105 | 83.8% | 98.1% |

Status `supported`: rule 59 right, 6 wrong; model 113 right, 1 wrong.

## Windows

- `cargo xwin build --release --locked --target x86_64-pc-windows-msvc -p bare-mcp -p bare-drive` on `1b455ad7`: exit 0.
  `bare-mcp.exe` is 38,882,304 bytes.
- The same 377 cases in the Windows 11 VM (pages served from the host at `10.0.2.2`): 0 errors, 0 unreachable.
- Rule: pick, right and status equal the Linux run on all 377 cases.
- Model: pick and right equal the Linux run on all 377 cases. The status differs on 1 case (freshdesk, "change language"): the top
  probability on Linux is 0.8597, just under the 0.86 limit, so Linux gives `ambiguous` and Windows gives `supported`. The pick is
  right on both. Hypothesis: the element box differs a little on Windows (fonts). Not verified: the Windows run has no dump.

## Known limit

On a small page with two "Reserve" buttons in groups "Red Atlas" and "Blue Atlas", the query "Reserve Red Atlas" gives `ambiguous`
with the model. The rule gives `supported`. The model weighs the group text less than the rule does.
