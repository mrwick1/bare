# Caret in an email field (2026-12-23)

## Problem

On the Microsoft sign-in page the email field took the focus and the keys, but showed no caret. The window drew the caret from `input_selection`. That function follows the selection API, which does not apply to `email` and `number` fields, so it gave `None`.

## Change

- `Browser::edit_selection`: the selection that the window draws. It reads `edit_sel`, which keeps a caret for every field that the user can edit.
- `page.rs` draws the field text, the selection and the caret from `edit_selection`.
- Test: `page_caret_tests.rs`. The email case fails before the change.

## Check

`t` on `page_caret_tests.rs`: 2 passed.

## Cost

No cost rows: the change is in the window paint of a focused field only.

## Not tested

- The real window after the change (the unit test paints the same path).
