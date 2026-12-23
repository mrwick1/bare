# Form target names an iframe (2026-12-23)

## Problem

Teams shows a file preview in the self chat with `form.submit()`. The form has `method=post` and `target` set to the name of its preview iframe. Bare ignored `target`. The whole tab went to the SharePoint `embed.aspx` page, and the Teams page was lost.

## Change

- `submit_navigation` takes the form target (`formtarget` of the submitter, else `target` of the form).
- A target that does not start with `_` and names an iframe of the page loads the reply in that iframe (`Kids::submit_to`). A POST sends its body to that frame. A GET loads `action?query` in it.
- A child slot keeps the POST body until its next load (`Slot::body`).
- Any other target keeps the old behaviour: the document is replaced.

## Tests

`crates/bare/src/browser_child_form_target_tests.rs`: a POST and a GET to a named iframe load in the iframe, and the top page stays. Both failed before the change (the sink loaded as the top page). `t`: 36 passed, 0 failed, 5 ignored.

## Not done

- A target that names a frame of another page, a new window or `_parent` is not handled.
- A navigation that a child page starts itself still drops its POST body.
- No cost rows run. The change adds one string compare per form submit.
