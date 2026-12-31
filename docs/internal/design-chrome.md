# Design: minimal browser chrome (M2)

Replaced by [design-no-bars.md](design-no-bars.md) on 2026-12-30. The band is gone.

Tracker: [daily-browser.md](daily-browser.md), M2.

## Problem

`bare --window` has no chrome. The shell (`shell.rs`) is keyboard-only, in the style of vimb. A user who does not know the keys cannot open a URL, change a page or go back. M2 adds a tab strip, back, forward, reload, an address bar and a loading bar. The mouse drives all of them. The vim keys stay.

## Current design

- `Shell` owns a `Vec<Slot>` of pages and the index of the current page. It is the `bare_window::App`.
- Each frame, the current page draws the whole buffer (`Page::frame`). Then `shell_draw::draw` paints an overlay on top: the command line, the hint labels, the find box and the page list. The page viewport is the whole window.
- Pointer and wheel events go to the current page unchanged. Positions are logical pixels, which are CSS pixels.
- `Keys` (`shell_keys.rs`) holds the modes and the line editor of the command line. `url_of` turns typed text into a URL or a search.
- `Page::loading()` tells if a document is on its way. `Page::idle()` gives the number of requests that wait.

## Options

### A. A chrome band above the page (chosen)

The shell keeps a band of `TOP` CSS pixels at the top of the window: a tab row and a tool row. The page gets the rest of the window as its viewport.

- Draw: the buffer is row-major, so the rows below the band are a full-width buffer of their own. The page draws into `out[top * width..]` at the size `(width, height - top)`. Page code does not change. The shell draws the band into the first `top` rows with the `shell_draw` helpers.
- Pointer: an event with `y < TOP` goes to the chrome hit test. Any other event goes to the page with `y - TOP`.
- Address bar: a click (or Ctrl+L) starts the existing command line, with the text in the bar instead of the bottom line. The first typed key replaces the URL. Enter runs `open <text>` through `url_of`. Escape cancels. This reuses the line editor and its keys.
- Loading bar: a 2 px line under the tool row. It has three states: the document is on its way (one third), the document shows and requests wait (two thirds), idle (hidden). No animation, so a loading page costs no extra frames.
- Cost: one fill of `width * TOP` pixels and some short text runs per frame. The page area shrinks by the same rows, so the pixels written per frame stay the same. The page lays out at a smaller height: hypothesis, no measurable change.

### B. Chrome as an HTML page

The chrome is a second `Page` with HTML and CSS, as in Firefox (XUL/HTML) or Vivaldi. It is easy to restyle. But it needs a second document, a second layout and a JS realm for the clicks: several MiB of RSS and a style and layout pass per change. This is against the first rule (speed and memory). Rejected.

### C. Overlay chrome over the page

The chrome draws over the top of the page, as the command line does now. There is no viewport change. But it hides page content, and the page gets clicks that the user aimed at the chrome unless each event is checked against a shape that moves. Rejected.

## Layout (CSS pixels, scaled at draw)

| Row     | Height | Content                                                                                                  |
| ------- | -----: | -------------------------------------------------------------------------------------------------------- |
| Tabs    |     30 | One tab per page, equal widths up to 220 px. Title cut to fit, `×` at the right. `+` after the last tab. |
| Tools   |     36 | `←` `→` `↻` buttons of 32 px, then the address field to the right edge.                                  |
| Loading |      2 | Inside the bottom of the tool row.                                                                       |

`TOP` is 66. A button that cannot act (no history back) is drawn grey.

Mouse: left click on a tab shows it. A middle click or a click on `×` closes it. `+` opens a new page and starts the address bar. The wheel over the band does nothing.

Keys that a user of other browsers expects, and that do not clash with the vim keys: Ctrl+L (address bar), Ctrl+T (new page and address bar), Ctrl+W (close page), Ctrl+Tab and Ctrl+Shift+Tab (next, previous page), F5 and Ctrl+R (reload). Alt+Left and Alt+Right already go back and forward.

`--no-chrome` keeps the keyboard-only window. The hosted page of `bare-mcp` (`control.rs`) does not use the shell, so the agent window does not change.

## Plan

Steps of about 300 lines or fewer, one PR each:

1. This document and the tracker.
2. Band: the page is drawn below `TOP` and gets the smaller viewport. Pointer events move by `TOP`. The tab row, the tool row and the loading bar are drawn. `--no-chrome`.
3. Mouse on the chrome: tabs, `×`, `+`, back, forward, reload.
4. Address bar editing and the keys above.
5. Real-window check: open 5 sites with the mouse only.

## Check

In a real window (nested Hyprland, offstage), open 5 sites with the mouse only: click the address bar, type, press Enter, click links, use back and forward, open and close tabs. Record a screenshot of each.

## Out of scope

Drag of tabs, a tab overflow menu, hover effects, favicons, URL completion from history (M3), a bookmark star (M3), a context menu.
