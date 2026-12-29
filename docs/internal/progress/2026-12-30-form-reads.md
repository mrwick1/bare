# Labels, `form` attributes and radio groups without a page walk each

Three reads of a form walked the page again and again:

- `control.labels` looked at each `<label>` of the page and, for each one with `for`, walked the page to find the control.
- `label.control` and a control with a `form` attribute walked the page to find one ID.
- `form.checkValidity()`, `reportValidity()` and a submit walked the page for each radio button to find its group.

So the work was elements x labels, or elements x radio buttons. A page with 1,000 rows of a text field and a radio button stopped at the step limit of a script.

Now `labels` is one walk that also finds the first element with the ID. A look-up of one ID uses the ID index of the document. The check of a form makes the state of
all its radio groups once (`radio_groups`): is one button required, and is one checked.

A form that is not in the document now groups its radio buttons in its own tree, as Chrome does.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Base bb6899bb7. Instructions of a whole run, 3 runs each, spread below 0.1%. The two slow cases on the base
have 1 run each. The page has a form with 1,000 text fields, 1,000 radio buttons, 2,000 labels and a select, and makes 1,200 calls.

| Case | before | after |
|---|---|---|
| `input.labels` | 281,929 M | 1,619 M |
| `form.checkValidity()` | 571,135 M | 12,146 M |
| `label.control` | 79 M | 77 M |
| `input.form` | 77 M | 76 M |
| `form["name"]` | 3,851 M | 3,832 M |
| The page with no calls | 73 M | 73 M |

Cost rows: 210 rows (forms, browser load, DOM, labels, bare-stress), base 68c50d6cb, glibc. Mean change -0.013%, no row over the rule. `form_load validity 10` has 1.8% fewer instructions.

## Checks

- `browser_form_reads_tests.rs`, 5 tests. On the base, the tests of `labels` and of the `form` attribute stop with `Limit(Steps)`. Random pages compare `labels` and the invalid controls with the
  answer of each control alone.
- 135 tests of `bare` about forms, controls, labels, radio buttons and submits passed.
- Three changes that break the fix on purpose each made a test fail.
- Screenshots of github.com, vercel.com, www.youtube.com and a Wikipedia page, 5 loads for each build, show the same pages as the base.
- Not tested: a real site with a big form.
