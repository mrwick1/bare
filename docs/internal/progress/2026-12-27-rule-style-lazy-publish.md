# A write through `rule.style` no longer rebuilds the sheet

## Problem
`document.styleSheets[i].cssRules[j].style.setProperty(...)` (and `removeProperty`, `cssText`, a property setter) cost time linear in the
number of rules of the sheet. 2,000 calls: 4,000 rules 1.56 G instructions, 32,000 rules 9.46 G (4.5 M per call). Chrome does not grow
with the size. Report: `~/.cache/10wh/hunt/w2-css/REPORT.md` section 2.

## Cause
`declaration_written` (`browser_cssom.rs`) called `publish`: `published_items` (clone of the entry vec) and `publish_rules` (serialize every
rule object, copy every chunk, rebuild the whole sheet text, update every span, bump `sheet_gen`). Profile of the old code: not re-run. The
report has `publish_rules` 65% and `published_items` 10%. The code read confirms it: both loops visit every entry on every write.

## Design
The sheet text is already published lazily for `insertRule` and `deleteRule` on a sheet whose text is in use (`in_place`: a constructed sheet,
or a `<style>` sheet after its first CSSOM edit): `SheetEdits::dirty` says that the spans in `source` are out of order, and `flush_chunks`
rebuilds the text. Every reader of that text already calls `flush_chunks`. This change reuses that mechanism for declaration writes.

- `Rule::written`: the new text of a top-level rule, kept after a write through its declaration or through a rule nested in it. The text
  comes from `rule_string`, the same function that the full publication used, called at the write (it needs the VM).
- A write sets `written`, adds the size change to `SheetEdits::bytes`, sets `dirty` and bumps `sheet_gen`. It costs the size of one
  top-level rule. For a rule nested in a group (`@media`, `@supports`), it is the size of the group.
- `flush_chunks` takes `written` for an object entry (and clears it), else the old span. It also sets `bytes` to the exact length.
- The first write on a `<style>` sheet still uses the full `publish`: it makes the sheet text the text in use (`owned`). So a page pays the
  old cost once. After it the write is lazy.
- The full `publish` stays for these cases (the old behavior, unchanged): the sheet is not `in_place` yet, the rules wait for a parse
  (`stale`), the element text changed since the last edit (`owned` key differs), `has_pending` (retained inline inputs), or the new
  text would pass `MAX_TEXT` (the full publish gives the exact limit error).
- `refresh` flushes before it drops an `owned` text, so a pending write is in the text that it compares.
- `deleteRule` on a sheet in place subtracts the length of the pending text, not of the old span.

Rejected: patch the span in `source` at each write. The shift of every later span is a loop over all entries: still linear. Rejected:
publish at each reader through a new hook. There are three readers and `flush_chunks` is already in all of them.

## Every reader of the published text
The text is read from `Sheet::source` and the spans of `Entry` / `Rule::sheet_span` in `browser_cssom.rs` only. `Sheet` is private to the module.

| reader | passes `flush_chunks` first |
|---|---|
| `owned_text` (called by `Dom::plan` for each `<style>` source; light and shadow trees, removed or re-added element, `disabled`) | yes, it calls it |
| `adopted` (called by `Dom::plan`; `adoptedStyleSheets` of the document and of shadow roots; constructed sheets) | yes, it calls it when `dirty` |
| `published_items` (`insertRule`/`deleteRule` slow path, `selectorText`, `publish`) | yes, it calls it |
| `refresh` of a `<style>` sheet whose element text changed | yes, added in this change |
| `sheet_inputs` (retained inline inputs) | runs after `owned_text` in `plan`; and `has_pending` writes use the full publish |
| `make_rule` (rule object from a chunk) | reads chunk spans only. A write does not move a chunk span. |
| `insert` / `delete` on a sheet in place | work on spans and `bytes`; `delete` now counts `written` |
| `rule.cssText`, `sheet.cssRules` | build from the rule objects, not from the sheet text |

`Dom::plan` has two callers: `cascade_inner` (style, layout, `getComputedStyle`, `offsetWidth`, frames, snapshot) and `style_availability`.
Both pass `owned_text` and `adopted`. `plan` has no VM, so a flush that needs the VM would not work there. This is why `written` holds
the text already.
The signals: `sheet_gen` moves at the write. The consumers (`motion_key`, the render key, `ResizeObserver`, `IntersectionObserver`, the
performance observer, the UI key, the style cache stamp in `cascade_inner`) compare it only. The text is read by the next `plan`.
The `<style>` element text does not change with a CSSOM edit (as before), so `textContent` shows no edit before or after.

## Measure
Machine: AMD Ryzen 9 5900HX (16 threads), 30 GB, Linux 7.3; other agents build at the same time, so the claim is instruction counts. 3 runs per cell, median, spread
= (max-min)/median. `load`: page with the sheet and no script. `w`: 2,000 `setProperty` calls on rules 0-19, no read.
`wr`: 200 times (`setProperty`, then `getComputedStyle(el).paddingTop`). Old: frozen `~/.cache/10wh/bin/bare` (commit 2b0c4784). New: this
branch, release build with symbols. The `load` rows are the same on both, so main did not move these pages. Pages, scripts and raw
numbers: `~/.cache/10wh/fix/rule-style/`.

| page | rules | old instr (M) | spread | new instr (M) | spread | old wall s | new wall s | old RSS MB | new RSS MB | ratio |
|---|---|---|---|---|---|---|---|---|---|---|
| load | 1 | 4.7 | 0.10% | 4.7 | 0.10% | 0.01 | 0.02 | 16.0 | 16.2 | 1.00x |
| load | 10 | 4.7 | 0.01% | 4.7 | 0.14% | 0.02 | 0.01 | 15.9 | 16.3 | 1.00x |
| load | 200 | 4.8 | 0.01% | 4.8 | 0.01% | 0.01 | 0.01 | 15.9 | 16.5 | 1.00x |
| load | 4000 | 7.0 | 0.01% | 7.0 | 0.09% | 0.01 | 0.01 | 16.3 | 16.7 | 1.00x |
| load | 32000 | 23.4 | 0.01% | 23.4 | 0.01% | 0.02 | 0.02 | 18.8 | 19.2 | 1.00x |
| w | 1 | 79.8 | 0.26% | 76.8 | 0.00% | 0.03 | 0.03 | 18.0 | 18.4 | 1.04x |
| w | 10 | 253.7 | 0.00% | 77.0 | 0.03% | 0.07 | 0.03 | 19.1 | 18.3 | 3.29x |
| w | 200 | 500.4 | 0.11% | 81.0 | 0.03% | 0.12 | 0.03 | 20.0 | 18.8 | 6.18x |
| w | 4000 | 1555.8 | 0.31% | 133.9 | 0.06% | 0.28 | 0.05 | 21.8 | 21.0 | 11.62x |
| w | 32000 | 9351.7 | 0.02% | 527.1 | 0.00% | 1.30 | 0.19 | 38.6 | 38.2 | 17.74x |
| wr | 1 | 181.2 | 0.01% | 184.2 | 0.00% | 0.18 | 0.06 | 18.0 | 18.2 | 0.98x |
| wr | 10 | 208.2 | 0.25% | 194.2 | 0.03% | 0.15 | 0.07 | 18.1 | 18.3 | 1.07x |
| wr | 200 | 435.4 | 0.00% | 401.8 | 0.00% | 0.30 | 0.09 | 18.4 | 18.7 | 1.08x |
| wr | 4000 | 4503.1 | 0.01% | 4436.3 | 0.00% | 1.37 | 1.12 | 23.3 | 22.9 | 1.02x |
| wr | 32000 | 34683.4 | 0.01% | 34380.1 | 0.02% | 3.99 | 5.53 | 55.8 | 53.3 | 1.01x |

- Per call (`w`, 32,000 rules): 4.5 M instructions before, 33 k after. The cost per call is now the same for 1 and 32,000 rules
  (`wk1`, `wk2000`, `wk4000` pages at 32,000 rules: 457.2 M, 527.0 M, 594.2 M, so 33.5 k per call).
- The fixed part of the new `w` rows is one rebuild of the rules at the end of the task (plus the first full publish). It is the same
  cost that one read pays in the old code too.
- Write and read in turn (`wr`) stays linear: each read parses the sheet again (about 170 M instructions at 32,000 rules). The change
  neither adds to it nor removes it. A smaller cost needs an incremental rule set: a separate design.
- Wall, small input: `w` 1 rule 0.03 s both. 25% CPU quota (old device), `w` 32,000 rules: old 3.45 s and 4.11 s, new 0.53 s and 0.48 s.
- Peak RSS: unchanged (38.6 MB and 38.2 MB at 32,000 rules).
- Not on this path: slow network, dropped connection, storage.

## Tests
`browser_cssom_lazy_tests.rs` (14 tests). They pass on the old code too, except `many_writes_cost_no_more_with_more_rules` (counts work:
old 5,000 entries written by 50 writes at 100 rules, new 0). Kinds of write: `setProperty`, `removeProperty`, `cssText`, a setter,
`!important`, custom property, invalid value, `selectorText`, `insertRule`/`deleteRule` between writes (top level and in a group), nested
`@media`/`@supports`, a removed rule, two objects of one rule, a rule after the element text changed, constructed sheets (document and
shadow root, `replaceSync`, removal from `adoptedStyleSheets`). Kinds of read: `getComputedStyle`, `offsetWidth`, `getBoundingClientRect`,
`rule.cssText`, `sheet.cssRules`, `matchMedia`, a transition, `requestAnimationFrame`. A random run (12 rounds, 60 steps each: writes,
`removeProperty`, `cssText`, `insertRule`, `deleteRule`, snapshots) compares the live styles with a page built from the final rule text.
A test with the publish of `written` taken out fails 11 of 14. Also run: `browser_cssom_tests`, `browser_cssom_owned_tests`,
`browser_style_pending_tests`, `browser_shared_shadow_tests`: all pass.

## Behavior that differs
- A page that overrides the getter of `CSSStyleDeclaration.prototype.cssText` sees fewer calls: one per write (the written rule) instead of
  one per rule object in the sheet.

## Not tested
- The 32 MiB text limit on a write (the code falls back to the full publish near the limit; no test builds a sheet that large).
- `has_pending` sheets after a lazy write (the code uses the full publish then; covered by the existing pending tests only).
- The cost gate rows (`cost_matrix.sh -g`) and test262: not run.
- The byte count `SheetEdits::bytes` can be too high or too low until the next read, when a script writes to a rule that was removed from the
  list. The next flush sets it exactly. Only the near-limit check of `insertRule` sees it.

## Noticed, not changed
- Old behavior, kept (test `a_constructed_sheet_adopted_by_the_document_or_a_shadow_root`): a write to a rule of the text that `replaceSync` replaced,
  before any read of the new rules, empties the constructed sheet. Chrome keeps the new text.
- `HTMLStyleElement.disabled = true` did not turn off a sheet that CSSOM had edited (computed color stayed blue). Old code and new code agree.
  To verify: it may be the same without an edit.
- `CSSStyleSheet.rules` throws TypeError; an `@layer` block rule has no `cssRules`.
