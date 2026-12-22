# Design: tabs, history, bookmarks and the file picker (M3)

Tracker: [daily-browser.md](daily-browser.md), M3. The profile directory and its write rule: [design-persistent-profile.md](design-persistent-profile.md).

## Problem

A daily browser keeps what the user did. Bare keeps cookies, `localStorage`, IndexedDB, permissions, service workers and caches in the profile (`profile.rs`). It does not keep the open tabs, the visited pages or bookmarks. A page cannot ask for a file: `<input type=file>` gets files only from a test driver.

M3 adds:

1. Tab restore after a restart, a crash or `kill -9`.
2. History, searched from the address bar.
3. Bookmarks.
4. A file picker for `<input type=file>` through the XDG desktop portal.

## Current design

- `Profile` holds a directory and an OS lock. Each file is `magic, payload, CRC-32`, written to a temporary file, `fsync`, then renamed. A crash leaves the old file or the new one.
- One `Saver` per shell writes the changed files at most once per second, and at drop.
- `Shell` holds `Vec<Slot>`: each slot is a live `Page`. Each page loads at once and runs its ticks.
- `bare --window URL` needs a URL.
- `Browser::drive_files` sets the files of a file input and fires `input` and `change` (used by `bare-drive` and `bare-mcp`).

## 1. Tab restore

### Options

A. **A session file, written on change (chosen).** `session.bin` holds the URL of each tab and the index of the current tab. The shell writes it when a URL, the tab list or the current tab changes, at most once per second, and at drop. A `kill -9` loses at most the last second. This is the Firefox `sessionstore` model without the form data and the scroll positions.

B. **The history log as the session.** The tabs come from the last entries of the history log. A closed tab and a navigation look the same in the log, so a crash restores closed tabs. Rejected.

C. **Keep the session in the page processes.** Bare has one process. Not applicable.

### Lazy tabs

Restoring 20 live pages costs 20 documents of RAM and CPU at start. Firefox loads a restored tab only when it is shown (`restore_on_demand`). Bare does the same: a slot holds `Option<Page>`. A restored tab has its URL and its name only (the name is in the session file, so the tab strip shows it before the load). It loads when it becomes the current tab. A lazy tab costs a few hundred bytes.

### Start

- `bare --window` with no URL: restore the session. With no session, open a blank tab with the address bar ready.
- `bare --window URL`: restore the session, then open `URL` in a new current tab.

### Format

```text
session = u32 current, u32 count, (str URL, str tab name)*
```

`about:blank` tabs are kept. A file with a bad CRC is ignored, as for the other profile files.

## 2. History

### Options

A. **An append-only log, loaded into a small index (chosen).** `history.log` gets one record per visit: time, URL and title. At start the shell reads it into `Vec<Entry { url, title, visits, last }>`, with one entry per URL. The address bar searches this vector on each key: a substring match on the URL and the title, ranked by visits and age, the first 8. A visit is an append of about 100 bytes, with no rewrite. When the log has more than twice as many records as entries, it is written again at start, compacted.

Cost: 10,000 entries are about 1.5 MiB of RAM and about 2 ms per search (a linear scan). The search runs only while the user types in the bar.

B. **SQLite, as Chrome and Firefox do.** Fast indexed search, but a big new dependency and a page cache of its own. Rejected for the size and the dependency.

C. **A trigram index in memory.** Faster search, but more RAM than the scan needs at this size. Can come later if the scan is slow.

### What counts as a visit

A document that the current tab commits (a load or a navigation), when its URL is `http` or `https`. `history.pushState` does not count. A private (no profile) window writes nothing.

### UI

While the address bar is open, a list of up to 8 suggestions shows below the field: bookmarks first, then history. A click on a suggestion, or Down and Up then Enter, opens it. Typed text with no pick opens through `url_of`, as now.

## 3. Bookmarks

`bookmarks.bin`: `u32 count, (str URL, str title)*`, written on change. Ctrl+D, or a star at the right of the address field, adds the current page or removes it. The star is filled when the page is a bookmark. Bookmarks show first in the suggestions. There are no folders.

## 4. File picker

### Options

A. **The XDG desktop portal over a small D-Bus client (chosen).** `org.freedesktop.portal.FileChooser.OpenFile` on the session bus. The portal shows the desktop's own dialog (GTK, KDE) outside the process, so Bare needs no toolkit. The client needs only: connect to `$DBUS_SESSION_BUS_ADDRESS`, `AUTH EXTERNAL`, `Hello`, `AddMatch` for the `Response` signal, one method call, and the parse of the `Response` signal (`a{sv}` with `uris: as`). That is a few hundred lines in `bare-os`, with no new dependency.

B. **The `zbus` crate.** A full D-Bus stack, async, many dependencies. Too large for one call. Rejected.

C. **Run `zenity` or `kdialog`.** Not always installed, and not the portal. Rejected.

### Flow

A click on a file input in the window calls the portal on a thread (the dialog can stay open for minutes). The answer comes back through the shell's wake. The shell gives the paths to `Browser::drive_files`, which fires `input` and `change`. `multiple` and `accept` map to the portal options `multiple` and `filters` (MIME types and globs). A cancel does nothing.

## Plan

Steps of about 300 lines or fewer, one PR each:

1. This document and the tracker.
2. Session restore with lazy tabs; `bare --window` with no URL.
3. The history log and the index.
4. The suggestions list in the address bar.
5. Bookmarks: the file, Ctrl+D, the star, the suggestions.
6. The D-Bus client and the portal call in `bare-os`.
7. File input clicks open the portal in the window.
8. Real-window check.

## Check

- `kill -9` the window with 3 tabs open, start `bare --window`: the 3 tabs come back, the current one loads.
- Type part of a visited page title in the bar: it shows in the list.
- A file input on a test page opens the portal dialog; the picked file name shows on the page.

## Out of scope

Form data and scroll positions in the session, history sync, bookmark folders, import from other browsers, a history page.
