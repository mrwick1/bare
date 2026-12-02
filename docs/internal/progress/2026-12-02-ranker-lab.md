# Ranker lab: a learned ranker for ranked find (development sites)

Date: 2026-12-02. Data: `real_run.py --dump` of the 4,000 real cases (#1265, #1266), main at `fffd0245`, Linux. Held-out sites are not scored.

## Why

The direction changed (Arjun, 2026-12-02). A small model picks the element of a ranked find. It does not only grade the top pick.
Budget: up to 30 MB in the plugin, no ML runtime.

## Labels

A present case gets one label. The lab scores top-1 on clean cases only.

| label | rule | development cases |
|---|---|---:|
| hidden | the target is not a candidate: it has no visible box | 345 |
| ambiguous | another control holds every word of the phrase, or has the target's name, and the target's name is not the phrase | 99 |
| clean | the rest | 1,101 |

Why the hidden targets are hidden: a script read the computed style of each target and its ancestors on the frozen page.
210 are under `display: none`, 82 under `visibility: hidden`, 14 in a closed `details`, 38 have no box with visible styles, 1 failed.
Most are closed menus and flyouts. A person must open the menu first, so no ranker can pick them.

The ambiguous cases come from the generator: a phrase made from the first words of a name often drops the word that tells siblings apart
("follow us on" for "Follow us on Instagram" next to "Follow us on X").

## Model

- Table: model2vec `potion-base-8M` (MIT license, checked on Hugging Face). 29,528 tokens x 256 dimensions. 29 MB as f32, 15 MB as f16.
- Features per candidate (65): word coverage and precision of the query without filler words, exact name, context and href words,
  table similarity of the query to the name, name plus context, and href, role, enclosing place, box, the 3 current features, and the gap
  of each match score to the best candidate of the same find.
- Model: logistic regression (C = 0.1, standard scaling). LambdaRank (LightGBM) gave the same top-1, so the smaller model stays.

## Result (development sites, 5-fold cross-validation by site)

| ranker | top-1 on 1,101 clean cases | wrong |
|---|---:|---:|
| current ranked find (weights 1, 2, 3) | 81.6% | 203 |
| learned, words only, no table | 91.2% (on 1,200 cases with ambiguous ones) | n/a |
| learned, with table (f32) | 98.1% | 21 |

Table precision, on 1,200 cases with ambiguous ones (one run each, spread about 0.5 to 1 point): f32 93.8%, f16 93.3%, int8 92.8%.
`potion-retrieval-32M` gave 93.8%, the same as the 8M table.

The 21 wrong clean cases: about 6 generator faults (icon ligature text such as "moreexpand", "navigate beforewhy"), 5 icons with no name,
6 synonyms ("support us" for "Donate", "main page" for "Home", "open navigation" for "Open menu"), and 4 cut phrases the label rule missed.

## Held-out sites (scored once, model frozen at #1267)

Fit on all development sites, scored once on the 86 held-out sites. Labels: clean 559, ambiguous 66, hidden 138.

| ranker | top-1 on 559 clean cases | wrong |
|---|---:|---:|
| current ranked find | 82.3% | 99 |
| learned, with table (f32) | 98.6% | 8 |

On all 625 held-out cases where the target is a candidate (clean and ambiguous): 93.9%.

## Not tested

- Windows, latency and memory: no Rust code yet.
- Queries written by agents. The queries come from rules.
- Pages after JavaScript: the frozen pages have no script.
