# Find feature 9: extra words

Date: 2026-12-02. Platform: Linux x86-64 only. Debug build. Windows is not run. Rule: `2026-12-02-find-rule-tight.md`.

The release gate uses real cases, not fixtures. These fixture numbers show direction only.

## Change

`snap::Features` has a ninth feature, `extra_words`: the count of words in the top match's name and context that the query lacks. It is the
qualifier in "Red Atlas Annex" for the query "Reserve Red Atlas". Words go through the same normal form as the other features (case,
synonyms, stems). It is binned with 6 levels (edges 1, 2, 3, 5 and 8 in `ranktext::BIN_EDGES`). `Features::binned()` returns 9 bins. The
debug features (`BARE_FIND_DEBUG`) carry `extra_words`. `match_status` and the candidate order do not change (all 1,000 statuses and picks
match the build before this change).

## Candidates

I tried two features on the development families:

| candidate | what it is | lookalike errors it separates (dev) |
|---|---|---:|
| `extra_words` | words of name and context that the query lacks | 87 of 87 |
| `missing_name` | query words that the name lacks | 0 of 87 |

`missing_name` is the first candidate from the brief. It separates nothing: in the fixtures the name is the verb only, so every case misses the
same count. I dropped it. The ratio "matched words over name length" has the same flaw for the same reason, so I did not build it. The group words
are in the context. `extra_words` measures the context, which is where the lookalikes differ.

## Result

A lookalike is a rule error (rule before step A) whose 8-feature binned vector equals the vector of a correct `supported` case.

| split | rule errors (before step A) | lookalikes with 8 features | lookalikes with 9 features |
|---|---:|---:|---:|
| dev (750 cases) | 209 | 87 | 0 |
| held out (250 cases), scored once | 70 | 30 | 0 |

With 9 features all 87 dev lookalikes have a vector that differs from every correct `supported` dev case. On the held-out families, all 30
differ from every correct `supported` case of the held-out families, and also from every one of the dev families.

After the tighter rule (step A), all 100 dev errors and all 33 held-out errors have `extra_words` of 1 or more. None of the 329 dev and 110
held-out correct `supported` cases has one. On these fixtures `extra_words` alone splits the two groups.

The 93 of part 1 were counted on raw values; binning merges values, so the bin count is 117 over all 1,000 cases.

## Size note for the model

The design file `FINAL-model.md` says 8 features and 40 bytes. With 9 features it is 9 f32 coefficients, 1 bias and 1 threshold: 44 bytes.
That file is outside the repo and is not changed.

## Not tested

- Windows, real pages, other languages, a release build.
- The fixtures build the lookalikes with a qualifier word in the group name, so the clean split is partly by construction. A real card holds
  more words (price, rating, caption). A correct winner there may have `extra_words` above 0. The model must learn that from real cases.
- The stemmer shortens "atlas" to "atla" but "atlases" to "atlas". A page with "Atlases" counts that word as extra. This is not changed here.
