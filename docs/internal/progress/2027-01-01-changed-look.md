# A change beside the animations does not look at all of them

On a page with a running animation or a transition, each change that a rule can read needed a full "look" at the next style read: take the values of all animations out of the document, style the page without them, compare each element with the last look, and put the values back. This is right when the change starts or ends something. Most changes do not: a script adds a label, sets a title, changes a class of a plain element, or writes a custom property on `<html>`.

## The design

The cascade now styles what the change reaches first, and looks at what it reached:

- `Styles::watch` names the elements that move, with the style that each has without its animation. The restyle tells when it styles one of them again, when one of them has no style any more, and when a custom property or an `inherit` changes the value under an animation.
- `motion_stays` says that nothing moved when no watched element was hit, no element that was styled again has a transition or an animation or is inside an element that moves, and no element that moves left the page.
- Then the copy of the styles of the last look takes only the changed elements. In all other cases the full look runs as before.

Three other parts:

- A frame can bring new values of the animations and a change of the page together. The values of the animations are styled first, so the change can still use the short way.
- The focused element and the elements under the pointer were styled again at each read. They are styled again only when the focus or the pointer moved. A focus ring that changes alone now has a mark of its own.
- An element that is styled again under an animation and gets the same style is also seen.

## Numbers

Machine: archMachine (Ryzen 9 5900HX), shared with other builds. Both sides were built on the Mac. Base ba1af65fe. On a loaded page, one change and one style read, mean of 300 elements, in µs.

| page | change | base | new |
| --- | --- | --- | --- |
| tailwindcss.com | add a label on an element | 4,621-4,749 | 768-821 |
| tailwindcss.com | `title` attribute | 4,572-4,674 | at most 747 |
| tailwindcss.com | custom property on `<html>` | 4,611 | at most 747 |
| linear.app | add a label on an element | 7,800-8,320 | at most 1,634 |
| linear.app | custom property on `<html>` | 7,862-8,865 | at most 1,634 |
| vercel.com | `title` attribute | 3,362-4,827 | at most 348 |
| vercel.com | custom property on `<html>` | 3,694-5,156 | 348 |
| github.com | custom property on `<html>` | 2,938-3,058 | 2,139-2,154 |
| github.com | `title` attribute | 1,129 | at most 616 |

The output shows the slowest changes only, so "at most" is the value of the next row in the list. The page load stays in the spread of the base on tailwindcss.com, github.com and linear.app (3 visits each).

The 406 cost rows: mean -0.004% with glibc. Jemalloc runs only the rows that are over with glibc: 2 rows. One row is over the rule:

| row | glibc | jemalloc | glibc, `codegen-units=1` |
| --- | --- | --- | --- |
| `form_load gates 10` | +0.532% | +0.530% | +0.025% |

It is within +0.5% at `codegen-units=1`, so it passes the cost gate.

## Checks

- A random test runs the same steps with and without the short way, and compares the styles and the events of each step. 2,000 pages of 40 steps agree. The test runs 40 pages by default (`ROUNDS`).
- 12 deliberate breaks of the code: the tests fail for each.
- 659 tests of `bare` (style, animation, layout, focus, attributes), 479 of `bare-css`, 240 of `bare-html`.
- The pictures of tailwindcss.com, github.com, theguardian.com and en.wikipedia.org are the same as those of the base. linear.app moves by itself, so its pictures do not compare.

One difference was seen in an earlier run of about 4,000 random pages, before the last changes: after a blur, the base cancels an `outline` transition two times and the new code starts it again. Hypothesis: this is the known fault of the base that restarts transitions.

## Not covered

- A change of an element that has a transition itself still makes the full look (a border on linear.app: 6.3 ms).
- A write to `el.style` that waits for its rules makes the full look.

## Fix: a whole cascade gives the styles new numbers

The copy of the last look knows each style by its number. A restyle only adds numbers, so the copy stays right. But after some thousands of new styles (each frame of an animation makes some) the page is styled as a whole and the numbers start again. When that happened for a frame of an animation only, the next change used the old numbers. The page then ended with a panic, or it compared with a wrong style.

cloudflare.com and discord.com ended this way after some seconds. A whole cascade now makes the next change look at the whole page. The test `a_whole_cascade_between_two_changes_is_not_compared_by_number` failed before the fix.
