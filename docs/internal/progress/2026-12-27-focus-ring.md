# The focus ring, the border of buttons and the width of file inputs

2026-12-27

`outline: auto` drew one line. Chrome draws two: a white line outside the line in the outline colour. On a dark page or a coloured page the white line
is the part that shows.

## Changes

- `frames::focus_ring` draws two frames of 2 px, with the radii of `outline_painter.cc` in Chrome 159. The outer line is `#101010` in a dark scheme.
  The ring starts 1 px inside a box that has a border on all four sides.
- The outline of a box is under the positioned boxes in it, and over its scrollbars. Before, it was over all.
- The border colour of a button is black in the UA style sheet, as in Chrome. The theme draws its own line until the page sets a border, a background or
  a `border-radius`. Then the `outset` border shows, light at the top and dark at the bottom.
- A file input has room for 34 digits (253 px at 13.33 px, 303 px at 16 px). Before, its width was the button and the text: 176 px.

## Result

Lab pages at 1280x280, pixels that differ from Chrome: rings 10,486 to 1,404, rounded controls 14,087 to 2,259, file inputs 980 to 87 (one level each).
www.w3.org, CSS Grid at 1280x900: 147 to 139.

## Cost

Not measured. No rule was added to the UA style sheet, layout does one text width less for a file input, and no cost row covers painting.

## Not done

- The outline of an inline box on more than one line is one frame per line. Chrome joins them into one path.
- The ring of a box with elliptical corners differs from Chrome.
- `border-radius: 0` on a control does not turn the theme off, as the style does not keep that it was set.
