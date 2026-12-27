# Kerning after a `::first-letter`

2026-12-27. Branch `fix/first-letter-kern`, base `dd3c87c0b`.

Chrome kerns the first letter with the text after it when both have the same font and size. Bare put a break there. The rest of the line was at a wrong place: 610 pixels of "Versatile" on vuejs.org.

`split()` in `crates/layout/src/inline.rs` now uses the same `text::Joint` as two inline boxes. A floating first letter has no kerning, as in Chrome.

The test is `kerning_first_letter.rs`.

## Cost

74 rows (`browser_load`, and the inline, text, wrap and font rows of `bare-stress`): mean +0.006%, no row over the rule.

## Gap

The width that a box takes from its text (`max-content`) does not use the style of the first letter.
