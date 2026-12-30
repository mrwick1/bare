//! The shell of the window: a list of pages in one window, with no browser chrome: the page has the whole window. Over it come, only when they are
//! asked for, the edge (where am I), the box (search, address, commands), the strip of the open pages and the ring (`shell_view.rs`). The keys follow vimb:
//! modes, a `:` command line, link hints and find.
//!
//! # Keys (NORMAL mode; the page does not see them)
//!
//! | Key | Action |
//! |---|---|
//! | `j` `k` | scroll down and up by 60 px |
//! | `d` `u` | scroll half a window down and up |
//! | `gg` `G` | top, bottom |
//! | `H` `L` | back, forward in the history |
//! | `r` | reload |
//! | `o` `O` | command line with `open `, and with `open <current URL>` |
//! | `t` | command line with `tabopen ` |
//! | `gt` `gT` | next page, previous page |
//! | `x` | close the page (the last one closes the window) |
//! | `y` `p` | copy the URL; open the URL on the clipboard |
//! | `f` `F` | hints: click the element; open the link in a new page |
//! | `i` | focus the first text field (INSERT) |
//! | `/` `n` `N` | find; next match; previous match |
//! | `:` | command line |
//!
//! In NORMAL and INSERT, the keys of other browsers act too: Ctrl+L (the box, with the address), Ctrl+T (the box, for a new page), Ctrl+W
//! (close, back to the page before), Ctrl+PageDown and Ctrl+PageUp (next and previous page), Ctrl+R and F5 (reload). Ctrl+Tab goes to the page
//! shown before this one. While Ctrl stays down the strip shows the pages, the last shown first: Tab moves, the release of Ctrl lands, and
//! Escape cancels. On a Mac, Command takes the place of Ctrl, but not for Ctrl+Tab.
//!
//! The ring: hold the right button, move, and release on back, forward, reload, close, new page or one of the last pages. A right click with no
//! move goes to the page. So does each right press with Shift.
//!
//! Any other key, and any other key with Ctrl, Alt or Meta, goes to the page (Alt+Left still goes back).
//!
//! INSERT starts by itself when an editable element has the focus, and ends when the focus leaves. Every key goes to the page there.
//! Escape goes to the page, then takes the focus off the element and returns to NORMAL.
//!
//! COMMAND line: type; Backspace, Delete, Left, Right, Home, End; Ctrl+U clears; Ctrl+W deletes a word; Ctrl+V pastes; Up and Down walk
//! the commands of this run; Tab completes a command name; Enter runs; Escape cancels. Commands: `open|o URL`, `tabopen|t URL`,
//! `buffers|ls`, `buffer|b N`, `bdelete|bd [N]`, `reload|r`, `back`, `forward`, `quit|q`. Pages are numbered from 1, as in the title.
//! URL rule: a scheme stays; `localhost` and an IP address get `http://`; text with a dot and no space gets `https://`; the rest is a
//! search (`shell_keys::SEARCH`).
//!
//! HINT: type the letters of a label (home row); a complete label acts. Escape cancels. FIND: type the text, Enter; `[k/n]` shows
//! for 3 seconds, the match is selected and boxed until Escape.
//!
//! # Pages
//!
//! `Shell` is the `bare_window::App` of `bare --window URL`. It owns the pages and shows the current one. The window size goes to every
//! page, the input and the frame go to the current page, and the tick goes to every page: a page in the background keeps its timers,
//! its fetches and its WebSockets alive.
//!
//! A page opened by the shell (`open`) shares the `localStorage`, the cookies, the `indexedDB` stores and the permissions of the first
//! page, and has its own `sessionStorage` (`WebStorage::new_session`): a new tab of one browser. It shares the network client too.
//! One `Saver` writes the profile for all the pages. The shell owns it, so closing a page never stops the saves, and the drop of the
//! shell writes the last changes.
//!
//! `window.open(url)` and a link with `target=_blank` open a page and switch to it. The shell does it with the `agent` policy: the
//! policy records `Event::Tab`, and the shell reads the events after each input event and tick. The policy answers the dialogs as a
//! window with no policy does (`alert` does nothing, `confirm` gives false, `prompt` gives null); the shell drops the dialog events.
//!
//! The title of the window is `[i/n] <document.title or URL> — bare`. It changes when the page, its title or the count changes.
//!
//! The keys, the status line and the hints are in `shell_keys.rs` (the logic), `shell_page.rs` (what the keys do to a page) and
//! `shell_draw.rs` (the overlay).
//!
//! Gaps: `window.open` still gives `null` (the page gets no window object, so it cannot script the new page). A page has no
//! `window.opener`. There is no config file, no bookmark, no history file, no download list and no tab strip.

use crate::browser_navigation::WebStorage;
use crate::page::Page;
use bare_net::http::Client;
use crate::shell_draw::{self, Label, Overlay};
use crate::shell_keys::{self, Act, Cmd, Key, Keys, Mode};
use crate::shell_page::{self, Cand, Found, Move};
use crate::shell_view::{self, Hit, Load};
use bare_window::{App, Control, Event};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a message stays in the status line.
const MESSAGE: Duration = Duration::from_secs(3);
/// How long the edge shows a new site.
const SAY: Duration = Duration::from_millis(1400);
/// The strip shows when Ctrl is held this long. A short Ctrl+Tab goes to the last page with nothing drawn.
const HOLD: Duration = Duration::from_millis(120);
/// How long the ring takes to open, and a spoke to become the picked one.
const MOTION: Duration = Duration::from_millis(120);
/// The most time that one frame of the motion counts for.
const FRAME: Duration = Duration::from_millis(17);
/// The most rows of the box.
const ROWS: usize = 8;

/// What the next answer of the clipboard is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paste {
    Open,
    Line,
}

/// The text that `/` searched, and the match that is boxed now.
struct Search {
    needle: String,
    cur: usize,
    mark: Option<Found>,
    /// The document that the match belongs to (`Page::doc_key`).
    doc: usize,
}

/// One page of the list, with the URL that it was asked to load (the page has no document yet while it loads).
struct Slot {
    /// `None`: a restored tab that has not been shown yet. The current slot always has its page.
    page: Option<Page>,
    asked: String,
    /// The name of its tab: the title, or the URL. `names` sets it again when the document key moved from `named`.
    name: String,
    named: (usize, u64, u64),
    /// The turn that this page was last shown in (`View::turn`): the strip has the newest first.
    used: u64,
}

/// What a row of the box does.
#[derive(Clone, PartialEq, Debug)]
enum Go {
    /// Open the text of the box: an address, or a search.
    Text,
    Page(usize),
    Url(String),
    Do(Act),
}

/// The rows of the box: the text they are for (`None`: the box is closed), the rows and the pick.
#[derive(Default)]
struct Suggest {
    text: Option<String>,
    rows: Vec<(Go, shell_view::Row)>,
    pick: Option<usize>,
}

/// The strip of the open pages, while it is open.
struct Strip {
    /// The pages, the last shown first, and the picked one.
    order: Vec<usize>,
    at: usize,
    /// When it shows (`HOLD` after the first Tab), and whether it does.
    due: Instant,
    shown: bool,
    /// Ctrl holds it: the release lands. Else (a click on the count) a click or Enter lands.
    held: bool,
    pics: Vec<Option<shell_view::Pic>>,
}

/// The right button is down. The page does not see the press yet: a move opens the ring, and a release without one gives the page its click.
struct Ring {
    x: f64,
    y: f64,
    press: Event,
    open: bool,
    /// What each direction does, made when the ring opens, and the one that a release takes.
    spokes: Vec<(Go, shell_view::Spoke)>,
    hot: Option<usize>,
    /// The motion: how far it has opened, how much each spoke shows as the picked one (0 to 1), and the time of the last frame.
    grow: f32,
    heat: Vec<f32>,
    last: Instant,
    /// The page under the ring, in buffer pixels: a frame of the motion does not paint a page again that did not change.
    under: Vec<u32>,
    /// The current page and the count of the pages at the press.
    of: (usize, usize),
}

impl Ring {
    /// Go on with the motion for a frame at `now`. Gives whether it is not at its end yet.
    fn step(&mut self, now: Instant) -> bool {
        // The ring waits with no frames between two moves, so a long time since the last one counts as one frame.
        let part = (now - self.last).min(FRAME).div_duration_f32(MOTION);
        self.last = now;
        self.grow = (self.grow + part).min(1.0);
        let mut more = self.grow < 1.0;
        for (i, t) in self.heat.iter_mut().enumerate() {
            let to = if self.hot == Some(i) { 1.0 } else { 0.0 };
            *t += (to - *t).clamp(-part, part);
            more |= *t != to;
        }
        more
    }
}

/// The state of what shows over the page (`shell_view.rs`).
#[derive(Default)]
struct View {
    /// The pointer is on the edge, and its last height.
    hover: bool,
    y: f64,
    /// The edge shows by itself until then: the page or the site is a new one.
    say: Option<Instant>,
    site: (usize, String),
    /// The edge as the window has it now: the buttons of the title bar follow it.
    lit: Option<bool>,
    strip: Option<Strip>,
    ring: Option<Ring>,
    turn: u64,
    /// The box opens its answer in a new page.
    fresh: bool,
    /// The view took a press: it takes the release too.
    grab: bool,
}

impl Slot {
    fn new(page: Option<Page>, url: &str, name: &str) -> Slot {
        Slot { page, asked: url.to_string(), name: name.to_string(), named: (usize::MAX, 0, 0), used: 0 }
    }

    fn url(&mut self) -> String {
        self.page.as_mut().and_then(|p| p.url()).unwrap_or_else(|| self.asked.clone())
    }
}

/// The writes of the tabs: the key of what is on disk, and when the last write was.
#[derive(Default)]
struct Session {
    saved: u64,
    last: Option<Instant>,
    /// The revision of the HSTS hosts that is in the profile.
    hsts: u64,
}

pub struct Shell {
    pages: Vec<Slot>,
    cur: usize,
    net: Client,
    root: WebStorage,
    saver: Option<crate::profile::Saver>,
    /// The window buffer in device pixels, and the device pixels for each CSS pixel.
    size: (u32, u32),
    scale: f32,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The title that the window shows, and what it was made from (the page, the count, the document key).
    shown: String,
    made: (usize, usize, (usize, u64, u64)),
    keys: Keys,
    /// The message of the status line, and when it goes.
    message: Option<(String, Instant)>,
    /// The elements that have a label in HINT mode.
    cands: Vec<Cand>,
    search: Option<Search>,
    /// Is the list of pages (`:buffers`) shown?
    listing: bool,
    want: Option<Paste>,
    painter: bare_paint::Painter,
    /// The profile that keeps the tabs (`session.bin`), and what was written there.
    profile: Option<crate::profile::Profile>,
    session: Session,
    /// The visits of all tabs (`visit_log.rs`).
    history: crate::visit_log::History,
    suggest: Suggest,
    view: View,
    /// The file dialog (`bare_os::portal`), and the answer that the window waits for: the tab, the document and the input.
    picker: Picker,
    /// The bookmarks (`bookmarks.bin`): URL and title, in the order they were added.
    bookmarks: Vec<(String, String)>,
    /// Do the edge and the strip show (`--no-chrome`: they do not), and the load state of the page?
    chrome: bool,
    load: Load,
    /// What the shell asked of the window (a `Control` cannot be read outside its crate): for the tests.
    #[cfg(test)]
    pub(crate) sent: Vec<String>,
}

impl Shell {
    /// A shell over its first page. The shell takes the saver of the page, and opens the next pages in `net`.
    pub fn new(mut first: Page, url: &str, net: Client, size: (u32, u32)) -> Shell {
        first.show_load_errors();
        let saver = first.saver.take();
        let root = first.storage().unwrap_or_default();
        // The pages ask for tabs, and answer the dialogs as with no policy.
        crate::agent::set_policy(false, None);
        let profile = saver.as_ref().map(|s| s.profile().clone());
        let history = profile.as_ref().map_or_else(crate::visit_log::History::in_memory, crate::visit_log::History::open);
        let bookmarks = profile.as_ref().map(crate::profile::Profile::load_bookmarks).unwrap_or_default();
        let mut s = Shell { pages: vec![Slot::new(Some(first), url, url)], cur: 0, net, root, saver, profile, session: Session::default(), history, suggest: Suggest::default(), view: View::default(), picker: Picker { open: bare_os::portal::open_files, wait: None }, bookmarks, size, scale: 1.0, wake: None, shown: String::new(), made: (usize::MAX, 0, (0, 0, 0)), keys: Keys::new(), message: None, cands: Vec::new(), search: None, listing: false, want: None, painter: bare_paint::Painter::new(), chrome: false, load: Load::Done, #[cfg(test)] sent: Vec::new() };
        if let Some(p) = s.profile.clone() {
            s.load_hsts(&p);
        }
        s
    }

    /// Every page calls `wake` when a job ends, so the window loop sleeps until then (`Page::wake_on_done`).
    pub fn wake_on_done(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        for p in self.pages.iter_mut().filter_map(|s| s.page.as_mut()) {
            Shell::hook(p, &wake);
        }
        self.wake = Some(wake);
    }

    fn hook(page: &mut Page, wake: &Arc<dyn Fn() + Send + Sync>) {
        let wake = wake.clone();
        page.moving = true;
        page.wake_on_done(move || wake());
    }

    /// Show the edge and the strip.
    pub fn set_chrome(&mut self, on: bool) {
        self.chrome = on;
    }

    /// The size of the window in CSS pixels.
    fn css(&self) -> (i32, i32) {
        ((self.size.0 as f32 / self.scale).round() as i32, (self.size.1 as f32 / self.scale).round() as i32)
    }

    /// What the loading bar shows now.
    #[cfg(test)]
    pub(crate) fn loading_bar(&self) -> Load {
        self.load
    }

    /// The load state of the current page, for the loading bar.
    fn load_now(&mut self) -> Load {
        let page = self.page();
        if page.loading() {
            return Load::Doc;
        }
        match page.browser() {
            // As in other browsers, the bar ends at the load event: a fetch after it does not count.
            Some(b) if b.loaded() => Load::Done,
            Some(_) => Load::Rest,
            None => Load::Doc,
        }
    }

    /// The index of the current page.
    pub fn current(&self) -> usize {
        self.cur
    }

    /// The current page.
    pub fn page(&mut self) -> &mut Page {
        self.pages[self.cur].page.as_mut().expect("the current tab has its page")
    }

    /// Page `i`.
    #[cfg(test)]
    pub(crate) fn page_at(&mut self, i: usize) -> &mut Page {
        self.pages[i].page.as_mut().expect("tab i has its page")
    }

    /// Has tab `i` its page (it is not a restored tab that waits)?
    #[cfg(test)]
    pub(crate) fn loaded(&self, i: usize) -> bool {
        self.pages[i].page.is_some()
    }

    /// Keep the tabs in `profile` (the shell takes the profile of the saver of its first page; a test gives one).
    #[cfg(test)]
    pub(crate) fn use_profile(&mut self, profile: crate::profile::Profile) {
        self.bookmarks = profile.load_bookmarks();
        self.load_hsts(&profile);
        self.profile = Some(profile);
    }

    /// Ask `open` for files in place of the file dialog of the desktop.
    #[cfg(test)]
    pub(crate) fn set_picker(&mut self, open: fn(&bare_os::portal::Pick) -> Result<Vec<std::path::PathBuf>, String>) {
        self.picker.open = open;
    }

    /// Show the file dialog for a file input that asked, on a thread: the dialog can stay open for minutes. One at a time.
    fn ask_files(&mut self, ask: crate::agent::FileAsk) {
        if self.picker.wait.is_some() {
            return;
        }
        let pick = bare_os::portal::Pick { title: if ask.multiple { "Open files" } else { "Open file" }.into(), multiple: ask.multiple, filters: filters(&ask.accept) };
        let (tx, rx) = std::sync::mpsc::channel();
        let (open, wake) = (self.picker.open, self.wake.clone());
        std::thread::spawn(move || {
            let _ = tx.send(open(&pick));
            if let Some(w) = wake {
                w();
            }
        });
        let doc = self.page().doc_id();
        self.picker.wait = Some((self.cur, doc, ask.node, rx));
    }

    /// Give the chosen files to the input that asked. True when the page may have changed.
    fn take_files(&mut self) -> bool {
        let Some((tab, doc, node, rx)) = &self.picker.wait else { return false };
        let (tab, doc, node) = (*tab, *doc, *node);
        let answer = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Ok(a) => a,
            Err(_) => Ok(Vec::new()),
        };
        self.picker.wait = None;
        let paths: Vec<String> = match answer {
            Ok(p) => p.iter().map(|p| p.to_string_lossy().into_owned()).collect(),
            Err(e) => return (self.say(e), true).1,
        };
        let Some(page) = self.pages.get_mut(tab).and_then(|s| s.page.as_mut()) else { return false };
        if paths.is_empty() || page.doc_id() != doc {
            return false;
        }
        if let Err(e) = page.upload(crate::control::Handle { doc, node }, &paths) {
            self.say(format!("upload: {e:?}"));
        }
        true
    }

    /// Add the HSTS hosts of the profile to the client.
    fn load_hsts(&mut self, profile: &crate::profile::Profile) {
        let mut h = self.net.hsts();
        h.import(profile.load_hsts());
        self.session.hsts = h.rev();
    }

    /// Write the HSTS hosts when they changed.
    fn save_hsts(&mut self) {
        let Some(p) = &self.profile else { return };
        let (rev, list) = {
            let h = self.net.hsts();
            (h.rev(), (h.rev() != self.session.hsts).then(|| h.export(bare_net::hsts::now())))
        };
        let Some(list) = list else { return };
        if let Err(e) = p.save_hsts(&list) {
            eprintln!("bare: {e}");
        }
        self.session.hsts = rev;
    }

    /// The current page is a bookmark.
    pub(crate) fn is_bookmark(&mut self) -> bool {
        let url = self.pages[self.cur].url();
        self.bookmarks.iter().any(|b| b.0 == url)
    }

    /// Add the current page to the bookmarks, or remove it, and write the file.
    fn toggle_bookmark(&mut self) {
        let url = self.pages[self.cur].url();
        if !url.starts_with("http") {
            return self.say("only web pages can be bookmarks".to_string());
        }
        let n = self.bookmarks.len();
        self.bookmarks.retain(|b| b.0 != url);
        if self.bookmarks.len() == n {
            let title = self.page().title();
            self.bookmarks.push((url, title));
        }
        if let Some(p) = &self.profile
            && let Err(e) = p.save_bookmarks(&self.bookmarks)
        {
            self.say(e);
        }
    }

    /// The visits of all tabs.
    pub fn history(&self) -> &crate::visit_log::History {
        &self.history
    }

    /// Is the box open?
    fn asking(&self) -> bool {
        self.keys.bar && self.keys.mode == Mode::Command
    }

    /// Make the rows of the box again when its text changed. The address that the box starts with counts as no text.
    fn update_suggest(&mut self) {
        let text = self.asking().then(|| if self.keys.fresh { "" } else { self.keys.line.trim() });
        if text == self.suggest.text.as_deref() {
            return;
        }
        let text = text.map(str::to_string);
        let rows = text.as_deref().map(|t| self.rows(t)).unwrap_or_default();
        // Enter does what was typed, unless the user moves the pick.
        let pick = text.as_ref().is_some_and(|t| !t.is_empty()).then_some(0);
        self.suggest = Suggest { text, rows, pick };
    }

    /// The rows for `text`: what was typed, the open pages, the bookmarks, the history and the commands. No text: the open pages and the bookmarks.
    fn rows(&mut self, text: &str) -> Vec<(Go, shell_view::Row)> {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let hit = |a: &str, b: &str| words.iter().all(|w| a.to_lowercase().contains(w) || b.to_lowercase().contains(w));
        let row = |label: &str, url: &str, note: String| shell_view::Row { label: if label.is_empty() { url } else { label }.to_string(), note, site: Some(shell_view::site(url)) };
        let room = ROWS.min(shell_view::box_rows(self.css().1));
        let mut rows = Vec::new();
        if !text.is_empty() {
            let url = shell_keys::url_of(text);
            let (label, note) = if url.starts_with(shell_keys::SEARCH) { (format!("Search for “{text}”"), "Web") } else { (url, "Address") };
            rows.push((Go::Text, shell_view::Row { label, note: note.into(), site: None }));
        }
        let mut seen = vec![self.pages[self.cur].url()];
        for i in self.order() {
            let (url, name) = (self.pages[i].url(), self.pages[i].name.clone());
            if !seen.contains(&url) && hit(&url, &name) {
                rows.push((Go::Page(i), row(&name, &url, "Open".into())));
                seen.push(url);
            }
        }
        let marks = self.bookmarks.iter().map(|b| (b.0.as_str(), b.1.as_str(), "Bookmark".to_string()));
        let visits = self.history.search(text, room + seen.len()).into_iter().map(|e| (e.url.as_str(), e.title.as_str(), shell_view::site(&e.url)));
        for (url, title, note) in marks.chain(visits) {
            if rows.len() < room && !seen.iter().any(|s| s == url) && hit(url, title) {
                rows.push((Go::Url(url.to_string()), row(title, url, note)));
                seen.push(url.to_string());
            }
        }
        rows.truncate(room);
        if text.chars().count() > 1 {
            let mark = if self.is_bookmark() { "Remove the bookmark" } else { "Bookmark this page" };
            let all = [("Close this page", Act::ClosePage), ("Go back", Act::Back), ("Go forward", Act::Forward), ("Reload this page", Act::Reload), (mark, Act::Bookmark), ("Copy the address", Act::CopyUrl)];
            let found: Vec<_> = all.into_iter().filter(|c| hit(c.0, "")).take(room.saturating_sub(1)).collect();
            rows.truncate(room - found.len().min(room));
            rows.extend(found.into_iter().map(|(l, a)| (Go::Do(a), shell_view::Row { label: l.into(), note: "Command".into(), site: None })));
        }
        rows
    }

    /// The URLs of the pages that the box offers now.
    #[cfg(test)]
    pub(crate) fn suggestions(&mut self) -> Vec<String> {
        self.update_suggest();
        let go: Vec<Go> = self.suggest.rows.iter().map(|r| r.0.clone()).collect();
        go.into_iter().filter_map(|g| match g { Go::Page(i) => Some(self.pages[i].url()), Go::Url(u) => Some(u), _ => None }).collect()
    }

    /// The labels of the rows of the box.
    #[cfg(test)]
    pub(crate) fn labels(&mut self) -> Vec<String> {
        self.update_suggest();
        self.suggest.rows.iter().map(|r| r.1.label.clone()).collect()
    }

    /// Do what row `i` of the box says, and close the box.
    fn take_row(&mut self, i: usize, ctl: &mut Control) {
        let go = self.suggest.rows[i].0.clone();
        let text = self.suggest.text.clone().unwrap_or_default();
        self.close_box();
        self.take(go, &text, ctl);
    }

    fn take(&mut self, go: Go, text: &str, ctl: &mut Control) {
        match go {
            Go::Text => self.go(&shell_keys::url_of(text)),
            Go::Page(i) => drop(self.switch(i)),
            Go::Url(url) => self.go(&url),
            Go::Do(act) => self.act(act, ctl),
        }
    }

    /// Open the answer of the box: in the current page, or in a new one. A blank page is used, not left behind.
    fn go(&mut self, url: &str) {
        if std::mem::take(&mut self.view.fresh) && self.pages[self.cur].url() != "about:blank" {
            if let Err(e) = self.open(url, true) {
                self.say(e);
            }
            return;
        }
        self.navigate(Some(url));
    }

    fn close_box(&mut self) {
        self.keys.reset();
        self.keys.bar = false;
        self.follow_focus(false);
        self.update_suggest();
    }

    /// The pages, the last shown first.
    fn order(&mut self) -> Vec<usize> {
        self.seen();
        let mut all: Vec<usize> = (0..self.pages.len()).collect();
        all.sort_by_key(|&i| std::cmp::Reverse(self.pages[i].used));
        all
    }

    /// The current page is the last shown.
    fn seen(&mut self) {
        let slot = &mut self.pages[self.cur];
        if slot.used != self.view.turn || slot.used == 0 {
            self.view.turn += 1;
            slot.used = self.view.turn;
        }
    }

    /// Ctrl+Tab: open the strip, or move its pick. `held`: Ctrl is down, and its release lands.
    fn step_strip(&mut self, d: isize, held: bool) {
        if self.pages.len() < 2 {
            return;
        }
        match &mut self.view.strip {
            Some(s) => s.shown = true,
            None => {
                let order = self.order();
                let pics = order.iter().map(|_| None).collect();
                self.view.strip = Some(Strip { order, at: 0, due: Instant::now() + if held { HOLD } else { Duration::ZERO }, shown: !held, held, pics });
            }
        }
        if let Some(s) = &mut self.view.strip {
            s.at = (s.at as isize + d).rem_euclid(s.order.len() as isize) as usize;
        }
    }

    /// Close the strip and show page `at` of it.
    fn land(&mut self, at: usize) {
        if let Some(i) = self.view.strip.take().and_then(|s| s.order.get(at).copied()) {
            self.switch(i);
            self.follow_focus(false);
        }
    }

    /// The pages of the strip that is open, and the pick.
    #[cfg(test)]
    pub(crate) fn strip(&self) -> Option<(&[usize], usize, bool)> {
        self.view.strip.as_ref().map(|s| (s.order.as_slice(), s.at, s.shown))
    }

    /// Make one picture that the strip shows and does not have. The page paints into the buffer of the window, which the current page paints over
    /// after it, so a picture needs no canvas of its own. Gives whether another one waits.
    fn picture(&mut self, out: &mut [u32]) -> bool {
        let ((w, h), n) = (self.size, self.css().0);
        let Some(s) = self.view.strip.as_mut().filter(|s| s.shown) else { return false };
        let shown = shell_view::strip_shown(n, s.order.len(), s.at);
        let pages = &self.pages;
        let mut wait = shown.filter(|&k| s.pics[k].is_none() && pages[s.order[k]].page.as_ref().is_some());
        let Some(k) = wait.next() else { return false };
        let more = wait.next().is_some();
        let page = self.pages[s.order[k]].page.as_mut().expect("filtered above");
        if !page.paint_into(&mut bare_paint::canvas::Canvas::over(w, h, out)) {
            out.fill(shell_view::blank());
        }
        s.pics[k] = Some(shell_view::Pic::of(out, w as usize, h as usize, self.scale));
        more
    }

    /// Does the edge show?
    pub(crate) fn edge(&self) -> bool {
        self.chrome && self.view.strip.is_none() && !self.ringing() && !self.asking() && (self.view.hover || self.view.say.is_some())
    }

    /// Is the ring open?
    fn ringing(&self) -> bool {
        self.view.ring.as_ref().is_some_and(|r| r.open)
    }

    /// The labels of the ring that is open, and the one that a release takes.
    #[cfg(test)]
    pub(crate) fn ring(&self) -> Option<(Vec<&str>, Option<&str>)> {
        let r = self.view.ring.as_ref().filter(|r| r.open)?;
        Some((r.spokes.iter().map(|s| s.1.label.as_str()).collect(), r.hot.map(|i| r.spokes[i].1.label.as_str())))
    }

    /// How far the ring has opened, and how much its picked spoke shows as picked.
    #[cfg(test)]
    pub(crate) fn ring_motion(&self) -> Option<(f32, Option<f32>)> {
        self.view.ring.as_ref().filter(|r| r.open).map(|r| (r.grow, r.hot.map(|i| r.heat[i])))
    }

    /// What the ring offers. Each thing always has the same direction, so that the hand learns it.
    fn spokes(&mut self) -> Vec<(Go, shell_view::Spoke)> {
        use shell_view::{DOWN, DOWN_LEFT, DOWN_RIGHT, LEFT, RIGHT, Spoke, UP, UP_LEFT, UP_RIGHT};
        let act = |label: &str, act: Act, angle: f32| (Go::Do(act), Spoke { label: label.into(), site: None, angle });
        let (back, forward) = self.page().history_ends();
        let mut all = vec![act("Reload", Act::Reload, DOWN_LEFT), act("New page", Act::NewTab, DOWN_RIGHT)];
        if back {
            all.push(act("Back", Act::Back, LEFT));
        }
        if forward {
            all.push(act("Forward", Act::Forward, RIGHT));
        }
        if self.pages.len() > 1 {
            all.push(act("Close page", Act::ClosePage, DOWN));
        }
        // The page shown before this one is straight up.
        for (i, angle) in self.order().into_iter().skip(1).zip([UP, UP_LEFT, UP_RIGHT]) {
            let (label, url) = (self.pages[i].name.clone(), self.pages[i].url());
            all.push((Go::Page(i), Spoke { label, site: Some(shell_view::site(&url)), angle }));
        }
        all
    }

    /// A pointer event while the right button is down, or the press that starts it. `None`: it is not for the ring.
    fn ring_pointer(&mut self, event: &Event, ctl: &mut Control) -> Option<bool> {
        let (w, h) = self.css();
        let busy = self.view.strip.is_some() || self.asking();
        let Some(mut r) = self.view.ring.take() else {
            if let Event::PointerButton { x, y, button: 2, buttons, pressed: true, mods } = *event
                && self.chrome
                && !busy
                && !mods.shift
                && buttons & !2 == 0
                && !(self.edge() && y < shell_view::EDGE as f64)
            {
                self.view.ring = Some(Ring { x, y, press: event.clone(), open: false, spokes: Vec::new(), hot: None, grow: 0.0, heat: Vec::new(), last: Instant::now(), under: Vec::new(), of: (self.cur, self.pages.len()) });
                return Some(true);
            }
            return None;
        };
        if busy {
            // A key opened something over the page.
            self.view.grab = true;
            return None;
        }
        let hot = |r: &Ring, x, y| shell_view::ring_hot((w, h), (r.x, r.y), &r.spokes.iter().map(|s| &s.1).collect::<Vec<_>>(), (x, y));
        match *event {
            // The release went to another window.
            Event::PointerMove { buttons, .. } if buttons & 2 == 0 => {
                self.sync(ctl, r.open);
                return None;
            }
            Event::PointerMove { x, y, .. } => {
                self.view.y = y;
                let mut changed = false;
                if !r.open && (x - r.x).hypot(y - r.y) > 8.0 {
                    r.spokes = self.spokes();
                    r.heat = vec![0.0; r.spokes.len()];
                    (r.open, changed) = (true, true);
                }
                if r.open {
                    let now = hot(&r, x, y);
                    changed |= now != r.hot;
                    r.hot = now;
                    ctl.set_cursor(bare_window::Cursor::Default);
                }
                self.view.ring = Some(r);
                self.sync(ctl, changed);
            }
            Event::PointerButton { x, y, button: 2, pressed: false, .. } if r.open => {
                if let Some(i) = hot(&r, x, y) {
                    self.take(r.spokes.swap_remove(i).0, "", ctl);
                    if !self.asking() {
                        self.follow_focus(false);
                    }
                }
                self.tabs();
                self.sync(ctl, true);
            }
            // No move, or a second button: the page gets the press that it waits for, and then this event.
            Event::PointerButton { .. } if !r.open => {
                self.page().event(r.press, ctl);
                return Some(false);
            }
            Event::PointerButton { .. } | Event::Wheel { .. } if r.open => self.view.ring = Some(r),
            _ => {
                self.view.ring = Some(r);
                return Some(false);
            }
        }
        Some(true)
    }

    /// Give `f` what the edge shows.
    fn with_edge<R>(&mut self, f: impl FnOnce(&mut Shell, &shell_view::Edge) -> R) -> R {
        let (url, title) = (self.pages[self.cur].url(), self.pages[self.cur].name.clone());
        let (marked, pages) = (self.is_bookmark(), self.pages.len());
        f(self, &shell_view::Edge { url: &url, title: &title, marked, pages })
    }

    /// The parts of the edge.
    #[cfg(test)]
    pub(crate) fn edge_places(&mut self) -> shell_view::EdgePlaces {
        let w = self.css().0;
        self.with_edge(|_, e| e.places(w))
    }

    /// Draw what shows over the page.
    fn draw_view(&mut self, out: &mut [u32]) {
        let (size, scale) = (self.css(), self.scale);
        let canvas = &mut bare_paint::canvas::Canvas::over(self.size.0, self.size.1, out);
        let out = &mut shell_draw::Out { canvas, scale };
        if self.chrome {
            shell_view::draw_load(out, size.0, self.load);
        }
        if self.edge() {
            self.with_edge(|s, e| e.draw(out, &mut s.painter.glyphs, size.0));
        }
        self.update_suggest();
        if self.asking() {
            let rows: Vec<&shell_view::Row> = self.suggest.rows.iter().map(|r| &r.1).collect();
            let asks = shell_view::Asks { text: &self.keys.line, caret: self.keys.caret, all: self.keys.fresh, rows: &rows, pick: self.suggest.pick };
            shell_view::draw_box(out, &mut self.painter.glyphs, size, &asks);
        }
        if let Some(s) = self.view.strip.take_if(|s| s.shown) {
            let pages: Vec<_> = s.order.iter().zip(&s.pics).map(|(&i, p)| (shell_view::site(&self.pages[i].url()), p.as_ref())).collect();
            shell_view::draw_strip(out, &mut self.painter.glyphs, size, &pages, s.at);
            self.view.strip = Some(s);
        }
        if let Some(r) = self.view.ring.as_ref().filter(|r| r.open) {
            let spokes: Vec<_> = r.spokes.iter().map(|s| &s.1).collect();
            shell_view::draw_ring(out, &mut self.painter.glyphs, size, (r.x, r.y), &shell_view::site(&self.pages[self.cur].url()), &spokes, r.grow, &r.heat);
        }
    }

    /// A pointer event while the edge, the box or the strip may want it. `true`: the page does not see it.
    fn view_pointer(&mut self, event: &Event, ctl: &mut Control) -> bool {
        if let Some(taken) = self.ring_pointer(event, ctl) {
            return taken;
        }
        let (w, h) = self.css();
        if let Event::PointerMove { mods, .. } = event
            && self.view.strip.as_ref().is_some_and(|s| s.held && !mods.ctrl)
        {
            // The release of Ctrl went to another window.
            let at = self.view.strip.as_ref().map_or(0, |s| s.at);
            self.land(at);
            self.sync(ctl, true);
        }
        match *event {
            Event::PointerButton { pressed: false, .. } if std::mem::take(&mut self.view.grab) => return true,
            Event::PointerButton { x, y, button, pressed: true, .. } => {
                if let Some(s) = &self.view.strip {
                    let shown = shell_view::strip_shown(w, s.order.len(), s.at);
                    let hit = shown.clone().find(|&i| shell_view::within(&shell_view::strip_page(w, h, &shown, i), x, y));
                    match hit {
                        Some(i) => self.land(i),
                        None => self.view.strip = None,
                    }
                } else if self.asking() {
                    self.update_suggest();
                    match (0..self.suggest.rows.len()).find(|&i| shell_view::within(&shell_view::box_row(w, h, i), x, y)) {
                        Some(i) => self.take_row(i, ctl),
                        None if shell_view::on_box(w, h, self.suggest.rows.len(), x, y) => {}
                        None => self.close_box(),
                    }
                } else if self.edge() && y < shell_view::EDGE as f64 {
                    match (self.with_edge(|_, e| e.hit(w, x, y)), button) {
                        (Hit::Back, 0) => self.act(Act::Back, ctl),
                        (Hit::Forward, 0) => self.act(Act::Forward, ctl),
                        (Hit::Site, 0) => self.act(Act::Address, ctl),
                        (Hit::Star, 0) => self.act(Act::Bookmark, ctl),
                        (Hit::Pages, 0) => self.step_strip(0, false),
                        (Hit::Rest, 0) => ctl.drag_window(),
                        _ => {}
                    }
                } else {
                    return false;
                }
                self.view.grab = true;
                self.sync(ctl, true);
            }
            Event::PointerMove { x, y, buttons, .. } => {
                self.view.y = y;
                if self.view.strip.is_some() {
                } else if self.asking() {
                    let over = (0..self.suggest.rows.len()).find(|&i| shell_view::within(&shell_view::box_row(w, h, i), x, y));
                    if over.is_some() && over != self.suggest.pick {
                        self.suggest.pick = over;
                        ctl.redraw();
                    }
                } else if self.chrome && (buttons == 0 || self.view.grab) {
                    let on = y < if self.edge() { shell_view::EDGE as f64 } else { shell_view::REACH };
                    if on != self.view.hover {
                        self.view.hover = on;
                        self.sync(ctl, true);
                    }
                    if !on && !self.view.grab {
                        return false;
                    }
                } else {
                    return false;
                }
                ctl.set_cursor(bare_window::Cursor::Default);
            }
            Event::PointerLeave => {
                // The pointer went out over the top: a window button of a Mac can be the aim, so the edge stays a moment.
                if self.chrome && (self.view.hover || self.view.y < shell_view::EDGE as f64) {
                    self.view.hover = false;
                    self.view.say = Some(Instant::now() + SAY);
                    self.sync(ctl, true);
                }
                return false;
            }
            Event::Wheel { .. } => return self.asking() || self.view.strip.is_some(),
            _ => return false,
        }
        true
    }

    /// A key while the strip or the ring is open, or the Ctrl+Tab that opens the strip. `true`: nothing else sees it.
    fn strip_key(&mut self, key: &str, pressed: bool, mods: bare_window::Mods) -> bool {
        let open = self.view.strip.as_ref().map(|s| (s.at, s.held));
        if !self.chrome || !pressed {
            return false;
        }
        if self.ringing() {
            if key == "Escape" {
                // The release of the button comes later.
                (self.view.ring, self.view.grab) = (None, true);
            }
            self.keys.eat(key);
            return true;
        }
        match (key, open) {
            ("Tab", _) if mods.ctrl && matches!(self.keys.mode, Mode::Normal | Mode::Insert) => self.step_strip(if mods.shift { -1 } else { 1 }, true),
            (_, None) => return false,
            ("Tab" | "ArrowRight", _) => self.step_strip(if mods.shift { -1 } else { 1 }, false),
            ("ArrowLeft", _) => self.step_strip(-1, false),
            ("Enter", Some((at, _))) => self.land(at),
            ("Escape", _) => self.view.strip = None,
            ("Control" | "Shift", _) => return false,
            _ => {}
        }
        self.keys.eat(key);
        true
    }

    /// Start the address bar, empty (a window that opens on a blank page).
    pub fn ask_address(&mut self) {
        self.keys.address("");
    }

    /// Put restored tabs around the current one, which goes to index `at`. A restored tab loads when it is shown.
    pub fn restore(&mut self, tabs: Vec<(String, String)>, at: usize) {
        let at = at.min(tabs.len());
        let mut tabs: Vec<Slot> = tabs.iter().map(|(u, n)| Slot::new(None, u, if n.is_empty() { u } else { n })).collect();
        let after = tabs.split_off(at);
        let cur = self.pages.remove(self.cur);
        self.pages = tabs.into_iter().chain([cur]).chain(after).collect();
        self.cur = at;
    }

    /// A page at the size of the window, with the wake of the shell.
    fn new_page(&self, url: &str) -> Result<Page, String> {
        let css = |v: u32| ((v as f32 / self.scale).round() as u32).max(1);
        let (w, h) = self.size;
        let mut page = Page::open_shared(url, (css(w), css(h)), &self.net, &self.root)?;
        page.show_load_errors();
        if self.scale != 1.0 {
            page.scale(self.scale);
            page.resize(w, h);
        }
        if let Some(w) = &self.wake {
            Shell::hook(&mut page, w);
        }
        Ok(page)
    }

    /// Load tab `i` if it waits. A URL that does not open gives a blank page, so the tab can show.
    fn wake_tab(&mut self, i: usize) {
        if self.pages[i].page.is_some() {
            return;
        }
        let url = self.pages[i].asked.clone();
        let page = self.new_page(&url).or_else(|e| {
            self.say(e);
            self.new_page("about:blank")
        });
        match page {
            Ok(p) => self.pages[i].page = Some(p),
            Err(e) => panic!("about:blank did not open: {e}"),
        }
    }

    /// The key of the tabs: the current tab, and the URL or the document of each. Cheap: no URL is built.
    fn tabs_key(&mut self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.cur.hash(&mut h);
        for s in &mut self.pages {
            match &mut s.page {
                Some(p) => p.doc_key().hash(&mut h),
                None => s.asked.hash(&mut h),
            }
        }
        h.finish()
    }

    /// Write the tabs to the profile when they changed, at most once per second (`force`: now). Gives when to call again.
    fn save_tabs(&mut self, now: Instant, force: bool) -> Option<Instant> {
        self.profile.as_ref()?;
        let key = self.tabs_key();
        if key == self.session.saved {
            return None;
        }
        if let Some(due) = self.session.last.map(|t| t + Duration::from_secs(1)).filter(|&due| now < due && !force) {
            return Some(due);
        }
        self.names();
        let tabs = self.pages.iter_mut().map(|s| (s.url(), s.name.clone())).collect();
        let t = crate::profile::Tabs { cur: self.cur, tabs };
        if let Some(Err(e)) = self.profile.as_ref().map(|p| p.save_tabs(&t)) {
            eprintln!("bare: {e}");
        }
        self.session = Session { saved: key, last: Some(now), ..self.session };
        None
    }

    /// How many pages there are.
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// Open `url` in a new page and switch to it (`new_page`), or in the current page. A new page has its own `sessionStorage`; the
    /// current page that loads another URL ends its document (its history and its `sessionStorage` go with it).
    pub fn open(&mut self, url: &str, new_page: bool) -> Result<(), String> {
        let slot = Slot::new(Some(self.new_page(url)?), url, url);
        if new_page {
            self.pages.push(slot);
            self.cur = self.pages.len() - 1;
        } else {
            self.pages[self.cur] = slot;
        }
        Ok(())
    }

    /// Show page `i` (an index that is out of range does nothing). Gives whether the current page changed.
    pub fn switch(&mut self, i: usize) -> bool {
        let moved = i < self.pages.len() && i != self.cur;
        if moved {
            self.wake_tab(i);
            self.cur = i;
        }
        moved
    }

    /// Show the next page, and the first after the last.
    pub fn next(&mut self) -> bool {
        self.switch((self.cur + 1) % self.pages.len())
    }

    /// Show the previous page, and the last before the first.
    pub fn prev(&mut self) -> bool {
        self.switch((self.cur + self.pages.len() - 1) % self.pages.len())
    }

    /// Close page `i`. The current page goes to the neighbor that takes its place (the one before it, when it was the last). Gives
    /// `true` when it was the last page: the window must close.
    pub fn close(&mut self, i: usize) -> bool {
        if i >= self.pages.len() {
            return false;
        }
        if self.pages.len() == 1 {
            return true;
        }
        self.pages.remove(i);
        if i < self.cur || self.cur == self.pages.len() {
            self.cur -= 1;
        }
        self.wake_tab(self.cur);
        false
    }

    /// The index, the title and the URL of each page.
    pub fn list(&mut self) -> Vec<(usize, String, String)> {
        self.pages.iter_mut().enumerate().map(|(i, s)| (i, s.page.as_mut().map_or_else(|| s.name.clone(), |p| p.title()), s.url())).collect()
    }

    /// The title for the window: `[i/n] <document.title or URL> — bare`.
    pub fn title(&mut self) -> String {
        let (i, n) = (self.cur + 1, self.pages.len());
        self.names();
        format!("[{i}/{n}] {} — bare", self.pages[self.cur].name)
    }

    /// Name each tab again whose document changed. The key is cheap; the title walks the tree.
    fn names(&mut self) -> bool {
        let mut changed = false;
        for s in &mut self.pages {
            let Some(page) = s.page.as_mut() else { continue };
            let key = page.doc_key();
            if key != s.named {
                let title = page.title();
                // A new document is a visit; a new title of the same document renames the visit. The page has no URL until its
                // first document is in.
                if let Some(url) = page.url() {
                    if key.0 != s.named.0 {
                        self.history.visit(&url, &title, crate::visit_log::now());
                    } else {
                        self.history.retitle(&url, &title);
                    }
                }
                s.named = key;
                let name = Some(title).filter(|t| !t.is_empty()).or_else(|| page.url()).unwrap_or_else(|| s.asked.clone());
                changed |= name != s.name;
                s.name = name;
            }
        }
        changed
    }

    /// The names of the tabs.
    #[cfg(test)]
    pub(crate) fn tab_names(&mut self) -> Vec<String> {
        self.names();
        self.pages.iter().map(|s| s.name.clone()).collect()
    }

    /// Open a page for each tab that a page asked for, and switch to the last one. The policy ends with the read: set it again.
    fn tabs(&mut self) -> bool {
        let mut opened = false;
        for e in crate::agent::take() {
            if let crate::agent::Event::Tab(url, _) = e {
                match self.open(&url, true) {
                    Ok(()) => opened = true,
                    Err(e) => self.page().errors.push(format!("tab {url}: {e}")),
                }
            }
        }
        crate::agent::set_policy(false, None);
        if let Some(ask) = crate::agent::take_files() {
            self.ask_files(ask);
        }
        opened
    }

    /// Tell the window what changed: the title, and a new frame when the current page changed.
    fn sync(&mut self, ctl: &mut Control, changed: bool) {
        // A page opened or closed by itself: the ring does not know the pages any more.
        if self.view.ring.as_ref().is_some_and(|r| r.of != (self.cur, self.pages.len())) {
            (self.view.ring, self.view.grab) = (None, true);
            ctl.redraw();
        }
        if changed {
            ctl.redraw();
        }
        self.sync_page(ctl);
        // After the page: a new site shows the edge.
        if self.chrome && self.view.lit != Some(self.edge()) {
            self.view.lit = Some(self.edge());
            ctl.title_buttons(self.edge());
            ctl.redraw();
        }
    }

    fn sync_page(&mut self, ctl: &mut Control) {
        let key = (self.cur, self.pages.len(), self.page().doc_key());
        // Each tick names the tabs again whose document changed: the history sees each document, also in a background tab.
        if self.names() && self.edge() {
            ctl.redraw();
        }
        if key == self.made {
            return;
        }
        if self.chrome {
            self.seen();
            // The edge names a new site, and the page that a switch shows.
            let site = (self.cur, shell_view::site(&self.pages[self.cur].url()));
            if site != self.view.site {
                self.view.site = site;
                self.view.say = Some(Instant::now() + SAY);
            }
            if self.edge() {
                ctl.redraw();
            }
        }
        self.made = key;
        let t = self.title();
        if t != self.shown {
            ctl.set_title(t.clone());
            self.shown = t;
        }
    }
}

impl Shell {
    /// The mode of the keys.
    pub fn mode(&self) -> Mode {
        self.keys.mode
    }

    /// The message of the status line, while it shows.
    pub fn message(&self) -> Option<&str> {
        self.message.as_ref().map(|m| m.0.as_str())
    }

    fn sent(&mut self, _what: String) {
        #[cfg(test)]
        self.sent.push(_what);
    }

    fn quit(&mut self, ctl: &mut Control) {
        self.sent("close".into());
        ctl.close();
    }

    fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now() + MESSAGE));
    }

    /// The page may have given or taken the focus of an editable element: NORMAL and INSERT follow it. `script`: a script moved
    /// the focus, not the user. When a script moves it from a field to another element (a dialog that focuses its button),
    /// INSERT stays, so the letters the user types go to the page and do not run as shell keys. Only the body ends INSERT then.
    fn follow_focus(&mut self, script: bool) {
        let editable = shell_page::editable_focus(self.page());
        if script && !editable && self.keys.mode == Mode::Insert && shell_page::focused(self.page()).is_some() {
            return;
        }
        self.keys.focus(editable);
    }

    /// The text of the clipboard answer: the first text type.
    fn text_of(items: &[(String, Vec<u8>)]) -> Option<String> {
        items.iter().find(|(m, _)| m.starts_with("text/")).map(|(_, b)| String::from_utf8_lossy(b).into_owned())
    }

    fn navigate(&mut self, url: Option<&str>) {
        if let Err(e) = self.page().navigate(url) {
            self.say(e);
        }
    }

    fn run(&mut self, line: &str, ctl: &mut Control) {
        match shell_keys::parse(line) {
            Err(e) => self.say(e),
            Ok(Cmd::Open(url)) => self.navigate(Some(&url)),
            Ok(Cmd::TabOpen(url)) => {
                if let Err(e) = self.open(&url, true) {
                    self.say(e);
                }
            }
            Ok(Cmd::Buffers) => self.listing = true,
            Ok(Cmd::Buffer(n)) => {
                if n > self.pages.len() {
                    self.say(format!("no page {n}"));
                } else {
                    self.switch(n - 1);
                }
            }
            Ok(Cmd::Bdelete(n)) => {
                let i = n.map_or(self.cur, |n| n - 1);
                if i >= self.pages.len() {
                    self.say(format!("no page {}", i + 1));
                } else if self.close(i) {
                    self.quit(ctl);
                }
            }
            Ok(Cmd::Reload) => self.navigate(None),
            Ok(Cmd::Back) => {
                self.page().history_go(-1);
            }
            Ok(Cmd::Forward) => {
                self.page().history_go(1);
            }
            Ok(Cmd::Quit) => self.quit(ctl),
        }
    }

    /// `/text`: select the first match after the top of the window.
    fn find(&mut self, needle: &str) {
        let found = shell_page::find_all(self.page(), needle);
        if found.is_empty() {
            self.search = Some(Search { needle: needle.to_string(), cur: 0, mark: None, doc: 0 });
            return self.say(format!("not found: {needle}"));
        }
        let cur = shell_page::first_after_top(self.page(), &found);
        self.show_match(needle, found, cur);
    }

    /// `n` and `N`: the search again (the page may have changed), and the next or previous match of it.
    fn step(&mut self, delta: i32) {
        let Some(needle) = self.search.as_ref().map(|s| s.needle.clone()).filter(|n| !n.is_empty()) else { return self.say("no search") };
        let found = shell_page::find_all(self.page(), &needle);
        if found.is_empty() {
            return self.say(format!("not found: {needle}"));
        }
        let last = self.search.as_ref().map_or(0, |s| s.cur) as i32;
        let cur = (last + delta).rem_euclid(found.len() as i32) as usize;
        self.show_match(&needle, found, cur);
    }

    fn show_match(&mut self, needle: &str, found: Vec<Found>, cur: usize) {
        shell_page::select(self.page(), &found[cur]);
        let n = found.len();
        let doc = self.page().doc_key().0;
        self.search = Some(Search { needle: needle.to_string(), cur, mark: Some(found[cur].clone()), doc });
        self.say(format!("[{}/{n}]", cur + 1));
    }

    /// Do what a key asked for.
    fn act(&mut self, act: Act, ctl: &mut Control) {
        match act {
            Act::Scroll(dy) => drop(shell_page::scroll(self.page(), Move::By(dy as f32))),
            Act::Half(d) => drop(shell_page::scroll(self.page(), Move::Half(d))),
            Act::Top => drop(shell_page::scroll(self.page(), Move::Top)),
            Act::Bottom => drop(shell_page::scroll(self.page(), Move::Bottom)),
            Act::Back => drop(self.page().history_go(-1)),
            Act::Forward => drop(self.page().history_go(1)),
            Act::Reload => self.navigate(None),
            Act::NextPage => drop(self.next()),
            Act::PrevPage => drop(self.prev()),
            Act::ClosePage => {
                // The page before this one in time comes back.
                let cur = self.cur;
                if let Some(&last) = self.order().get(1).filter(|_| self.chrome) {
                    self.switch(last);
                }
                if self.close(cur) {
                    self.quit(ctl);
                }
            }
            Act::CopyUrl => match self.page().url() {
                Some(url) => {
                    self.sent(format!("copy {url}"));
                    ctl.set_clipboard(vec![("text/plain".to_string(), Arc::from(url.as_bytes()))]);
                    self.say(format!("copied {url}"));
                }
                None => self.say("no URL yet"),
            },
            Act::PasteOpen | Act::PasteLine => {
                self.want = Some(if act == Act::PasteOpen { Paste::Open } else { Paste::Line });
                self.sent("paste".into());
                ctl.read_clipboard(&[bare_window::clipboard::TEXT]);
            }
            Act::OpenCurrent => {
                let url = self.page().url().unwrap_or_default();
                self.keys.command_line(&format!("open {url}"));
            }
            Act::Hints(_) => {
                self.cands = shell_page::candidates(self.page(), false);
                self.keys.set_labels(shell_keys::hint_labels(self.cands.len()));
                if self.cands.is_empty() {
                    self.say("nothing to click");
                }
            }
            Act::Pick(i, new_page) => {
                let Some(c) = self.cands.get(i).cloned() else { return };
                self.cands.clear();
                let link = c.href.as_deref().filter(|_| new_page && !c.field).and_then(|h| shell_page::resolve(self.page(), h));
                match link {
                    Some(url) => {
                        if let Err(e) = self.open(&url, true) {
                            self.say(e);
                        }
                    }
                    None => drop(shell_page::click(self.page(), c.rect)),
                }
            }
            Act::FocusField => match shell_page::candidates(self.page(), true).first() {
                Some(c) => drop(shell_page::click(self.page(), c.rect)),
                None => self.say("no text field"),
            },
            Act::Blur => {
                if let Some(b) = self.page().browser() {
                    let _ = b.blur();
                }
                self.page().touched();
            }
            Act::Run(line) => self.run(&line, ctl),
            Act::Go(text) => match self.suggest.pick {
                Some(i) => self.take_row(i, ctl),
                None => {
                    self.close_box();
                    if !text.trim().is_empty() {
                        self.go(&shell_keys::url_of(&text));
                    }
                }
            },
            Act::Suggest(d) => {
                self.update_suggest();
                let n = self.suggest.rows.len() as i32;
                if n > 0 {
                    let at = self.suggest.pick.map_or(if d > 0 { -1 } else { n }, |i| i as i32);
                    self.suggest.pick = Some((at + d).rem_euclid(n) as usize);
                }
            }
            Act::Address => {
                self.view.fresh = false;
                let url = self.page().url().unwrap_or_else(|| self.pages[self.cur].asked.clone());
                self.keys.address(if url == "about:blank" { "" } else { &url });
            }
            Act::Bookmark => self.toggle_bookmark(),
            // The page is made when the box has an answer: Escape leaves no blank page behind.
            Act::NewTab => {
                self.view.fresh = true;
                self.keys.address("");
            }
            Act::Find(text) => self.find(&text),
            Act::FindStep(d) => self.step(d),
            Act::Cancel => {
                self.cands.clear();
                self.close_box();
            }
            // The rows follow each key, so Enter never takes a row of an older text.
            Act::Redraw => self.update_suggest(),
        }
    }

    /// The overlay for the frame now.
    fn overlay(&mut self) -> Overlay {
        let mut o = Overlay { insert: self.keys.mode == Mode::Insert && !self.chrome, ..Overlay::default() };
        o.line = match self.keys.mode {
            Mode::Command if self.keys.bar => None,
            Mode::Command | Mode::Find => Some((format!("{}{}", self.keys.prompt, self.keys.line), Some(1 + self.keys.caret))),
            Mode::Hint => Some((format!("-- HINT -- {}", self.keys.typed), None)),
            _ => self.message.as_ref().map(|m| (m.0.clone(), None)),
        };
        if self.keys.mode == Mode::Hint {
            let typed = self.keys.typed.len();
            o.labels = self.keys.live().filter_map(|(i, l)| self.cands.get(i).map(|c| Label { text: l[typed..].to_string(), x: c.rect[0], y: c.rect[1] })).collect();
        }
        if let Some(m) = self.search.as_ref().and_then(|s| s.mark.clone()) {
            o.find = shell_page::found_rect(self.page(), &m);
        }
        if self.listing {
            let cur = self.cur;
            o.pages = self.list().into_iter().map(|(i, t, u)| format!("{} {}  {}  {}", if i == cur { '*' } else { ' ' }, i + 1, if t.is_empty() { "(no title)" } else { &t }, u)).collect();
        }
        o
    }
}

impl App for Shell {
    fn scale(&mut self, scale: f32) {
        self.scale = scale;
        for p in self.pages.iter_mut().filter_map(|s| s.page.as_mut()) {
            p.scale(scale);
        }
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        let (w, h) = self.size;
        // The box has room for another number of rows, and the pictures of the strip another size.
        self.suggest = Suggest::default();
        if let Some(s) = &mut self.view.strip {
            s.pics.iter_mut().for_each(|p| *p = None);
        }
        for p in self.pages.iter_mut().filter_map(|s| s.page.as_mut()) {
            p.resize(w, h);
        }
    }

    fn frame(&mut self, ctl: &mut Control, out: &mut [u32]) -> bool {
        let (w, h) = self.size;
        let rest = &mut out[..w as usize * h as usize];
        if self.picture(rest) {
            ctl.redraw();
        }
        let moves = self.view.ring.as_mut().is_some_and(|r| r.open && r.step(Instant::now()));
        if moves {
            ctl.redraw();
        }
        let mut under = self.view.ring.as_mut().map(|r| std::mem::take(&mut r.under)).unwrap_or_default();
        let same = under.len() == rest.len() && !self.page().changed();
        let mut drew = same || self.page().frame(ctl, rest);
        if same {
            rest.copy_from_slice(&under);
        } else {
            under.clear();
            if drew && moves {
                under.extend_from_slice(rest);
            }
        }
        if let Some(r) = &mut self.view.ring {
            r.under = under;
        }
        if self.chrome || self.asking() {
            // The view changes while the next document is on its way: show it over a blank page.
            if !drew {
                rest.fill(shell_view::blank());
                drew = true;
            }
        }
        if drew && (self.keys.mode != Mode::Normal || self.message.is_some() || self.search.as_ref().is_some_and(|s| s.mark.is_some()) || self.listing) {
            let o = self.overlay();
            if !o.is_empty() {
                shell_draw::draw(&mut bare_paint::canvas::Canvas::over(w, h, rest), &mut self.painter.glyphs, &o, self.scale);
            }
        }
        if drew {
            self.draw_view(rest);
        }
        drew
    }

    fn event(&mut self, event: Event, ctl: &mut Control) {
        if self.view_pointer(&event, ctl) {
            return;
        }
        if let Event::Key { ref key, pressed, mods, .. } = event
            && self.strip_key(key, pressed, mods)
        {
            return self.sync(ctl, true);
        }
        let lands = matches!(&event, Event::Key { key, pressed: false, .. } if key == "Control");
        if let Some(at) = self.view.strip.as_ref().filter(|s| lands && s.held).map(|s| s.at) {
            // The page that saw the press of Ctrl sees the release.
            self.page().event(event, ctl);
            self.land(at);
            return self.sync(ctl, true);
        }
        let before = self.keys.mode;
        let mut ui = false;
        let mut focus = false;
        match event {
            Event::Key { ref key, pressed, ref mods, .. } => {
                if pressed && std::mem::take(&mut self.listing) {
                    ui = true;
                }
                if pressed && key == "Escape" && self.keys.mode == Mode::Normal && self.search.as_mut().is_some_and(|s| s.mark.take().is_some()) {
                    ui = true;
                }
                let was = shell_page::focused(self.page());
                // The shell takes the Mac shortcuts as the ones it knows. A release has the name of the press, so that both are eaten.
                let (name, m) = cfg!(target_os = "macos").then(|| bare_window::mac::shortcut(key, *mods)).flatten().unwrap_or((key, *mods));
                let out = self.keys.key(Key { key: name, ctrl: m.ctrl, alt: m.alt, meta: m.meta }, pressed, Instant::now());
                ui |= !out.acts.is_empty() || (out.eat && self.keys.mode != Mode::Normal);
                if !out.eat {
                    self.page().event(event, ctl);
                }
                for act in out.acts {
                    self.act(act, ctl);
                }
                // Follow the focus only when the key moved it (Tab, Escape, `i`). A key that leaves it on a button keeps INSERT.
                focus = pressed && shell_page::focused(self.page()) != was;
            }
            Event::Clipboard { ref items } if self.want.is_some() => {
                let text = Shell::text_of(items).unwrap_or_default();
                match self.want.take() {
                    Some(Paste::Line) => self.keys.insert_text(&text),
                    _ if text.trim().is_empty() => self.say("the clipboard has no text"),
                    _ => self.navigate(Some(&shell_keys::url_of(&text))),
                }
                ui = true;
            }
            // A click or the wheel moves the page under the labels.
            Event::PointerButton { .. } | Event::Wheel { .. } => {
                if self.keys.mode == Mode::Hint {
                    self.keys.reset();
                    self.cands.clear();
                    ui = true;
                }
                focus = matches!(event, Event::PointerButton { .. });
                self.page().event(event, ctl);
            }
            _ => self.page().event(event, ctl),
        }
        if focus {
            self.follow_focus(false);
        }
        ui |= before != self.keys.mode;
        let changed = self.tabs();
        self.sync(ctl, changed || ui);
    }

    fn tick(&mut self, ctl: &mut Control) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut ran_here = false;
        for (i, s) in self.pages.iter_mut().enumerate() {
            let Some(page) = s.page.as_mut() else { continue };
            let (ran, due) = page.tick();
            ran_here |= ran && i == self.cur;
            next = [next, due, page.idle_wake()].into_iter().flatten().min();
        }
        self.save_hsts();
        if let Some(due) = self.save_tabs(Instant::now(), false) {
            next = Some(next.map_or(due, |n| n.min(due)));
        }
        // A task that ran asks for a frame only when it changed what the window draws: the mode (`follow_focus`) or the page.
        let mut redraw = false;
        if ran_here {
            let mode = self.keys.mode;
            self.follow_focus(true);
            redraw = mode != self.keys.mode || self.page().changed();
        }
        if let Some(due) = self.saver.as_mut().and_then(|s| s.tick(bare_net::vclock::instant())) {
            next = Some(next.map_or(due, |n| n.min(due)));
        }
        // The message goes, and the box of a match goes with the document it belonged to.
        match self.message {
            Some((_, until)) if until <= Instant::now() => {
                self.message = None;
                redraw = true;
            }
            Some((_, until)) => next = Some(next.map_or(until, |n| n.min(until))),
            None => {}
        }
        self.view.say = self.view.say.filter(|&until| until > Instant::now());
        if let Some(s) = self.view.strip.as_mut().filter(|s| !s.shown) {
            s.shown = s.due <= Instant::now();
            redraw |= s.shown;
            next = if s.shown { next } else { Some(next.map_or(s.due, |n| n.min(s.due))) };
        }
        if self.chrome {
            let load = self.load_now();
            if load != self.load {
                self.load = load;
                redraw = true;
            }
        }
        let doc = self.page().doc_key().0;
        if self.search.as_ref().is_some_and(|s| s.mark.is_some() && s.doc != doc) {
            self.search = self.search.take().map(|s| Search { mark: None, ..s });
            redraw = true;
        }
        redraw |= self.take_files();
        let changed = self.tabs();
        // A new page is due now: it starts to load at its first tick.
        if changed {
            next = Some(bare_net::vclock::instant());
        }
        self.sync(ctl, redraw || changed);
        // After `sync`, which can show the edge.
        [next, self.view.say].into_iter().flatten().min()
    }
}

impl Drop for Shell {
    /// The last tabs go to the profile before the saver and its lock go.
    fn drop(&mut self) {
        self.save_tabs(Instant::now(), true);
        self.save_hsts();
    }
}

/// The file dialog and the answer that the window waits for.
struct Picker {
    open: fn(&bare_os::portal::Pick) -> Result<Vec<std::path::PathBuf>, String>,
    wait: Option<(usize, usize, bare_html::dom::NodeId, std::sync::mpsc::Receiver<Result<Vec<std::path::PathBuf>, String>>)>,
}

/// The portal filters of an `accept` attribute: MIME types (`image/*`) and extensions (`.pdf` as `*.pdf`). Empty: any file.
pub(crate) fn filters(accept: &str) -> Vec<(String, Vec<(u32, String)>)> {
    let parts: Vec<(u32, String)> = accept.split(',').map(str::trim).filter(|p| !p.is_empty()).map(|p| match p.strip_prefix('.') {
        Some(ext) => (0, format!("*.{ext}")),
        None => (1, p.to_ascii_lowercase()),
    }).collect();
    if parts.is_empty() { Vec::new() } else { vec![("Accepted files".into(), parts)] }
}
