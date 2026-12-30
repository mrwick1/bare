# Design: the window with no bars

It replaces the band of [design-chrome.md](design-chrome.md) (owner, 2026-12-30). The owner tried clickable mockups and chose it: the shell must not look like a browser, and nothing may take room from the page.

## The parts

The page has the whole window. Three things come over it, only when they are asked for. The places and the drawing are in `shell_view.rs`, the state in `shell.rs`.

- **The edge** (34 px at the top): back, forward, the site, the title, the bookmark star and the number of pages. It comes when the pointer is in the top 6 px, and stays while the pointer is on it. It also shows for 1.4 s after a new site or a switch, because a user must know which site is on screen. An `http` site shows its scheme.
- **The box** (Ctrl+L, Ctrl+T, or a click on the site): one field for a search, an address or a command. The first row is what was typed, and Enter does it. Then come the open pages, the bookmarks, the history and the commands. Ctrl+T makes its page only when there is an answer.
- **The strip** (Ctrl+Tab): the pages, the last shown first. A short press goes to the page before this one, and draws nothing. When Ctrl stays down for 120 ms the strip shows. Tab moves, the release of Ctrl lands, and Escape stays.

A closed page gives the page that was shown before it, not its neighbor.

## Cost

- There is no work while nothing shows. Only the edge that hides after 1.4 s, and the strip that waits 120 ms, set a wake-up.
- The pictures of the strip exist only while it is open. A page paints into the free buffer of the window, the picture is made from it, and the current page then paints over it. So a picture needs no canvas of its own. Each frame makes one picture.
- A picture is 114 by 70 px: 128 KB at scale 2. It is the mean of 9 pixels of the frame for each pixel, so a big window costs no more for that step.
- Nothing is animated.

## The Mac

`Control::title_buttons` puts the view under the title bar, and shows the window buttons only with the edge. `Control::drag_window` moves the window with the free part of the edge. The Wayland backend ignores both: it asks the compositor for the decorations.

## Other designs

- **Trail** (the pages side by side on one long strip). Rejected by the owner: it takes room at the side.
- **An HTML page for the view.** It needs a second document, layout and realm. The same reason as in `design-chrome.md`.

## Open

- The ring (hold the right button, move, release) comes next.
- A restored page that was not loaded yet has no picture in the strip.
- While the next document loads, the window is blank, as it was with the band. To keep the old page there would cost a copy of its last frame.
