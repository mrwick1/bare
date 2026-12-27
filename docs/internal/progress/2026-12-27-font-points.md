# The points of variable fonts

2026-12-27

Slanted sides of letters in variable fonts (`v` and `w` of Inter on vuejs.org) were up to 5 levels away from Chrome. A point of the letter was 1/64 px off.

## Cause

FreeType keeps a point that the axes of the font moved in 1/64 of a font unit. It then rounds two more times when it scales the point to pixels.
Bare rounded one time. About 1 point in 100 then went to another 1/64 px.

A second difference: the middle of two control points is not in the font file. Bare found such a point with an exact comparison. The numbers of a moved
point are not whole, so the comparison failed, and the point was rounded by itself.

## Change

`glyphs::rounded` takes `varied` and does the three steps of `TT_Process_Simple_Glyph`. It accepts a middle that is less than 1/64 of a unit away.
Fonts with no moved axis do as before.

## Result

Pixels that differ from Chrome 159 at 1280x800:

| Page | Before | After |
| --- | --- | --- |
| vuejs.org, without the scrollbar | 416 | 260 |
| ui.shadcn.com | 11,924 | 11,813 |
| tailwindcss.com | 5,775 | 5,718 |

The big title of vuejs.org has no difference left. The scrollbar is left out because the page gets longer when its list of sponsors loads.

The new code runs one time for each new letter, not for each frame. No cost row covers it, and no cost was measured.

## Not done

Parts of a composed letter that an axis moves: Bare takes their place from the default font.
